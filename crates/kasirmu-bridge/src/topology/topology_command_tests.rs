//! Command-layer unit tests for the topology bridge (relocated subset).
//!
//! From apps/desktop-client/src/commands/topology/topology_command_tests.rs (since renamed to desktop-tauri):
//! the enum-contract, wire-serde, revision/TOCTOU, apply-ledger, envelope-
//! version, fingerprint, and warehouse quota/capacity subsets. The desktop
//! original retains the tauri mock-app integration tests, the
//! save_topology_data/load_topology_data compatibility tests, the
//! AppState-backed recovery/authorize tests, and the shared-contract test
//! (symbols without a bridge counterpart).

use super::*;
use rusqlite::Connection;
use serde_json::Value;

use kasirmu_core::migrations;
use kasirmu_core::topology::TOPOLOGY_CONTRACT_SCHEMA_VERSION;
// `tempfile::TempDir` is still the type these file-backed topology tests
// need; `kasirmu_test_support::tempdir_with_prefix` supplies it rooted under
// the writable `target/test-scratch` instead of the OS temp directory.

use crate::error::BridgeError;
use crate::topology::persistence::{
    save_topology_json_at_key_with_revision, validate_warehouse_capacity, validate_warehouse_quota,
};
use crate::topology::semantics::{
    topology_apply_fingerprint, topology_apply_request_key, topology_envelope_json,
    validate_topology_envelope,
};

fn fresh_conn() -> Connection {
    crate::testing::temp_conn()
}

#[test]
fn node_type_partial_eq_str_matches_all_known_variants() {
    assert_eq!(NodeType::Store, "store");
    assert_eq!(NodeType::Workspace, "workspace");
    assert_eq!(NodeType::Warehouse, "warehouse");
    assert_eq!(NodeType::Hardware, "hardware");
    // Unknown never matches a concrete string.
    assert_ne!(NodeType::Unknown, "store");
    assert_ne!(NodeType::Unknown, "unknown");
}

#[test]
fn node_type_from_str_roundtrips_known_and_unknown() {
    assert_eq!(NodeType::from("store"), NodeType::Store);
    assert_eq!(NodeType::from("workspace"), NodeType::Workspace);
    assert_eq!(NodeType::from("warehouse"), NodeType::Warehouse);
    assert_eq!(NodeType::from("hardware"), NodeType::Hardware);
    // Anything else collapses to Unknown (caught on save).
    assert_eq!(NodeType::from("foo"), NodeType::Unknown);
    assert_eq!(NodeType::from(""), NodeType::Unknown);
    assert_eq!(NodeType::from("Store"), NodeType::Unknown); // case-sensitive
}

#[test]
fn wire_direction_partial_eq_and_from_consistent() {
    assert_eq!(WireDirection::OneWay, "one-way");
    assert_eq!(WireDirection::TwoWay, "two-way");
    assert_ne!(WireDirection::Unknown, "one-way");
    assert_eq!(WireDirection::from("one-way"), WireDirection::OneWay);
    assert_eq!(WireDirection::from("two-way"), WireDirection::TwoWay);
    assert_eq!(WireDirection::from("bidirectional"), WireDirection::Unknown);
}

#[test]
fn port_name_partial_eq_and_from_consistent() {
    assert_eq!(PortName::Top, "top");
    assert_eq!(PortName::Right, "right");
    assert_eq!(PortName::Bottom, "bottom");
    assert_eq!(PortName::Left, "left");
    assert_ne!(PortName::Unknown, "left");
    assert_eq!(PortName::from("top"), PortName::Top);
    assert_eq!(PortName::from("left"), PortName::Left);
    assert_eq!(PortName::from("usb"), PortName::Unknown);
}

#[test]
fn wire_null_direction_defaults_to_one_way() {
    let json = r#"{"id":"w1","from_node_id":"a","to_node_id":"b","direction":null}"#;
    let wire: TopologyWirePayload = serde_json::from_str(json).unwrap();
    assert_eq!(wire.direction, WireDirection::OneWay);
}

#[test]
fn wire_unknown_direction_becomes_unknown_variant() {
    // Any unrecognized wire direction string maps to WireDirection::Unknown
    // via #[serde(other)], which is then rejected by save_topology_data.
    let json = r#"{"id":"w1","from_node_id":"a","to_node_id":"b","direction":"bidirectional"}"#;
    let wire: TopologyWirePayload = serde_json::from_str(json).unwrap();
    assert_eq!(wire.direction, WireDirection::Unknown);
}

#[test]
fn wire_unknown_port_becomes_unknown_variant() {
    let json =
        r#"{"id":"w1","from_node_id":"a","to_node_id":"b","from_port":"north","to_port":"south"}"#;
    let wire: TopologyWirePayload = serde_json::from_str(json).unwrap();
    assert_eq!(wire.from_port, Some(PortName::Unknown));
    assert_eq!(wire.to_port, Some(PortName::Unknown));
}

#[test]
fn revision_aware_save_increments_and_rejects_stale_writer() {
    let conn = fresh_conn();
    let nodes = vec![serde_json::json!({
        "id": "store-1", "type": "store", "name": "Store", "x": 0.0, "y": 0.0
    })];
    let first = save_topology_json_at_key_with_revision(
        &conn,
        nodes.clone(),
        vec![],
        TOPOLOGY_SETTING_KEY,
        &[],
        Some(0),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(first, 1);
    let second = save_topology_json_at_key_with_revision(
        &conn,
        nodes.clone(),
        vec![],
        TOPOLOGY_SETTING_KEY,
        &[],
        Some(0),
        None,
        None,
        None,
    );
    assert!(
        matches!(second, Err(BridgeError::TopologyValidation { code, .. }) if code == "topology-revision-conflict")
    );
    let raw = kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
        .unwrap()
        .unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["revision"], 1);
}

#[test]
fn in_flight_peer_writer_is_not_silently_overwritten() {
    // TOCTOU race: the revision read + expected check happened OUTSIDE
    // any write lock, so a save whose read landed before a peer's commit
    // silently overwrote the peer (lost update). This test holds an
    // IMMEDIATE write lock (conn B) while conn A saves with
    // expected=0: A's read sees 0 (B's newer envelope is uncommitted),
    // A passes the check, then blocks on B's lock; B commits revision 1;
    // A's write proceeds. Pre-fix A commits revision 1 on top of B's —
    // both writers succeed, B's data lost. With the read inside an
    // IMMEDIATE transaction A re-reads after B's commit and must be
    // rejected with a revision conflict.
    // `tempdir_with_prefix` keeps the `tempfile::TempDir` type the
    // blocking-transaction dance below relies on (same Drop, same auto-delete)
    // but roots it under `target/test-scratch`. Plain `tempdir()`
    // resolves to `C:\WINDOWS\TEMP` on this project's Windows machines,
    // where an ordinary user can create but not delete -- so `rev_lock.db`
    // (and its WAL/SHM siblings) could never be cleaned up, and a stale
    // leftover failed the create with `os error 5`.
    let dir = kasirmu_test_support::tempdir_with_prefix("kasirmu-bridge-topo-");
    let db_path = dir.path().join("rev_lock.db");
    {
        let mut setup = Connection::open(&db_path).unwrap();
        migrations::run(&mut setup).unwrap();
    }
    let path_str = db_path.to_string_lossy().to_string();

    // Writer B holds the write lock and commits a newer revision after
    // a controlled delay so A's save is already in flight.
    let b_conn = Connection::open(&db_path).unwrap();
    let tx_b =
        rusqlite::Transaction::new_unchecked(&b_conn, rusqlite::TransactionBehavior::Immediate)
            .unwrap();

    // Writer A saves on a second connection with a busy timeout so its
    // write attempt waits for B instead of erroring immediately.
    let p = path_str.clone();
    let a_handle = std::thread::spawn(move || {
        let conn = Connection::open(&p).unwrap();
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let nodes = vec![serde_json::json!({
            "id": "a-1", "type": "store", "name": "A", "x": 0.0, "y": 0.0
        })];
        save_topology_json_at_key_with_revision(
            &conn,
            nodes,
            vec![],
            TOPOLOGY_SETTING_KEY,
            &[],
            Some(0),
            None,
            None,
            None,
        )
    });

    // Give A time to read revision 0 and block on B's lock, then commit
    // the newer revision from B's side.
    std::thread::sleep(std::time::Duration::from_millis(150));
    let b_nodes = vec![serde_json::json!({
        "id": "b-1", "type": "store", "name": "B", "x": 0.0, "y": 0.0
    })];
    let b_envelope = topology_envelope_json(&b_nodes, &[], 1, &[]).unwrap();
    kasirmu_core::Settings::set(&tx_b, TOPOLOGY_SETTING_KEY, &b_envelope).unwrap();
    tx_b.commit().unwrap();

    let a = a_handle.join().expect("writer A panicked");
    assert!(
        matches!(a, Err(BridgeError::TopologyValidation { ref code, .. }) if code == "topology-revision-conflict"),
        "writer A silently overwrote in-flight writer B: {a:?}"
    );
}

#[test]
fn request_ledger_key_rejects_path_injection() {
    assert!(topology_apply_request_key("request/evil").is_err());
    assert_eq!(
        topology_apply_request_key("request-1").unwrap(),
        "oz-pos/topology/apply-request/request-1"
    );
}

#[test]
fn contract_and_envelope_versions_are_independent_axes() {
    // The trap this pins: `TOPOLOGY_SCHEMA_VERSION` is enforced on READ by
    // `validate_topology_envelope`, which rejects any stored diagram whose
    // `schema_version` is not exactly it. Someone "fixing" a version mismatch by
    // raising the envelope constant would silently make every merchant's saved
    // graph unreadable — a data-availability event dressed up as a bump.
    assert_eq!(TOPOLOGY_SCHEMA_VERSION, 1);
    assert_eq!(TOPOLOGY_CONTRACT_SCHEMA_VERSION, 2);
    assert_ne!(TOPOLOGY_SCHEMA_VERSION, TOPOLOGY_CONTRACT_SCHEMA_VERSION);

    // And the envelope validator still accepts the version real diagrams carry.
    let stored = serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION,
        "nodes": [],
        "wires": [],
    });
    assert!(
        validate_topology_envelope(&stored).is_ok(),
        "a diagram saved under the current envelope version must stay readable"
    );

    let future = serde_json::json!({
        "schema_version": TOPOLOGY_CONTRACT_SCHEMA_VERSION,
        "nodes": [],
        "wires": [],
    });
    let err = validate_topology_envelope(&future).unwrap_err();
    assert!(
        format!("{err}").contains("unsupported topology schema version"),
        "the envelope validator must still reject a version it does not know"
    );
}

#[test]
fn request_fingerprint_binds_store_branch_revision_and_graph_payload() {
    let first = topology_apply_fingerprint(
        "store-1",
        Some("branch-1"),
        4,
        &[],
        &[],
        &[],
        &[serde_json::json!({ "id": "node-1" })],
        &[],
        &[],
    )
    .unwrap();
    let changed_graph = topology_apply_fingerprint(
        "store-1",
        Some("branch-1"),
        4,
        &[],
        &[],
        &[],
        &[serde_json::json!({ "id": "node-2" })],
        &[],
        &[],
    )
    .unwrap();
    let changed_scope = topology_apply_fingerprint(
        "store-1",
        Some("branch-2"),
        4,
        &[],
        &[],
        &[],
        &[serde_json::json!({ "id": "node-1" })],
        &[],
        &[],
    )
    .unwrap();
    assert_ne!(first, changed_graph);
    assert_ne!(first, changed_scope);
}

#[test]
fn backend_warehouse_quota_allows_two_plus_warehouses() {
    // Premium+ is the first tier that includes the warehouse workspace at all
    // (owner's ruling of 2026-09-29), and it carries no cap — two nodes pass.
    let nodes = vec![
        serde_json::json!({ "id": "wh-1", "type": "warehouse" }),
        serde_json::json!({ "id": "wh-2", "type": "warehouse" }),
    ];
    let result = validate_warehouse_quota(
        &nodes,
        &kasirmu_core::subscription::SubscriptionTier::Premium,
    );
    assert!(result.is_ok());
}

#[test]
fn backend_warehouse_quota_rejects_multiple_free_warehouses() {
    // Free allows 0 warehouses — the workspace is Premium+ only, so even the
    // FIRST warehouse is refused. Two nodes report the zero cap, not a cap of 1.
    let nodes = vec![
        serde_json::json!({ "id": "wh-1", "type": "warehouse" }),
        serde_json::json!({ "id": "wh-2", "type": "warehouse" }),
    ];
    let result =
        validate_warehouse_quota(&nodes, &kasirmu_core::subscription::SubscriptionTier::Free);
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(message)) if message.contains("limit 0"))
    );
}

#[test]
fn backend_warehouse_quota_rejects_one_free_warehouse() {
    // The zero cap bites on a SINGLE warehouse: below Premium the feature is
    // absent, so there is no "one free warehouse" allowance to spend.
    let nodes = vec![serde_json::json!({ "id": "wh-1", "type": "warehouse" })];
    let result =
        validate_warehouse_quota(&nodes, &kasirmu_core::subscription::SubscriptionTier::Free);
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(message)) if message.contains("limit 0"))
    );
}

#[test]
fn backend_warehouse_capacity_requires_operational_route_or_dismissal() {
    let nodes = vec![serde_json::json!({
        "id": "wh-1",
        "type": "warehouse",
        "metadata": { "stock": 5, "capacity": 10 }
    })];

    let result = validate_warehouse_capacity(
        &nodes,
        &[],
        &kasirmu_core::subscription::SubscriptionTier::Pro,
        &[],
    );
    assert!(
        matches!(result, Err(BridgeError::TopologyValidation { code, .. }) if code == "warehouse-missing-stock-routing")
    );

    let issue_key = "node:wh-1:topology-validation-warehouse-missing-stock-routing".to_string();
    let dismissed = validate_warehouse_capacity(
        &nodes,
        &[],
        &kasirmu_core::subscription::SubscriptionTier::Pro,
        &[issue_key],
    );
    assert!(dismissed.is_ok());
}

#[test]
fn backend_warehouse_capacity_rejects_stock_routing_into_full_pro_room() {
    let nodes = vec![serde_json::json!({
        "id": "wh-1",
        "type": "warehouse",
        "metadata": { "stock": 10, "capacity": 10 }
    })];
    let wires = vec![serde_json::json!({
        "id": "wire-1",
        "to_node_id": "wh-1",
        "relationship_type": "stock-routing",
        "to_port_id": "stock-in"
    })];
    let result = validate_warehouse_capacity(
        &nodes,
        &wires,
        &kasirmu_core::subscription::SubscriptionTier::Pro,
        &[],
    );
    assert!(
        matches!(result, Err(BridgeError::TopologyValidation { code, .. }) if code == "warehouse-at-capacity")
    );
}

// ── Slice 8: topology command doors (commands.rs was 0% in bridge) ──
//
// The desktop suite exercises these bodies through the tauri shim, which
// bridge-only coverage never sees. These tests drive the bridge doors
// directly through TestBridge: probe/authorize gates, template CRUD,
// load (corrupt + legacy-branch), revision pin/list/load, and Apply
// (success, idempotent replay, conflicts, workspace CRUD).

use crate::topology::commands::{
    apply_topology_diff, authorize_topology_write, can_save_topology, delete_topology_template,
    list_topology_revisions, list_topology_templates, load_topology, load_topology_revision,
    load_topology_template, pin_topology_revision, save_topology_template,
};
use crate::workspaces::CreateInstanceRequest;

fn slice8_branch_node(store_id: &str) -> Value {
    serde_json::json!({
        "id": "branch-1",
        "type": "branch-location",
        "name": "Branch",
        "store_profile_id": store_id,
        "x": 0.0,
        "y": 0.0,
    })
}

#[allow(clippy::too_many_arguments)]
async fn slice8_apply(
    ctx: &crate::ctx::BridgeCtx<'_>,
    token: &str,
    creations: Vec<CreateInstanceRequest>,
    updates: Vec<UpdateInstanceRequest>,
    archives: Vec<String>,
    nodes: Vec<Value>,
    branch_id: Option<String>,
    base_revision: u64,
    request_id: &str,
    change_note: Option<String>,
) -> Result<crate::topology::commands::TopologyApplyResult, BridgeError> {
    apply_topology_diff(
        ctx,
        token.to_owned(),
        creations,
        updates,
        archives,
        nodes,
        vec![],
        branch_id,
        base_revision,
        request_id.to_owned(),
        None,
        change_note,
    )
    .await
}

async fn slice8_writer(bridge: &crate::testing::TestBridge) -> String {
    bridge
        .token_granting(kasirmu_core::permissions::TOPOLOGY_WRITE)
        .await
}

async fn slice8_auditor(bridge: &crate::testing::TestBridge) -> String {
    bridge
        .token_granting(kasirmu_core::permissions::AUDIT_VIEW)
        .await
}

async fn slice8_reader(bridge: &crate::testing::TestBridge) -> String {
    bridge
        .token_granting(kasirmu_core::permissions::TOPOLOGY_READ)
        .await
}

/// Seed the built-in presets and a session for a user holding `role_id`
/// (no assignment row: the legacy/global shape). `suffix` keeps users
/// distinct when one bridge hosts several holders of the same preset.
async fn slice8_preset_token(
    bridge: &crate::testing::TestBridge,
    role_id: &str,
    suffix: &str,
) -> String {
    let user_id = format!("user-{suffix}");
    let token = format!("token-{suffix}");
    {
        let conn = bridge.ctx().db.lock().await;
        kasirmu_core::db::Store::new(&conn)
            .seed_default_roles()
            .unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES (?1, ?2, 'hash', ?3, ?4, 1, ?5, ?5)",
            rusqlite::params![
                &user_id,
                format!("pin-{suffix}"),
                format!("Preset user {suffix}"),
                role_id,
                "2026-07-31T00:00:00.000Z",
            ],
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        token.clone(),
        kasirmu_core::session::SessionContext::new(
            user_id,
            role_id.to_owned(),
            "terminal-pin".into(),
            "store-pin".into(),
            "instance-pin".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    token
}

/// Give the `user-{suffix}` fixture an assignment: `Some(branches)` is a
/// scoped branch list, `None` here means branches_all scoped (every
/// branch, still not global mode).
async fn slice8_assign_branches(
    bridge: &crate::testing::TestBridge,
    suffix: &str,
    role_id: &str,
    branches: Option<Vec<String>>,
) {
    let (branches_all, branches) = match branches {
        Some(list) => (false, list),
        None => (true, vec![]),
    };
    let conn = bridge.ctx().db.lock().await;
    kasirmu_core::db::Store::new(&conn)
        .set_assignment(
            &format!("user-{suffix}"),
            role_id,
            &kasirmu_core::db::assignments::AssignmentSpec {
                scope_mode: kasirmu_core::db::assignments::ScopeMode::Scoped,
                branches_all,
                branches,
                workspaces_all: true,
                workspaces: vec![],
                scope_type: kasirmu_core::db::assignments::ScopeType::Organization,
                scope_id: None,
            },
        )
        .unwrap();
}

#[tokio::test]
async fn slice8_probe_and_authorize_gates() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();

    // Unknown session refuses everywhere, before any permission question.
    assert!(matches!(
        can_save_topology(&ctx, "ghost".into(), None).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        authorize_topology_write(&ctx, "ghost", None).await,
        Err(BridgeError::InvalidSession)
    ));

    // audit:view is not topology:write — probe and authorize both deny.
    assert!(matches!(
        can_save_topology(&ctx, auditor.clone(), None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        authorize_topology_write(&ctx, &auditor, Some("branch-a")).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Writer passes; authorize resolves the branch-scoped settings key.
    assert!(
        can_save_topology(&ctx, writer.clone(), Some("branch-a".into()))
            .await
            .unwrap()
    );
    assert_eq!(
        authorize_topology_write(&ctx, &writer, Some("branch-a"))
            .await
            .unwrap(),
        format!("{TOPOLOGY_SETTING_KEY}/branch-a")
    );
    assert_eq!(
        authorize_topology_write(&ctx, &writer, None).await.unwrap(),
        TOPOLOGY_SETTING_KEY
    );
    // A branch id that would forge a key segment is refused.
    assert!(matches!(
        authorize_topology_write(&ctx, &writer, Some("a/b")).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        authorize_topology_write(&ctx, &writer, Some("  ")).await,
        Err(BridgeError::Invalid(_))
    ));
}

#[tokio::test]
async fn slice8_template_crud_branch_isolation_and_refusals() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let reader = slice8_reader(&bridge).await;
    let ctx = bridge.ctx();
    let branch = Some("branch-a".to_owned());

    // Writes need topology:write; reads need topology:read (or write).
    // audit:view alone is neither.
    assert!(matches!(
        save_topology_template(
            &ctx,
            auditor.clone(),
            "Weekend".into(),
            serde_json::json!({"nodes": []}),
            branch.clone(),
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_topology_template(&ctx, auditor.clone(), "Weekend".into(), branch.clone()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_topology_templates(&ctx, "ghost".into(), branch.clone()).await,
        Err(BridgeError::InvalidSession)
    ));

    // Partial payloads are legitimate templates (no diagram gates here).
    save_topology_template(
        &ctx,
        writer.clone(),
        "Weekend Setup".into(),
        serde_json::json!({"nodes": [{"id": "n1"}]}),
        branch.clone(),
    )
    .await
    .unwrap();
    save_topology_template(
        &ctx,
        writer.clone(),
        "apple".into(),
        serde_json::json!({"nodes": []}),
        branch.clone(),
    )
    .await
    .unwrap();
    assert!(matches!(
        list_topology_templates(&ctx, auditor.clone(), branch.clone()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(
        list_topology_templates(&ctx, reader.clone(), branch.clone())
            .await
            .unwrap(),
        vec!["apple".to_owned(), "Weekend Setup".to_owned()],
        "names list sorted for display"
    );
    assert_eq!(
        load_topology_template(&ctx, reader.clone(), "Weekend Setup".into(), branch.clone())
            .await
            .unwrap(),
        Some(serde_json::json!({"nodes": [{"id": "n1"}]}))
    );

    // Overwrite replaces; another branch sees nothing of branch-a.
    save_topology_template(
        &ctx,
        writer.clone(),
        "apple".into(),
        serde_json::json!({"nodes": [{"id": "n2"}]}),
        branch.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        load_topology_template(&ctx, writer.clone(), "apple".into(), branch.clone())
            .await
            .unwrap()
            .unwrap()["nodes"][0]["id"],
        "n2"
    );
    assert_eq!(
        list_topology_templates(&ctx, writer.clone(), Some("branch-b".into()))
            .await
            .unwrap(),
        [] as [std::string::String; 0]
    );
    assert!(
        load_topology_template(
            &ctx,
            writer.clone(),
            "apple".into(),
            Some("branch-b".into())
        )
        .await
        .unwrap()
        .is_none()
    );

    // Name validation: blank / separator names refuse on every door.
    for bad in ["", "  ", "a/b", "a\\b"] {
        assert!(
            matches!(
                save_topology_template(
                    &ctx,
                    writer.clone(),
                    bad.into(),
                    serde_json::json!({}),
                    branch.clone(),
                )
                .await,
                Err(BridgeError::Invalid(_))
            ),
            "save must refuse template name {bad:?}"
        );
        assert!(matches!(
            load_topology_template(&ctx, writer.clone(), bad.into(), branch.clone()).await,
            Err(BridgeError::Invalid(_))
        ));
    }
    // Invalid branch refuses before the session is even resolved.
    assert!(matches!(
        load_topology_template(&ctx, "ghost".into(), "apple".into(), Some("a/b".into())).await,
        Err(BridgeError::Invalid(_))
    ));

    // Delete: ghost is false, real is true, then it is gone.
    assert!(
        !delete_topology_template(&ctx, writer.clone(), "ghost".into(), branch.clone())
            .await
            .unwrap()
    );
    assert!(
        delete_topology_template(&ctx, writer.clone(), "apple".into(), branch.clone())
            .await
            .unwrap()
    );
    assert_eq!(
        list_topology_templates(&ctx, writer.clone(), branch)
            .await
            .unwrap(),
        vec!["Weekend Setup".to_owned()]
    );
}

#[tokio::test]
async fn topology_reads_refuse_a_branch_outside_the_callers_assignment() {
    // Gate-debt batch 2: the branch id is caller-named and nothing
    // checked it against the caller's assignment — a branch-scoped
    // member could read every other branch's diagram and templates.
    // Reads refuse a named branch outside the assignment's branch
    // dimension (and, since slice B, also require topology:read or
    // topology:write — the reader fixture holds the read key).
    // Global and legacy (no assignment row) callers are unchanged.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_reader(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::db::Store::new(&conn)
            .set_assignment(
                "user-pin-topology:read",
                "role-pin-topology:read",
                &kasirmu_core::db::assignments::AssignmentSpec {
                    scope_mode: kasirmu_core::db::assignments::ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["branch-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: kasirmu_core::db::assignments::ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    save_topology_template(
        &ctx,
        writer.clone(),
        "Weekend".into(),
        serde_json::json!({"nodes": []}),
        Some("branch-b".into()),
    )
    .await
    .unwrap();

    // In-scope branch reads work for the topology:read holder.
    assert!(
        list_topology_templates(&ctx, auditor.clone(), Some("branch-a".into()))
            .await
            .is_ok()
    );
    // Out-of-scope branch refuses on all three read doors.
    for denied in [
        list_topology_templates(&ctx, auditor.clone(), Some("branch-b".into()))
            .await
            .map(|_| ()),
        load_topology_template(
            &ctx,
            auditor.clone(),
            "Weekend".into(),
            Some("branch-b".into()),
        )
        .await
        .map(|_| ()),
        load_topology(&ctx, auditor.clone(), Some("branch-b".into()))
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "{denied:?}"
        );
    }
    // The unscoped writer (legacy shape, no assignment row) is unchanged.
    assert!(
        load_topology(&ctx, writer, Some("branch-b".into()))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn topology_reads_require_topology_read_or_write() {
    // Gate-debt slice B: the three read doors were session-only, so a
    // Staff (or zero-permission) session read any branch's diagram and
    // templates, and the unnamed legacy graph answered everyone. They
    // now require topology:read or topology:write (view follows
    // manage). Manager/Admin/Auditor presets hold the read key;
    // Staff/Custom do not.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    save_topology_template(
        &ctx,
        writer.clone(),
        "Weekend".into(),
        serde_json::json!({"nodes": []}),
        Some("branch-a".into()),
    )
    .await
    .unwrap();

    // Staff preset and a zero-permission custom role are denied on
    // all three doors, named branch and unnamed legacy alike.
    let staff = slice8_preset_token(&bridge, "role-staff", "staff-reader").await;
    let zero = {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES ('role-zero-topo', 'Zero', 'No grants', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        slice8_preset_token(&bridge, "role-zero-topo", "zero-reader").await
    };
    for denied_token in [staff, zero] {
        for branch in [Some("branch-a".to_owned()), None] {
            for denied in [
                load_topology(&ctx, denied_token.clone(), branch.clone())
                    .await
                    .map(|_| ()),
                load_topology_template(
                    &ctx,
                    denied_token.clone(),
                    "Weekend".into(),
                    branch.clone(),
                )
                .await
                .map(|_| ()),
                list_topology_templates(&ctx, denied_token.clone(), branch)
                    .await
                    .map(|_| ()),
            ] {
                assert!(
                    matches!(denied, Err(BridgeError::PermissionDenied(_))),
                    "{denied:?}"
                );
            }
        }
    }

    // Manager/Admin/Auditor presets (global shape) read named and
    // unnamed; a custom topology:write-only holder reads too.
    for (role_id, suffix) in [
        ("role-manager", "manager-reader"),
        ("role-admin", "admin-reader"),
        ("role-auditor", "auditor-reader"),
    ] {
        let token = slice8_preset_token(&bridge, role_id, suffix).await;
        for branch in [Some("branch-a".to_owned()), None] {
            assert!(
                load_topology(&ctx, token.clone(), branch.clone())
                    .await
                    .is_ok(),
                "{role_id} must read {branch:?}"
            );
            assert!(
                list_topology_templates(&ctx, token.clone(), branch)
                    .await
                    .is_ok(),
                "{role_id} must list templates"
            );
        }
        assert!(
            load_topology_template(&ctx, token, "Weekend".into(), Some("branch-a".into()))
                .await
                .unwrap()
                .is_some(),
            "{role_id} must load the template"
        );
    }
    assert!(
        load_topology(&ctx, writer.clone(), None).await.is_ok(),
        "topology:write alone reads the unnamed graph"
    );
    assert!(
        list_topology_templates(&ctx, writer, Some("branch-a".into()))
            .await
            .is_ok(),
        "topology:write alone lists templates"
    );
}

#[tokio::test]
async fn topology_reads_scoped_manager_own_branch_only() {
    // Slice B unnamed-branch hole: a branch-scoped Manager read the
    // legacy unscoped graph by naming no branch. Scoped callers are
    // denied the unnamed graph and other branches; their own branch
    // reads, and a branches_all scoped caller (every branch) may
    // read the unnamed graph like a global holder.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let scoped = slice8_preset_token(&bridge, "role-manager", "scoped-manager").await;
    slice8_assign_branches(
        &bridge,
        "scoped-manager",
        "role-manager",
        Some(vec!["branch-a".into()]),
    )
    .await;

    for branch in [Some("branch-a".to_owned())] {
        assert!(
            load_topology(&ctx, scoped.clone(), branch.clone())
                .await
                .is_ok()
        );
        assert!(
            list_topology_templates(&ctx, scoped.clone(), branch.clone())
                .await
                .is_ok()
        );
        assert!(
            load_topology_template(&ctx, scoped.clone(), "Weekend".into(), branch)
                .await
                .is_ok()
        );
    }
    for branch in [Some("branch-b".to_owned()), None] {
        for denied in [
            load_topology(&ctx, scoped.clone(), branch.clone())
                .await
                .map(|_| ()),
            load_topology_template(&ctx, scoped.clone(), "Weekend".into(), branch.clone())
                .await
                .map(|_| ()),
            list_topology_templates(&ctx, scoped.clone(), branch)
                .await
                .map(|_| ()),
        ] {
            assert!(
                matches!(denied, Err(BridgeError::PermissionDenied(_))),
                "{denied:?}"
            );
        }
    }

    let all_branches = slice8_preset_token(&bridge, "role-manager", "all-manager").await;
    slice8_assign_branches(&bridge, "all-manager", "role-manager", None).await;
    assert!(
        load_topology(&ctx, all_branches.clone(), None)
            .await
            .is_ok(),
        "branches_all scoped holder reads the unnamed graph"
    );
    assert!(
        load_topology(&ctx, all_branches, Some("branch-b".into()))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn topology_revisions_refuse_branch_outside_assignment() {
    // Slice B: revision history rode audit:view unscoped — a
    // branch-scoped auditor read every branch's deploy history and
    // graphs, plus the unnamed legacy history. The branch-assignment
    // check now applies; audit:view is still required.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let scoped = slice8_preset_token(&bridge, "role-auditor", "scoped-auditor").await;
    slice8_assign_branches(
        &bridge,
        "scoped-auditor",
        "role-auditor",
        Some(vec!["branch-a".into()]),
    )
    .await;

    assert!(
        list_topology_revisions(&ctx, scoped.clone(), Some("branch-a".into()), None)
            .await
            .is_ok(),
        "own branch history reads"
    );
    assert_eq!(
        load_topology_revision(&ctx, scoped.clone(), Some("branch-a".into()), 1)
            .await
            .unwrap()
            .status,
        "not-found"
    );
    for branch in [Some("branch-b".to_owned()), None] {
        assert!(
            matches!(
                list_topology_revisions(&ctx, scoped.clone(), branch.clone(), None).await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "scoped auditor must not list {branch:?} history"
        );
        assert!(
            matches!(
                load_topology_revision(&ctx, scoped.clone(), branch, 1).await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "scoped auditor must not load another branch's revision graph"
        );
    }

    // Global auditor still reads the unnamed history.
    let global = slice8_preset_token(&bridge, "role-auditor", "global-auditor").await;
    assert!(
        list_topology_revisions(&ctx, global.clone(), None, None)
            .await
            .is_ok()
    );
    assert!(load_topology_revision(&ctx, global, None, 1).await.is_ok());
}

#[tokio::test]
async fn slice8_load_topology_refusals_corrupt_and_legacy() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    assert!(matches!(
        load_topology(&ctx, "ghost".into(), None).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        load_topology(&ctx, writer.clone(), Some("a/b".into())).await,
        Err(BridgeError::Invalid(_))
    ));
    // Nothing saved yet: None, scoped or not.
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        load_topology(&ctx, writer.clone(), Some("branch-a".into()))
            .await
            .unwrap()
            .is_none()
    );

    // Legacy unscoped diagram naming branch-a: branch-a may read it,
    // branch-b must not (no cross-branch leak), unscoped reads it raw.
    let legacy = crate::topology::semantics::topology_envelope_json(
        &[slice8_branch_node("branch-a")],
        &[],
        7,
        &[],
    )
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, &legacy).unwrap();
    }
    let seen = load_topology(&ctx, writer.clone(), Some("branch-a".into()))
        .await
        .unwrap()
        .expect("matching branch reads the legacy diagram");
    assert_eq!(seen["revision"], 7);
    assert!(
        load_topology(&ctx, writer.clone(), Some("branch-b".into()))
            .await
            .unwrap()
            .is_none(),
        "ambiguous legacy geometry is never leaked into another branch"
    );

    // Corrupt stored JSON is an Internal error, not a silent None.
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(
            &conn,
            &format!("{TOPOLOGY_SETTING_KEY}/branch-c"),
            "{not json",
        )
        .unwrap();
        // Envelope whose node lacks the id the editor keys by: load refuses.
        let bad_shape = crate::topology::semantics::topology_envelope_json(
            &[serde_json::json!({"type": "branch-location"})],
            &[],
            1,
            &[],
        )
        .unwrap();
        kasirmu_core::Settings::set(
            &conn,
            &format!("{TOPOLOGY_SETTING_KEY}/branch-d"),
            &bad_shape,
        )
        .unwrap();
    }
    assert!(matches!(
        load_topology(&ctx, writer.clone(), Some("branch-c".into())).await,
        Err(BridgeError::Internal(_))
    ));
    assert!(matches!(
        load_topology(&ctx, writer.clone(), Some("branch-d".into())).await,
        Err(BridgeError::Internal(_))
    ));
}

#[tokio::test]
async fn slice8_apply_success_and_revision_doors() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    let first = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "slice8-req-1",
        Some("  opened the register  ".into()),
    )
    .await
    .unwrap();
    assert_eq!(first.revision, 1);

    // The committed diagram loads back through the read door (the
    // writer reads via view-follows-manage; audit:view alone cannot).
    assert!(matches!(
        load_topology(&ctx, auditor.clone(), None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let loaded = load_topology(&ctx, writer.clone(), None)
        .await
        .unwrap()
        .expect("applied diagram is loadable");
    assert_eq!(loaded["revision"], 1);
    assert_eq!(loaded["nodes"][0]["store_profile_id"], "default");

    // History reads ride audit:view; the writer alone is denied.
    assert!(matches!(
        list_topology_revisions(&ctx, writer.clone(), None, None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        load_topology_revision(&ctx, writer.clone(), None, 1).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_topology_revisions(&ctx, "ghost".into(), None, None).await,
        Err(BridgeError::InvalidSession)
    ));

    let history = list_topology_revisions(&ctx, auditor.clone(), None, Some(0))
        .await
        .unwrap();
    assert_eq!(history.len(), 1, "limit 0 clamps to 1, not to empty");
    assert_eq!(history[0].revision, 1);
    assert_eq!(
        history[0].change_note, "opened the register",
        "note is trimmed"
    );
    assert!(history[0].restorable);
    assert!(!history[0].pinned);

    let graph = load_topology_revision(&ctx, auditor.clone(), None, 1)
        .await
        .unwrap();
    assert_eq!(graph.status, "restorable");
    assert_eq!(graph.change_note, "opened the register");
    assert!(graph.diagram.is_some());
    assert!(graph.contract_schema_version.is_some());

    // Unknown revision answers not-found, not an error.
    let missing = load_topology_revision(&ctx, auditor.clone(), None, 99)
        .await
        .unwrap();
    assert_eq!(missing.status, "not-found");
    assert!(missing.diagram.is_none());

    // Pinning rides topology:write; the auditor is denied, ghost is
    // not-found, the real row flips and history reflects it.
    assert!(matches!(
        pin_topology_revision(&ctx, auditor.clone(), None, 1, true).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let ghost_pin = pin_topology_revision(&ctx, writer.clone(), None, 99, true)
        .await
        .unwrap();
    assert_eq!(ghost_pin.status, "not-found");
    assert!(!ghost_pin.restorable);
    let pinned = pin_topology_revision(&ctx, writer.clone(), None, 1, true)
        .await
        .unwrap();
    assert_eq!(pinned.status, "updated");
    assert!(pinned.pinned && pinned.restorable && !pinned.pruned_by_next_sweep);
    assert!(
        list_topology_revisions(&ctx, auditor.clone(), None, None)
            .await
            .unwrap()[0]
            .pinned
    );
    let unpinned = pin_topology_revision(&ctx, writer.clone(), None, 1, false)
        .await
        .unwrap();
    assert_eq!(unpinned.status, "updated");
    assert!(!unpinned.pinned);

    // A deflated row keeps its record; a corrupt envelope is Internal.
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = '{bad' WHERE branch_id = '' AND revision = 1",
            [],
        )
        .unwrap();
    }
    assert!(matches!(
        load_topology_revision(&ctx, auditor.clone(), None, 1).await,
        Err(BridgeError::Internal(_))
    ));
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = NULL WHERE branch_id = '' AND revision = 1",
            [],
        )
        .unwrap();
    }
    let deflated = load_topology_revision(&ctx, auditor.clone(), None, 1)
        .await
        .unwrap();
    assert_eq!(deflated.status, "deflated");
    assert_eq!(deflated.change_note, "opened the register");
    assert!(deflated.diagram.is_none());
    assert!(deflated.contract_schema_version.is_none());
}

#[tokio::test]
async fn slice8_apply_refusals_before_mutation() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    // Over-long change note refuses first, even for a ghost session.
    let err = slice8_apply(
        &ctx,
        "ghost",
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "slice8-note",
        Some("x".repeat(501)),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::TopologyValidation { ref code, .. }
            if code == "topology-change-note-too-long"),
        "got {err:?}"
    );

    assert!(matches!(
        slice8_apply(
            &ctx,
            "ghost",
            vec![],
            vec![],
            vec![],
            nodes.clone(),
            None,
            0,
            "r1",
            None
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    // audit:view cannot Apply.
    assert!(matches!(
        slice8_apply(
            &ctx,
            &auditor,
            vec![],
            vec![],
            vec![],
            nodes.clone(),
            None,
            0,
            "r2",
            None
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Invalid branch / request ids refuse as Invalid.
    assert!(matches!(
        slice8_apply(
            &ctx,
            &writer,
            vec![],
            vec![],
            vec![],
            nodes.clone(),
            Some("a/b".into()),
            0,
            "r3",
            None,
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        slice8_apply(
            &ctx,
            &writer,
            vec![],
            vec![],
            vec![],
            nodes.clone(),
            None,
            0,
            "a/b",
            None
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
    // Branch parameter disagreeing with the diagram's Branch Location.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        Some("other-branch".into()),
        0,
        "r4",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::TopologyValidation { ref code, .. }
            if code == "branch-id-mismatch"),
        "got {err:?}"
    );
    // Creation compiled to a different store than the Branch Location.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![CreateInstanceRequest {
            id: "slice8-ws".into(),
            type_key: "admin".into(),
            store_id: "elsewhere".into(),
            name: "Admin".into(),
            purpose_key: None,
            description: None,
            colour: None,
        }],
        vec![],
        vec![],
        nodes,
        None,
        0,
        "r5",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::TopologyValidation { ref code, .. }
            if code == "workspace-store-mismatch"),
        "got {err:?}"
    );

    // None of the refusals committed a diagram or a revision.
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        list_topology_revisions(&ctx, auditor.clone(), None, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn slice8_apply_replay_conflict_and_workspace_crud() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    // Create + update + archive ride one Apply.
    let first = slice8_apply(
        &ctx,
        &writer,
        vec![CreateInstanceRequest {
            id: "slice8-admin".into(),
            type_key: "admin".into(),
            store_id: "default".into(),
            name: "Slice Admin".into(),
            purpose_key: None,
            description: None,
            colour: None,
        }],
        vec![UpdateInstanceRequest {
            id: "default-admin".into(),
            name: "Renamed Admin".into(),
            purpose_key: None,
        }],
        vec!["default-kds".into()],
        nodes.clone(),
        None,
        0,
        "slice8-crud-1",
        None,
    )
    .await
    .unwrap();
    assert_eq!(first.revision, 1);
    {
        let store = bridge.db_manager().open_store("default").unwrap();
        let db = store.lock().unwrap();
        let row = |id: &str| -> (String, String) {
            db.query_row(
                "SELECT name, status FROM workspace_instances WHERE id = ?1",
                rusqlite::params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(row("slice8-admin").0, "Slice Admin");
        assert_eq!(row("default-admin").0, "Renamed Admin");
        assert_eq!(row("default-kds").1, "archived");
    }

    // Exact replay of the same request id + payload returns revision 1
    // without re-running the CRUD (the create would now collide).
    let replay = slice8_apply(
        &ctx,
        &writer,
        vec![CreateInstanceRequest {
            id: "slice8-admin".into(),
            type_key: "admin".into(),
            store_id: "default".into(),
            name: "Slice Admin".into(),
            purpose_key: None,
            description: None,
            colour: None,
        }],
        vec![UpdateInstanceRequest {
            id: "default-admin".into(),
            name: "Renamed Admin".into(),
            purpose_key: None,
        }],
        vec!["default-kds".into()],
        nodes.clone(),
        None,
        0,
        "slice8-crud-1",
        None,
    )
    .await
    .unwrap();
    assert_eq!(replay.revision, 1);

    // Same request id, different payload: refused as a reused id.
    assert!(matches!(
        slice8_apply(
            &ctx,
            &writer,
            vec![],
            vec![],
            vec![],
            vec![slice8_branch_node("default")],
            None,
            1,
            "slice8-crud-1",
            None,
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));

    // Fresh request id on a stale base revision: revision conflict.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "slice8-stale",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::TopologyValidation { ref code, .. }
            if code == "topology-revision-conflict"),
        "got {err:?}"
    );

    // A second Apply on the current base advances to revision 2.
    let second = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes,
        None,
        1,
        "slice8-crud-2",
        Some("second deploy".into()),
    )
    .await
    .unwrap();
    assert_eq!(second.revision, 2);
}

// ── Slice 12c: remaining topology door refusals + ledger branches ─

#[tokio::test]
async fn slice12c_ghost_session_refused_on_remaining_doors() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let branch = Some("branch-a".to_owned());

    // Template write/read/delete doors: session first, so a ghost
    // learns nothing and writes nothing.
    assert!(matches!(
        save_topology_template(
            &ctx,
            "ghost".into(),
            "Weekend".into(),
            serde_json::json!({"nodes": []}),
            branch.clone(),
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        load_topology_template(&ctx, "ghost".into(), "Weekend".into(), branch.clone()).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        delete_topology_template(&ctx, "ghost".into(), "Weekend".into(), branch).await,
        Err(BridgeError::InvalidSession)
    ));
    // Revision pin/load doors refuse a ghost before any gate or row.
    assert!(matches!(
        pin_topology_revision(&ctx, "ghost".into(), None, 1, true).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        load_topology_revision(&ctx, "ghost".into(), None, 1).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice12c_load_topology_corrupt_legacy_is_internal_not_none() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    // No branch-scoped diagram; the legacy unscoped value is corrupt.
    // A branch load must surface Internal, not silently answer None
    // (which would make the editor fall back to the preset and a
    // later Apply overwrite the only copy).
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, "{not json").unwrap();
    }
    assert!(matches!(
        load_topology(&ctx, writer.clone(), Some("branch-a".into())).await,
        Err(BridgeError::Internal(_))
    ));

    // A legacy envelope with an unsupported schema version refuses
    // through the belongs-to-branch check, again not as None.
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(
            &conn,
            TOPOLOGY_SETTING_KEY,
            r#"{"schema_version": 999, "revision": 1, "nodes": [], "wires": []}"#,
        )
        .unwrap();
    }
    assert!(matches!(
        load_topology(&ctx, writer, Some("branch-a".into())).await,
        Err(BridgeError::TopologyValidation { ref code, .. })
            if code == "unsupported-schema-version"
    ));
}

#[tokio::test]
async fn slice12c_apply_corrupt_request_ledger_is_internal_and_commits_nothing() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    let request_key =
        crate::topology::semantics::topology_apply_request_key("slice12c-corrupt-ledger").unwrap();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, &request_key, "{not json").unwrap();
    }
    assert!(matches!(
        slice8_apply(
            &ctx,
            &writer,
            vec![],
            vec![],
            vec![],
            nodes,
            None,
            0,
            "slice12c-corrupt-ledger",
            None,
        )
        .await,
        Err(BridgeError::Internal(_))
    ));
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none(),
        "a corrupt ledger must not let the Apply commit"
    );
    assert!(
        list_topology_revisions(&ctx, auditor, None, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn slice12c_apply_pre_fingerprint_ledger_entry_is_discarded() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    // A ledger entry with no fingerprint can only come from an
    // interrupted development build; it must NOT be honoured as an
    // idempotent success (its revision 99 is a lie) — the Apply
    // runs for real and lands revision 1.
    let request_key =
        crate::topology::semantics::topology_apply_request_key("slice12c-legacy-ledger").unwrap();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, &request_key, r#"{"revision": 99}"#).unwrap();
    }
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes,
        None,
        0,
        "slice12c-legacy-ledger",
        None,
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);
}

#[tokio::test]
async fn slice12c_apply_persists_resolved_issue_keys_in_envelope() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    // slice8_apply always passes None; drive the door directly so
    // the Some(...) arm (fingerprint + envelope) is exercised.
    let applied = apply_topology_diff(
        &ctx,
        writer.clone(),
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        vec![],
        None,
        0,
        "slice12c-resolved-keys".into(),
        Some(vec!["issue-a".into(), "issue-b".into()]),
        None,
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);

    let loaded = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("applied diagram loads back");
    assert_eq!(
        loaded["resolved_issue_keys"],
        serde_json::json!(["issue-a", "issue-b"])
    );
}

// ── Slice 19c: Apply failure/compensation doors ───────────────────

fn slice19c_creation(id: &str) -> CreateInstanceRequest {
    CreateInstanceRequest {
        id: id.into(),
        type_key: "admin".into(),
        store_id: "default".into(),
        name: "Slice19c Admin".into(),
        purpose_key: None,
        description: None,
        colour: None,
    }
}

fn slice19c_workspace_row(
    bridge: &crate::testing::TestBridge,
    id: &str,
) -> Option<(String, String)> {
    let store = bridge.db_manager().open_store("default").unwrap();
    let db = store.lock().unwrap();
    db.query_row(
        "SELECT name, status FROM workspace_instances WHERE id = ?1",
        rusqlite::params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .ok()
}

async fn slice19c_recovery_journal(ctx: &crate::ctx::BridgeCtx<'_>) -> Option<String> {
    let conn = ctx.db.lock().await;
    kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap()
}

#[tokio::test]
async fn slice19c_apply_ledger_fingerprint_without_revision_is_internal() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    let first = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "slice19c-ledger",
        None,
    )
    .await
    .unwrap();
    assert_eq!(first.revision, 1);

    // Keep the fingerprint (so the replay arm is entered) but strip the
    // revision: the door must not invent one (0 or 1) for a ledger it
    // cannot read back — an invented revision tells the caller a deploy
    // landed at a revision that may not exist.
    let request_key = topology_apply_request_key("slice19c-ledger").unwrap();
    {
        let conn = ctx.db.lock().await;
        let raw = kasirmu_core::Settings::get(&conn, &request_key)
            .unwrap()
            .expect("the first Apply wrote a ledger entry");
        let mut value: Value = serde_json::from_str(&raw).unwrap();
        value.as_object_mut().unwrap().remove("revision");
        kasirmu_core::Settings::set(&conn, &request_key, &value.to_string()).unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes,
        None,
        0,
        "slice19c-ledger",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("no revision")),
        "a fingerprint-matched ledger without a revision is Internal, got {err:?}"
    );
    let loaded = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("the original diagram is untouched");
    assert_eq!(loaded["revision"], 1);
}

#[tokio::test]
async fn slice19c_apply_without_subscription_row_refuses_before_journal() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }

    // Entitlement is loaded before the recovery journal is written, so a
    // missing subscription refuses with nothing journalled, nothing
    // created and no diagram — never a half-Apply recovery must clean up.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("slice19c-nosub")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "slice19c-nosub",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("subscription not found")),
        "got {err:?}"
    );
    assert!(slice19c_workspace_row(&bridge, "slice19c-nosub").is_none());
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(
        load_topology(&ctx, writer, None).await.unwrap().is_none(),
        "no diagram may commit without an entitlement answer"
    );
}

#[tokio::test]
async fn slice19c_apply_snapshot_of_unknown_update_refuses_before_journal() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    // The compensation snapshot is captured before any mutation: an
    // update naming a workspace that does not exist refuses there, so
    // no journal is left for a later Apply to "recover" against rows
    // this Apply never touched.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![UpdateInstanceRequest {
            id: "slice19c-ghost".into(),
            name: "Ghost".into(),
            purpose_key: None,
        }],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "slice19c-ghost-update",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("snapshot workspace slice19c-ghost")),
        "got {err:?}"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn slice19c_apply_crud_failure_clears_journal_and_spares_existing_workspace() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];
    let admin_before = slice19c_workspace_row(&bridge, "default-admin")
        .expect("the provisioned baseline carries default-admin");

    // A creation colliding with a PRE-EXISTING workspace fails inside
    // the CRUD transaction, which rolls back whole — nothing this Apply
    // wrote survives. The recovery journal must therefore be cleared
    // with the refusal: left behind, the next Apply's recovery would
    // compensate the journalled "creation" by DELETING default-admin,
    // a workspace that existed before this Apply was ever attempted.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("default-admin")],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "slice19c-duplicate",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err}").contains("already exists"),
        "the duplicate creation is the refusal, got {err:?}"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_none(),
        "a rolled-back CRUD batch leaves no recovery journal behind"
    );
    assert_eq!(
        slice19c_workspace_row(&bridge, "default-admin"),
        Some(admin_before.clone()),
        "the pre-existing workspace is untouched by the refused Apply"
    );

    // The next, clean Apply succeeds — and its recovery pass (finding
    // no journal) must not delete the pre-existing workspace either.
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes,
        None,
        0,
        "slice19c-after-duplicate",
        None,
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);
    assert_eq!(
        slice19c_workspace_row(&bridge, "default-admin"),
        Some(admin_before),
        "recovery after a refused Apply must never delete a pre-existing workspace"
    );
}

#[tokio::test]
async fn slice19c_apply_save_failure_compensates_workspace_and_diagram() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    let first = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "slice19c-savefail-1",
        None,
    )
    .await
    .unwrap();
    assert_eq!(first.revision, 1);
    let admin_before = slice19c_workspace_row(&bridge, "default-admin").unwrap();
    let kds_before = slice19c_workspace_row(&bridge, "default-kds").unwrap();

    // Break the diagram save AFTER the workspace CRUD commits: the
    // revision insert inside the save transaction has no table. The
    // Apply must compensate both databases — creation deleted, update
    // and archive restored from snapshot, previous diagram kept — and
    // clear the journal only once compensation has run.
    {
        let conn = ctx.db.lock().await;
        conn.execute("DROP TABLE topology_revisions", []).unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("slice19c-compensated")],
        vec![UpdateInstanceRequest {
            id: "default-admin".into(),
            name: "Renamed By Failed Apply".into(),
            purpose_key: None,
        }],
        vec!["default-kds".into()],
        nodes,
        None,
        1,
        "slice19c-savefail-2",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err}").contains("topology_revisions"),
        "the save failure itself is the reported error, got {err:?}"
    );
    assert!(
        slice19c_workspace_row(&bridge, "slice19c-compensated").is_none(),
        "the committed creation is compensated away"
    );
    assert_eq!(
        slice19c_workspace_row(&bridge, "default-admin"),
        Some(admin_before),
        "the rename is restored from the pre-Apply snapshot"
    );
    assert_eq!(
        slice19c_workspace_row(&bridge, "default-kds"),
        Some(kds_before),
        "the archive is restored from the pre-Apply snapshot"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    let loaded = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("the previous diagram survives the failed save");
    assert_eq!(loaded["revision"], 1);
}

#[tokio::test]
async fn slice19c_apply_audit_failure_is_non_fatal() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    // The audit record is deliberately not fatal: the revision row is
    // already committed when it is written, so an audit failure must
    // not tell the merchant their deploy did not happen.
    {
        let store = bridge.db_manager().open_store("default").unwrap();
        let db = store.lock().unwrap();
        db.execute("DROP TABLE audit_log", []).unwrap();
    }
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "slice19c-auditfail",
        None,
    )
    .await
    .expect("an audit write failure must not fail a committed Apply");
    assert_eq!(applied.revision, 1);
    let loaded = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("the diagram committed despite the audit failure");
    assert_eq!(loaded["revision"], 1);
}

#[tokio::test]
async fn slice19c_apply_unsafe_store_ids_refused_at_the_gate() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    // A diagram naming a path-traversal store id: the ownership gate
    // cannot open that store DB and refuses path-free, before any
    // journal or mutation.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("../evil")],
        None,
        0,
        "slice19c-evil-effective",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("opening store db for topology gate")),
        "got {err:?}"
    );

    // The same refusal when the SESSION carries the unsafe store id
    // and the diagram itself is ordinary.
    let mut evil_session = bridge
        .sessions()
        .read()
        .unwrap()
        .get(&writer)
        .expect("the writer session is registered")
        .clone();
    evil_session.store_id = "../evil".into();
    bridge
        .sessions()
        .write()
        .unwrap()
        .insert("slice19c-evil-session".into(), evil_session);
    let err = slice8_apply(
        &ctx,
        "slice19c-evil-session",
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "slice19c-evil-session-apply",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("opening store db for topology gate")),
        "got {err:?}"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

// ── Slice 20d: Apply entitlement/journal arms + branch isolation ──

#[tokio::test]
async fn s20d_apply_warehouse_node_refused_on_free_tier_no_journal() {
    // The warehouse workspace is Premium+; a Free-tier Apply carrying a
    // warehouse node must refuse at the quota gate, before the recovery
    // journal or any diagram commit.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![
        slice8_branch_node("default"),
        serde_json::json!({
            "id": "wh-1", "type": "warehouse", "name": "Warehouse",
            "x": 1.0, "y": 0.0,
        }),
    ];
    let wires = vec![serde_json::json!({
        "id": "wire-wh-scope",
        "from_node_id": "branch-1",
        "to_node_id": "wh-1",
        "direction": "one-way",
        "from_port_id": "location-out",
        "to_port_id": "location-in",
        "relationship_type": "location",
    })];
    let err = apply_topology_diff(
        &ctx,
        writer.clone(),
        vec![],
        vec![],
        vec![],
        nodes,
        wires,
        None,
        0,
        "s20d-warehouse-free".into(),
        None,
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(ref m)
            if m.contains("warehouse quota") && m.contains("limit 0")),
        "got {err:?}"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s20d_apply_tampered_signature_refused_before_journal() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE tenant_subscription SET signature = 's20d-forged' WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s20d-forged-sub")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s20d-forged-sub",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        !matches!(err, BridgeError::PermissionDenied(_)),
        "a forged signature is an entitlement failure, not a permission answer: {err:?}"
    );
    assert!(slice19c_workspace_row(&bridge, "s20d-forged-sub").is_none());
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s20d_apply_clock_rollback_refused_before_journal() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO audit_log (id, action, user_id, created_at)
             VALUES ('s20d-future', 'login', 'user-1', '2099-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s20d-clock")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s20d-clock",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err}").to_lowercase().contains("clock"),
        "the refusal must name the clock rollback, got {err:?}"
    );
    assert!(slice19c_workspace_row(&bridge, "s20d-clock").is_none());
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s20d_apply_crud_failure_journal_clear_failure_is_reported() {
    // CRUD rolls back whole, so the journal must be cleared with the
    // refusal. If clearing itself fails, that second failure is reported
    // alongside the first — never silently kept for the next Apply's
    // recovery to act on.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let admin_before = slice19c_workspace_row(&bridge, "default-admin").unwrap();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(&format!(
            "CREATE TRIGGER s20d_block_journal_clear
             BEFORE DELETE ON settings
             WHEN OLD.key = '{TOPOLOGY_APPLY_RECOVERY_KEY}'
             BEGIN SELECT RAISE(ABORT, 's20d journal clear blocked'); END;"
        ))
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("default-admin")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s20d-clear-fails",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("already exists")
                && m.contains("recovery journal could not be cleared")),
        "both failures must be reported, got {err:?}"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_some(),
        "the journal that could not be cleared is still there, visibly"
    );
    assert_eq!(
        slice19c_workspace_row(&bridge, "default-admin"),
        Some(admin_before),
        "the pre-existing workspace is untouched"
    );
}

#[tokio::test]
async fn s20d_apply_save_failure_compensation_failure_keeps_journal() {
    // Diagram save fails after CRUD commits AND workspace compensation
    // fails: the journal stays so recovery can retry, and the error says
    // compensation is pending rather than reporting a clean refusal.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute("DROP TABLE topology_revisions", []).unwrap();
    }
    {
        let store = bridge.db_manager().open_store("default").unwrap();
        let db = store.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s20d_block_compensation
             BEFORE DELETE ON workspace_instances
             BEGIN SELECT RAISE(ABORT, 's20d compensation blocked'); END;",
        )
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s20d-uncompensated")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s20d-compensation-fails",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("workspace compensation pending")),
        "got {err:?}"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_some(),
        "the journal is kept until compensation succeeds"
    );
    assert!(
        slice19c_workspace_row(&bridge, "s20d-uncompensated").is_some(),
        "the creation compensation could not remove is still present"
    );
}

#[tokio::test]
async fn s20d_apply_save_failure_restore_failure_is_reported() {
    // Save fails, workspace compensation succeeds, but restoring the
    // previous diagram fails: reported as diagram compensation pending,
    // journal kept, previous diagram still the stored one.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];
    let first = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "s20d-restore-1",
        None,
    )
    .await
    .unwrap();
    assert_eq!(first.revision, 1);
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(&format!(
            "CREATE TRIGGER s20d_block_diagram_write
             BEFORE UPDATE ON settings
             WHEN OLD.key = '{TOPOLOGY_SETTING_KEY}'
             BEGIN SELECT RAISE(ABORT, 's20d diagram write blocked'); END;"
        ))
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s20d-restore-created")],
        vec![],
        vec![],
        nodes,
        None,
        1,
        "s20d-restore-2",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("diagram compensation pending")),
        "got {err:?}"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_some(),
        "the journal is kept until the diagram restore succeeds"
    );
    assert!(
        slice19c_workspace_row(&bridge, "s20d-restore-created").is_none(),
        "workspace compensation still ran before the restore attempt"
    );
    let loaded = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("the previous diagram is still stored");
    assert_eq!(loaded["revision"], 1);
}

#[tokio::test]
async fn s20d_apply_branch_scoped_revision_isolation() {
    // A branch-scoped Apply (branch_id matching the diagram's Branch
    // Location) commits under the branch key: its diagram, history, pin
    // and revision graph answer on that branch and nowhere else.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    let branch = Some("default".to_owned());
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        branch.clone(),
        0,
        "s20d-branch-apply",
        Some("branch deploy".into()),
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);
    let loaded = load_topology(&ctx, writer.clone(), branch.clone())
        .await
        .unwrap()
        .expect("the branch diagram loads on its branch");
    assert_eq!(loaded["revision"], 1);
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none(),
        "the unscoped graph was not written by a branch Apply"
    );
    let history = list_topology_revisions(&ctx, auditor.clone(), branch.clone(), None)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].change_note, "branch deploy");
    assert!(
        list_topology_revisions(&ctx, auditor.clone(), None, None)
            .await
            .unwrap()
            .is_empty(),
        "branch history does not leak into the unscoped history"
    );
    let graph = load_topology_revision(&ctx, auditor.clone(), branch.clone(), 1)
        .await
        .unwrap();
    assert_eq!(graph.status, "restorable");
    let unscoped = load_topology_revision(&ctx, auditor, None, 1)
        .await
        .unwrap();
    assert_eq!(unscoped.status, "not-found");
    let pinned = pin_topology_revision(&ctx, writer, branch, 1, true)
        .await
        .unwrap();
    assert_eq!(pinned.status, "updated");
    assert!(pinned.pinned);
}

#[tokio::test]
async fn s20d_template_doors_invalid_branch_and_unscoped_roundtrip() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let bad_branch = Some("a/b".to_owned());
    // Every template door refuses a key-forging branch id; the read doors
    // refuse it before even resolving the session.
    assert!(matches!(
        save_topology_template(
            &ctx,
            writer.clone(),
            "Weekend".into(),
            serde_json::json!({"nodes": []}),
            bad_branch.clone(),
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        delete_topology_template(&ctx, writer.clone(), "Weekend".into(), bad_branch.clone()).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        list_topology_templates(&ctx, "ghost".into(), bad_branch.clone()).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        load_topology_template(&ctx, "ghost".into(), "Weekend".into(), bad_branch).await,
        Err(BridgeError::Invalid(_))
    ));
    // The unscoped (legacy) namespace round-trips independently.
    save_topology_template(
        &ctx,
        writer.clone(),
        "Legacy".into(),
        serde_json::json!({"nodes": [{"id": "n1"}]}),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        list_topology_templates(&ctx, writer.clone(), None)
            .await
            .unwrap(),
        vec!["Legacy".to_owned()]
    );
    assert_eq!(
        load_topology_template(&ctx, writer.clone(), "Legacy".into(), None)
            .await
            .unwrap(),
        Some(serde_json::json!({"nodes": [{"id": "n1"}]}))
    );
    assert!(
        list_topology_templates(&ctx, writer.clone(), Some("branch-a".into()))
            .await
            .unwrap()
            .is_empty(),
        "an unscoped template is not visible under a branch"
    );
    assert!(
        delete_topology_template(&ctx, writer.clone(), "Legacy".into(), None)
            .await
            .unwrap()
    );
    assert!(
        !delete_topology_template(&ctx, writer, "Legacy".into(), None)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn s20d_list_revisions_limit_and_ghost_branch() {
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "s20d-limit-1",
        None,
    )
    .await
    .unwrap();
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes,
        None,
        1,
        "s20d-limit-2",
        None,
    )
    .await
    .unwrap();
    // An absurd limit clamps to the cap, not to an overflow or empty page.
    let all = list_topology_revisions(&ctx, auditor.clone(), None, Some(u32::MAX))
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].revision, 2, "newest first");
    let one = list_topology_revisions(&ctx, auditor.clone(), None, Some(1))
        .await
        .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].revision, 2);
    // A branch that never deployed: empty history, not-found graph and
    // pin — answers, not errors, and nothing is created by asking.
    let ghost_branch = Some("s20d-ghost-branch".to_owned());
    assert!(
        list_topology_revisions(&ctx, auditor.clone(), ghost_branch.clone(), None)
            .await
            .unwrap()
            .is_empty()
    );
    let graph = load_topology_revision(&ctx, auditor, ghost_branch.clone(), 1)
        .await
        .unwrap();
    assert_eq!(graph.status, "not-found");
    assert_eq!(graph.revision, 1, "the asked revision is echoed back");
    assert!(graph.diagram.is_none());
    let pin = pin_topology_revision(&ctx, writer, ghost_branch, 1, true)
        .await
        .unwrap();
    assert_eq!(pin.status, "not-found");
    assert!(!pin.restorable && !pin.pruned_by_next_sweep);
}

#[tokio::test]
async fn s20d_load_topology_legacy_without_branch_node_is_not_leaked() {
    // A legacy unscoped diagram with no Branch Location node cannot prove
    // which branch it belongs to, so a branch load answers None rather
    // than leaking it into whichever branch asks first.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let legacy = crate::topology::semantics::topology_envelope_json(
        &[serde_json::json!({
            "id": "ws-1", "type": "workspace", "name": "WS", "x": 0.0, "y": 0.0,
        })],
        &[],
        3,
        &[],
    )
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, &legacy).unwrap();
    }
    assert!(
        load_topology(&ctx, writer.clone(), Some("branch-a".into()))
            .await
            .unwrap()
            .is_none()
    );
    let unscoped = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("the legacy diagram still reads unscoped");
    assert_eq!(unscoped["revision"], 3);
}

// ── Slice 22b: probe key validation, Apply gate lock faults, ──────
// ── revision graph wire shape ──────────────────────────────────────

#[tokio::test]
async fn s22b_can_save_probe_refuses_a_branch_apply_would_refuse() {
    // The probe exists so the UI never offers a save Apply will
    // refuse. A branch id that would forge a settings-key segment is
    // refused by authorize/Apply as Invalid, so the probe must not
    // answer `true` for it — while still answering session and
    // permission refusals first, exactly as authorize does.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();

    for bad in ["a/b", "  ", ""] {
        assert!(
            matches!(
                can_save_topology(&ctx, writer.clone(), Some(bad.into())).await,
                Err(BridgeError::Invalid(_))
            ),
            "probe must refuse branch id {bad:?} the way Apply does"
        );
    }
    assert!(matches!(
        can_save_topology(&ctx, auditor, Some("a/b".into())).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        can_save_topology(&ctx, "ghost".into(), Some("a/b".into())).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(
        can_save_topology(&ctx, writer, Some("branch-a".into()))
            .await
            .unwrap(),
        "a well-formed branch still probes true for a writer"
    );
}

fn s22b_poison_store(bridge: &crate::testing::TestBridge, store_id: &str) {
    let conn = bridge.db_manager().open_store(store_id).unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());
}

#[tokio::test]
async fn s22b_apply_poisoned_session_store_lock_refuses_at_the_gate() {
    // The ownership gate locks the session store first; a poisoned
    // lock is an Internal fault naming the lock, before any journal
    // or diagram write.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    // token_granting sessions live in store-pin; the diagram names
    // the default store.
    s22b_poison_store(&bridge, "store-pin");

    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s22b-poison-session",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("store db lock")),
        "got {err:?}"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s22b_apply_poisoned_effective_store_lock_refuses_at_the_gate() {
    // Same fault on the effective (diagram) store: the gate must not
    // fall back to the session registry alone and authorize a write
    // into a store it could not read.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    s22b_poison_store(&bridge, "default");

    let err = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s22b-poison-effective",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("store db lock")),
        "got {err:?}"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s22b_revision_graph_wire_shape_omits_absent_fields() {
    // The browser keys off `status` and the presence of `diagram`;
    // absent optional fields must be omitted, not null, and a signed
    // row must carry its authority metadata through verbatim.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s22b-wire-1",
        Some("wire shape".into()),
    )
    .await
    .unwrap();

    let missing = load_topology_revision(&ctx, auditor.clone(), None, 99)
        .await
        .unwrap();
    let missing_json = serde_json::to_value(&missing).unwrap();
    assert_eq!(missing_json["status"], "not-found");
    assert_eq!(missing_json["revision"], 99);
    for absent in [
        "contractSchemaVersion",
        "diagram",
        "orgId",
        "actor",
        "keyId",
        "signature",
        "baseRevision",
    ] {
        assert!(
            missing_json.get(absent).is_none(),
            "not-found graph must omit {absent}: {missing_json}"
        );
    }

    // Stamp authority metadata on the committed row, as a signed
    // remote revision would carry it.
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE topology_revisions
             SET org_id = 'org-1', actor = 'actor-1', key_id = 'key-1',
                 signature = 'sig-1', base_revision = 0
             WHERE branch_id = '' AND revision = 1",
            [],
        )
        .unwrap();
    }
    let graph = load_topology_revision(&ctx, auditor.clone(), None, 1)
        .await
        .unwrap();
    assert_eq!(graph.org_id.as_deref(), Some("org-1"));
    assert_eq!(graph.actor.as_deref(), Some("actor-1"));
    assert_eq!(graph.key_id.as_deref(), Some("key-1"));
    assert_eq!(graph.signature.as_deref(), Some("sig-1"));
    assert_eq!(graph.base_revision, Some(0));
    let graph_json = serde_json::to_value(&graph).unwrap();
    assert_eq!(graph_json["status"], "restorable");
    assert_eq!(graph_json["orgId"], "org-1");
    assert_eq!(graph_json["keyId"], "key-1");
    assert_eq!(graph_json["baseRevision"], 0);
    assert!(graph_json["diagram"].is_object());
    assert!(graph_json["contractSchemaVersion"].is_number());

    // Deflated: the record and its metadata survive, the graph and
    // contract version do not.
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = NULL
             WHERE branch_id = '' AND revision = 1",
            [],
        )
        .unwrap();
    }
    let deflated = load_topology_revision(&ctx, auditor, None, 1)
        .await
        .unwrap();
    let deflated_json = serde_json::to_value(&deflated).unwrap();
    assert_eq!(deflated_json["status"], "deflated");
    assert_eq!(deflated_json["changeNote"], "wire shape");
    assert_eq!(deflated_json["orgId"], "org-1");
    assert_eq!(deflated_json["signature"], "sig-1");
    assert!(deflated_json.get("diagram").is_none());
    assert!(deflated_json.get("contractSchemaVersion").is_none());
}

#[tokio::test]
async fn s22b_revision_doors_over_broken_table_are_core_faults() {
    // With the revisions table gone, pin/list/load surface the Core
    // Db fault instead of an empty history or a not-found a merchant
    // would read as "never deployed".
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute("DROP TABLE topology_revisions", []).unwrap();
    }
    for (door, result) in [
        (
            "list",
            list_topology_revisions(&ctx, auditor.clone(), None, None)
                .await
                .map(|_| ()),
        ),
        (
            "load",
            load_topology_revision(&ctx, auditor, None, 1)
                .await
                .map(|_| ()),
        ),
        (
            "pin",
            pin_topology_revision(&ctx, writer, None, 1, true)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(
                &result,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "{door} over a broken revisions table must be a Core Db fault: {result:?}"
        );
    }
}

#[tokio::test]
async fn s22b_apply_into_the_session_store_itself_commits() {
    // The ordinary desktop shape: the diagram's Branch Location is
    // the session's own store, so gate and save build their registry
    // slice without a second store handle. The Apply must still
    // commit diagram, workspace and audit into that one store.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        // token_granting sessions live in store-pin; seed its location
        // row so the ownership gate can prove the branch is its own.
        let store = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store.lock().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO locations (id, name) VALUES ('store-pin', 'Pin Store')",
            [],
        )
        .unwrap();
    }
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![CreateInstanceRequest {
            id: "s22b-pin-admin".into(),
            type_key: "admin".into(),
            store_id: "store-pin".into(),
            name: "Pin Admin".into(),
            purpose_key: None,
            description: None,
            colour: None,
        }],
        vec![],
        vec![],
        vec![slice8_branch_node("store-pin")],
        Some("store-pin".into()),
        0,
        "s22b-session-store",
        Some("own store deploy".into()),
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);
    let loaded = load_topology(&ctx, writer, Some("store-pin".into()))
        .await
        .unwrap()
        .expect("the branch diagram loads back");
    assert_eq!(loaded["revision"], 1);
    assert_eq!(loaded["nodes"][0]["store_profile_id"], "store-pin");
    let store = bridge.db_manager().open_store("store-pin").unwrap();
    let db = store.lock().unwrap();
    let workspace_name: String = db
        .query_row(
            "SELECT name FROM workspace_instances WHERE id = 's22b-pin-admin'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(workspace_name, "Pin Admin");
    let audit_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'topology.apply'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_count, 1, "the audit record lands in the same store");
}

// ── Slice 23b: warehouse-capacity door, corrupt template, ─────────
// ── save-phase lock fault compensation ────────────────────────────

#[tokio::test]
async fn s23b_apply_warehouse_capacity_refused_at_the_door_until_dismissed() {
    // validate_warehouse_capacity had unit pins only; the Apply door
    // must actually call it (after the quota gate, before the journal)
    // and must pass the caller's resolved issue keys through, or a
    // direct IPC caller routes around the capacity invariant and a
    // merchant who dismissed the prompt can never deploy. Premium is
    // the tier where both gates are live: quota is unlimited there,
    // capacity routing is enforced.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE tenant_subscription
             SET tier_key = 'premium', status = 'active',
                 expires_at = '2099-01-01T00:00:00Z'
             WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    let nodes = vec![
        slice8_branch_node("default"),
        serde_json::json!({
            "id": "wh-1", "type": "warehouse", "name": "Warehouse",
            "x": 1.0, "y": 0.0,
            "metadata": { "stock": 5, "capacity": 10 },
        }),
    ];
    let wires = vec![serde_json::json!({
        "id": "wire-wh-scope",
        "from_node_id": "branch-1",
        "to_node_id": "wh-1",
        "direction": "one-way",
        "from_port_id": "location-out",
        "to_port_id": "location-in",
        "relationship_type": "location",
    })];
    let apply = |request_id: &'static str, resolved: Option<Vec<String>>| {
        let nodes = nodes.clone();
        let wires = wires.clone();
        let writer = writer.clone();
        let ctx = bridge.ctx();
        async move {
            apply_topology_diff(
                &ctx,
                writer,
                vec![],
                vec![],
                vec![],
                nodes,
                wires,
                None,
                0,
                request_id.into(),
                resolved,
                None,
            )
            .await
        }
    };

    // Room in the warehouse but no operational stock route and no
    // dismissal: refused at the capacity gate, nothing journalled.
    let err = apply("s23b-capacity", None).await.unwrap_err();
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none()
    );

    let issue_key = "node:wh-1:topology-validation-warehouse-missing-stock-routing".to_owned();
    if crate::testing::seeded_row_reaches_a_paid_tier() {
        assert!(
            matches!(err, BridgeError::TopologyValidation { ref code, .. }
                if code == "warehouse-missing-stock-routing"),
            "got {err:?}"
        );
        // The same diagram with the prompt explicitly dismissed
        // deploys: the resolved keys reach the capacity gate.
        let applied = apply("s23b-capacity-dismissed", Some(vec![issue_key]))
            .await
            .unwrap();
        assert_eq!(applied.revision, 1);
        let loaded = load_topology(&ctx, writer, None)
            .await
            .unwrap()
            .expect("the dismissed diagram committed");
        assert_eq!(loaded["revision"], 1);
    } else {
        // Release: the sentinel-stamped Premium row cannot verify, so
        // entitlement refuses before either warehouse gate — and a
        // dismissal key must not talk it past that refusal.
        assert!(
            !matches!(err, BridgeError::TopologyValidation { ref code, .. }
                if code == "warehouse-missing-stock-routing"),
            "an unverifiable row must not reach the capacity gate: {err:?}"
        );
        assert!(
            apply("s23b-capacity-dismissed", Some(vec![issue_key]))
                .await
                .is_err()
        );
        assert!(slice19c_recovery_journal(&ctx).await.is_none());
        assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn s23b_corrupt_template_loads_as_absent_but_stays_listed_and_deletable() {
    // A template value that no longer parses is reported absent so one
    // bad row cannot brick the panel — but its name still lists (the
    // list is built from keys) and the delete door can still remove
    // it, or the merchant is stuck with a ghost they can neither open
    // nor clear. A non-object payload is a legitimate template and
    // round-trips verbatim before the corruption.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let branch = Some("branch-a".to_owned());

    save_topology_template(
        &ctx,
        writer.clone(),
        "Array Draft".into(),
        serde_json::json!([{"id": "n1"}]),
        branch.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        load_topology_template(&ctx, writer.clone(), "Array Draft".into(), branch.clone())
            .await
            .unwrap(),
        Some(serde_json::json!([{"id": "n1"}])),
        "templates are opaque values, not validated diagrams"
    );

    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(
            &conn,
            &format!("{TOPOLOGY_SETTING_KEY}/branch-a/template/Array Draft"),
            "{not json",
        )
        .unwrap();
    }
    assert!(
        load_topology_template(&ctx, writer.clone(), "Array Draft".into(), branch.clone())
            .await
            .unwrap()
            .is_none(),
        "a corrupt template reads as absent, not as an error"
    );
    assert_eq!(
        list_topology_templates(&ctx, writer.clone(), branch.clone())
            .await
            .unwrap(),
        vec!["Array Draft".to_owned()],
        "the corrupt row still lists by name"
    );
    assert!(
        delete_topology_template(&ctx, writer.clone(), "Array Draft".into(), branch.clone())
            .await
            .unwrap(),
        "the corrupt row is still deletable"
    );
    assert_eq!(
        list_topology_templates(&ctx, writer, branch).await.unwrap(),
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn s23b_apply_save_phase_lock_fault_compensates_the_committed_crud() {
    // The diagram save re-opens and re-locks the session store AFTER
    // the workspace CRUD transaction has committed. A lock fault
    // there is a save failure like any other: the committed creations
    // must be compensated, the previous diagram kept and the journal
    // cleared — not left for the next Apply's recovery while the
    // merchant is told this deploy failed.
    //
    // The fault is injected between the phases: a poisoner thread
    // waits until the recovery journal exists (written immediately
    // before the CRUD batch), then poisons the session store lock
    // while a bulk creation batch keeps the CRUD phase busy. The
    // gate has already passed by then, so the first lock the fault
    // can bite is the save phase's.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();

    let global = std::sync::Arc::clone(ctx.db);
    let session_store = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            if let Ok(conn) = global.try_lock()
                && kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
                    .ok()
                    .flatten()
                    .is_some()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the recovery journal never appeared"
            );
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        let _guard = session_store.lock().unwrap();
        panic!("poison the session store lock between CRUD and save");
    });

    let creations: Vec<CreateInstanceRequest> = (0..8000)
        .map(|i| CreateInstanceRequest {
            id: format!("s23b-bulk-{i}"),
            type_key: "admin".into(),
            store_id: "default".into(),
            name: format!("Bulk {i}"),
            purpose_key: None,
            description: None,
            colour: None,
        })
        .collect();
    let err = slice8_apply(
        &ctx,
        &writer,
        creations,
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s23b-save-lock",
        None,
    )
    .await
    .unwrap_err();
    assert!(poisoner.join().is_err(), "the poisoner must have fired");
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("store db lock")),
        "the save-phase lock fault is the reported error, got {err:?}"
    );

    let store = bridge.db_manager().open_store("default").unwrap();
    let remaining: i64 = {
        let db = store.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE id LIKE 's23b-bulk-%'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        remaining, 0,
        "the committed CRUD batch is compensated away, not left behind"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_none(),
        "compensation clears the journal; recovery is not left pending"
    );
    assert!(
        load_topology(&ctx, writer, None).await.unwrap().is_none(),
        "no diagram committed for the failed save"
    );
}

// ── Slice 24b: revision-door branch validation, save-phase ────────
// ── store-open faults ─────────────────────────────────────────────

#[tokio::test]
async fn s24b_revision_doors_refuse_a_branch_every_other_door_refuses() {
    // Every topology door refuses an empty or key-forging branch id
    // (probe, authorize, templates, load, Apply). The revision doors
    // must agree: Some("") must not silently alias the unscoped
    // legacy graph, and "a/b" must not answer empty/not-found as if
    // it were a branch that never deployed. Permission and session
    // refusals still come first, so a denied caller learns nothing.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s24b-revision-doors",
        None,
    )
    .await
    .unwrap();

    for bad in ["", "  ", "a/b"] {
        let branch = Some(bad.to_owned());
        assert!(
            matches!(
                pin_topology_revision(&ctx, writer.clone(), branch.clone(), 1, true).await,
                Err(BridgeError::Invalid(_))
            ),
            "pin must refuse branch id {bad:?}"
        );
        assert!(
            matches!(
                list_topology_revisions(&ctx, auditor.clone(), branch.clone(), None).await,
                Err(BridgeError::Invalid(_))
            ),
            "list must refuse branch id {bad:?}"
        );
        assert!(
            matches!(
                load_topology_revision(&ctx, auditor.clone(), branch, 1).await,
                Err(BridgeError::Invalid(_))
            ),
            "load must refuse branch id {bad:?}"
        );
    }
    // The refused pin did not pin the unscoped row behind the error.
    let history = list_topology_revisions(&ctx, auditor.clone(), None, None)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert!(
        !history[0].pinned,
        "Some(\"\") must not alias the unscoped graph"
    );

    // Denied and ghost callers hear their own refusal first.
    assert!(matches!(
        pin_topology_revision(&ctx, auditor.clone(), Some("a/b".into()), 1, true).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_topology_revisions(&ctx, writer.clone(), Some("a/b".into()), None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        load_topology_revision(&ctx, "ghost".into(), Some("a/b".into()), 1).await,
        Err(BridgeError::InvalidSession)
    ));
    // A well-formed branch still answers normally.
    assert!(
        list_topology_revisions(&ctx, auditor, Some("branch-a".into()), None)
            .await
            .unwrap()
            .is_empty()
    );
}

/// Replace a store's database file with a directory while a bulk
/// Apply is in its CRUD phase, so the NEXT `open_store` for it
/// faults. The journal is the signal CRUD is imminent; the short
/// settle lets CRUD open its connection first, and the bulk batch
/// keeps it busy while the file is swapped.
fn s24b_break_store_open_during_crud(
    bridge: &crate::testing::TestBridge,
    ctx: &crate::ctx::BridgeCtx<'_>,
    store_id: &'static str,
) -> std::thread::JoinHandle<()> {
    let global = std::sync::Arc::clone(ctx.db);
    let manager = bridge.db_manager().clone();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            if let Ok(conn) = global.try_lock()
                && kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
                    .ok()
                    .flatten()
                    .is_some()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the recovery journal never appeared"
            );
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        manager.close_store(store_id);
        let path = manager.store_db_path(store_id);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        std::fs::create_dir(&path).expect("replace the store file with a directory");
    })
}

fn s24b_bulk_creations(prefix: &str) -> Vec<CreateInstanceRequest> {
    (0..8000)
        .map(|i| CreateInstanceRequest {
            id: format!("{prefix}-{i}"),
            type_key: "admin".into(),
            store_id: "default".into(),
            name: format!("Bulk {i}"),
            purpose_key: None,
            description: None,
            colour: None,
        })
        .collect()
}

#[tokio::test]
async fn s24b_apply_save_phase_session_store_open_fault_compensates() {
    // The diagram save re-opens the SESSION store after the CRUD
    // transaction commits. If that open faults, it is a save
    // failure like any other: the committed creations are
    // compensated, the journal cleared and no diagram committed —
    // not an escape that leaves the merchant told "failed" while
    // the workspaces stay.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let breaker = s24b_break_store_open_during_crud(&bridge, &ctx, "store-pin");

    let err = slice8_apply(
        &ctx,
        &writer,
        s24b_bulk_creations("s24b-session-open"),
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s24b-save-session-open",
        None,
    )
    .await
    .unwrap_err();
    breaker.join().expect("the breaker thread must have fired");
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("opening store db for topology save")
                && m.contains("store-pin")),
        "the save-phase open fault is the reported error, got {err:?}"
    );
    let store = bridge.db_manager().open_store("default").unwrap();
    let remaining: i64 = {
        let db = store.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE id LIKE 's24b-session-open-%'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(remaining, 0, "the committed CRUD batch is compensated away");
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s24b_apply_save_phase_effective_store_open_fault_keeps_journal() {
    // Same fault on the EFFECTIVE store: the save cannot open its
    // ownership registry, and compensation cannot open the store
    // either — so the error must say compensation is pending and
    // the recovery journal must survive for the next Apply/startup
    // to finish, rather than being cleared over uncompensated work.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let breaker = s24b_break_store_open_during_crud(&bridge, &ctx, "default");

    let err = slice8_apply(
        &ctx,
        &writer,
        s24b_bulk_creations("s24b-effective-open"),
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s24b-save-effective-open",
        None,
    )
    .await
    .unwrap_err();
    breaker.join().expect("the breaker thread must have fired");
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("opening store db for topology save")
                && m.contains("default")
                && m.contains("compensation pending")),
        "save fault + pending compensation is the reported error, got {err:?}"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_some(),
        "the journal survives while compensation is pending"
    );
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

// ── Slice 26e: topology command fault doors ────────────────────────
//
// The slice-25 measurement left commands.rs at 580/600 lines under the
// topology tests, with the uncovered regions concentrated in fault
// arms: broken settings/subscription tables, corrupt stored envelopes
// and journals, ledger/journal write faults, and the legacy-diagram
// gate refusal. Each test below drives one of those doors and asserts
// the fault kind plus that nothing was mutated, journalled or leaked
// by the refusal.

fn s26e_workspace_exists(bridge: &crate::testing::TestBridge, store_id: &str, id: &str) -> bool {
    let store = bridge.db_manager().open_store(store_id).unwrap();
    let db = store.lock().unwrap();
    db.query_row(
        "SELECT COUNT(*) > 0 FROM workspace_instances WHERE id = ?1",
        rusqlite::params![id],
        |r| r.get::<_, bool>(0),
    )
    .unwrap()
}

async fn s26e_setting(ctx: &crate::ctx::BridgeCtx<'_>, key: &str) -> Option<String> {
    let conn = ctx.db.lock().await;
    kasirmu_core::Settings::get(&conn, key).unwrap()
}

#[tokio::test]
async fn s26e_broken_settings_table_faults_read_template_and_apply_doors() {
    // With the settings table gone, every door that reads or writes it
    // must surface a Core fault — never an empty diagram, an empty
    // template list or a "nothing to delete" a merchant would read as
    // "my configuration is gone". The capability probe and authorize
    // answer from permissions alone and stay available.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    save_topology_template(
        &ctx,
        writer.clone(),
        "Weekend".into(),
        serde_json::json!({"nodes": []}),
        None,
    )
    .await
    .unwrap();
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-settings-1",
        None,
    )
    .await
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        conn.execute("DROP TABLE settings", []).unwrap();
    }

    assert!(
        can_save_topology(&ctx, writer.clone(), None).await.unwrap(),
        "the probe is a permission answer, not a storage-health answer"
    );
    assert_eq!(
        authorize_topology_write(&ctx, &writer, None).await.unwrap(),
        TOPOLOGY_SETTING_KEY
    );

    // Settings-backed doors fault as Core Platform; template list
    // queries the settings table directly and faults as Core Db.
    let doors: Vec<(&str, &str, Result<(), BridgeError>)> = vec![
        (
            "load",
            "Platform",
            load_topology(&ctx, writer.clone(), None).await.map(|_| ()),
        ),
        (
            "template load",
            "Platform",
            load_topology_template(&ctx, writer.clone(), "Weekend".into(), None)
                .await
                .map(|_| ()),
        ),
        (
            "template list",
            "Db",
            list_topology_templates(&ctx, writer.clone(), None)
                .await
                .map(|_| ()),
        ),
        (
            "template save",
            "Platform",
            save_topology_template(
                &ctx,
                writer.clone(),
                "Weekend".into(),
                serde_json::json!({"nodes": []}),
                None,
            )
            .await,
        ),
        (
            "template delete",
            "Platform",
            delete_topology_template(&ctx, writer.clone(), "Weekend".into(), None)
                .await
                .map(|_| ()),
        ),
        (
            "apply",
            "Platform",
            slice8_apply(
                &ctx,
                &writer,
                vec![slice19c_creation("s26e-settings-ws")],
                vec![],
                vec![],
                vec![slice8_branch_node("default")],
                None,
                1,
                "s26e-settings-2",
                None,
            )
            .await
            .map(|_| ()),
        ),
    ];
    for (door, expected_kind, result) in doors {
        assert!(
            matches!(
                &result,
                Err(BridgeError::Core { sub_kind, .. })
                    if format!("{sub_kind:?}") == expected_kind
            ),
            "{door} over a broken settings table must be a Core {expected_kind} fault: {result:?}"
        );
    }
    assert!(
        !s26e_workspace_exists(&bridge, "default", "s26e-settings-ws"),
        "the faulted Apply created nothing"
    );
    // Revision history lives in its own table and survives the fault.
    let history = list_topology_revisions(&ctx, auditor, None, None)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].revision, 1);
}

#[tokio::test]
async fn s26e_load_topology_envelope_shape_faults_are_not_healed_away() {
    // Load-time healing covers display corruption (ports, directions,
    // ghost wires), not envelope shape: a stored value that is not an
    // object, carries an unsupported schema version, or lacks the
    // nodes/wires arrays is a fault, not an empty diagram the editor
    // would then Apply over the real one.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let cases: [(&str, &str); 4] = [
        ("branch-string", "\"just a string\""),
        (
            "branch-version",
            "{\"schema_version\":999,\"nodes\":[],\"wires\":[]}",
        ),
        ("branch-no-wires", "{\"nodes\":[]}"),
        ("branch-no-nodes", "{\"wires\":[]}"),
    ];
    {
        let conn = ctx.db.lock().await;
        for (branch, raw) in cases {
            kasirmu_core::Settings::set(&conn, &format!("{TOPOLOGY_SETTING_KEY}/{branch}"), raw)
                .unwrap();
        }
    }
    for (branch, _) in cases {
        let err = load_topology(&ctx, writer.clone(), Some(branch.into()))
            .await
            .unwrap_err();
        if branch == "branch-version" {
            assert!(
                matches!(
                    err,
                    BridgeError::TopologyValidation { ref code, .. }
                        if code == "unsupported-schema-version"
                ),
                "an unsupported envelope version names its code, got {err:?}"
            );
        } else {
            assert!(
                matches!(err, BridgeError::Internal(_)),
                "{branch} envelope shape fault is Internal, got {err:?}"
            );
        }
    }

    // The same fault in the legacy unscoped slot faults a branch load
    // too: the legacy-ownership probe cannot prove the diagram belongs
    // elsewhere, so it must not answer None and hide the corruption.
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(
            &conn,
            TOPOLOGY_SETTING_KEY,
            "{\"schema_version\":999,\"nodes\":[],\"wires\":[]}",
        )
        .unwrap();
    }
    assert!(matches!(
        load_topology(&ctx, writer, Some("branch-fresh".into())).await,
        Err(BridgeError::TopologyValidation { ref code, .. })
            if code == "unsupported-schema-version"
    ));
}

#[tokio::test]
async fn s26e_apply_pre_fingerprint_ledger_remove_fault_keeps_ledger() {
    // A pre-fingerprint ledger entry is discarded before the Apply
    // proceeds. If that discard faults, the Apply must refuse with the
    // entry still in place — proceeding would treat an unbound request
    // id as fresh, and clearing it silently would lose the evidence.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let request_key = topology_apply_request_key("s26e-ledger-remove").unwrap();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, &request_key, "{\"revision\":7}").unwrap();
        conn.execute_batch(&format!(
            "CREATE TRIGGER s26e_block_ledger_delete
             BEFORE DELETE ON settings WHEN OLD.key = '{request_key}'
             BEGIN SELECT RAISE(ABORT, 's26e ledger delete blocked'); END;"
        ))
        .unwrap();
    }

    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-ledger-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-ledger-remove",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err}").contains("s26e ledger delete blocked"),
        "the discard fault is the reported error, got {err:?}"
    );
    assert_eq!(
        s26e_setting(&ctx, &request_key).await.as_deref(),
        Some("{\"revision\":7}"),
        "the unbound ledger entry survives the refused Apply"
    );
    assert!(!s26e_workspace_exists(&bridge, "default", "s26e-ledger-ws"));
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none()
    );

    // Once the fault clears, the same request id discards the stale
    // entry and commits as a fresh Apply at revision 1 — not the
    // ledger's invented 7.
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("DROP TRIGGER s26e_block_ledger_delete")
            .unwrap();
    }
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-ledger-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-ledger-remove",
        None,
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);
    assert!(s26e_workspace_exists(&bridge, "default", "s26e-ledger-ws"));
}

#[tokio::test]
async fn s26e_apply_recovery_journal_doors_block_or_finalize_before_gate() {
    // Corrupt journal: refuse, keep it verbatim, mutate nothing. A
    // journal the door cannot read might describe a half-committed
    // deploy; overwriting it would destroy the only recovery record.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, "{not json").unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-journal-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-journal-corrupt",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("invalid topology recovery journal")),
        "got {err:?}"
    );
    assert_eq!(
        slice19c_recovery_journal(&ctx).await.as_deref(),
        Some("{not json")
    );
    assert!(!s26e_workspace_exists(
        &bridge,
        "default",
        "s26e-journal-ws"
    ));
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());

    // Journal pending for another store: this Apply must not finalize
    // or overwrite another branch's recovery.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let foreign = serde_json::json!({
        "store_id": "other-store",
        "topology_branch_id": null,
        "creations": [],
        "snapshots": [],
        "previous_topology": null,
        "desired_topology": null,
    })
    .to_string();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, &foreign).unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-journal-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-journal-foreign",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("recovery is pending for store other-store")),
        "got {err:?}"
    );
    assert_eq!(
        slice19c_recovery_journal(&ctx).await.as_deref(),
        Some(foreign.as_str())
    );
    assert!(!s26e_workspace_exists(
        &bridge,
        "default",
        "s26e-journal-ws"
    ));

    // Legacy geometric diagram (no semantic fields): the effective
    // store falls back to the session store, so a journal pending for
    // the session store is finalized first — then the gate refuses
    // the diagram itself, with nothing mutated and no new journal.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let session_journal = serde_json::json!({
        "store_id": "store-pin",
        "topology_branch_id": null,
        "creations": [],
        "snapshots": [],
        "previous_topology": null,
        "desired_topology": null,
    })
    .to_string();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, &session_journal).unwrap();
    }
    let legacy_nodes = vec![serde_json::json!({
        "id": "store-1", "type": "store", "name": "Store", "x": 0.0, "y": 0.0
    })];
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![CreateInstanceRequest {
            id: "s26e-legacy-ws".into(),
            type_key: "admin".into(),
            store_id: "store-pin".into(),
            name: "Legacy Admin".into(),
            purpose_key: None,
            description: None,
            colour: None,
        }],
        vec![],
        vec![],
        legacy_nodes,
        None,
        0,
        "s26e-legacy",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::TopologyValidation { ref code, .. }
            if code == "semantic-contract-required"),
        "a legacy geometric Apply is refused at the gate, got {err:?}"
    );
    assert!(
        slice19c_recovery_journal(&ctx).await.is_none(),
        "the session store's pending journal was finalized before the gate"
    );
    assert!(!s26e_workspace_exists(
        &bridge,
        "store-pin",
        "s26e-legacy-ws"
    ));
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s26e_apply_corrupt_current_diagram_refuses_before_gate_and_journal() {
    // The revision check reads the stored envelope before the gate:
    // a corrupt current diagram faults there, verbatim preserved,
    // rather than being treated as revision 0 and overwritten.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, "{not json").unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-corrupt-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-corrupt-current",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("invalid topology JSON")),
        "got {err:?}"
    );
    assert_eq!(
        s26e_setting(&ctx, TOPOLOGY_SETTING_KEY).await.as_deref(),
        Some("{not json"),
        "the corrupt diagram is preserved for repair, not overwritten"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(!s26e_workspace_exists(
        &bridge,
        "default",
        "s26e-corrupt-ws"
    ));
}

#[tokio::test]
async fn s26e_apply_broken_subscription_table_refuses_before_journal() {
    // Entitlement load faults (table gone, not just row gone): the
    // Apply refuses before the recovery journal, so no compensation
    // is owed for a deploy that never started.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute("DROP TABLE tenant_subscription", []).unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-nosub-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-broken-subscription",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "a broken subscription table is a Core Db fault, got {err:?}"
    );
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(!s26e_workspace_exists(&bridge, "default", "s26e-nosub-ws"));
    assert!(load_topology(&ctx, writer, None).await.unwrap().is_none());
}

#[tokio::test]
async fn s26e_apply_recovery_journal_write_fault_refuses_before_crud() {
    // The journal is written BEFORE any store mutation: if that write
    // faults, the CRUD batch must never run — a workspace created
    // without a journal is exactly the unrecoverable half-Apply the
    // journal exists to prevent.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(&format!(
            "CREATE TRIGGER s26e_block_journal_insert
             BEFORE INSERT ON settings WHEN NEW.key = '{TOPOLOGY_APPLY_RECOVERY_KEY}'
             BEGIN SELECT RAISE(ABORT, 's26e journal write blocked'); END;
             CREATE TRIGGER s26e_block_journal_update
             BEFORE UPDATE ON settings WHEN NEW.key = '{TOPOLOGY_APPLY_RECOVERY_KEY}'
             BEGIN SELECT RAISE(ABORT, 's26e journal write blocked'); END;"
        ))
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-journal-write-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-journal-write",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err}").contains("s26e journal write blocked"),
        "the journal write fault is the reported error, got {err:?}"
    );
    assert!(!s26e_workspace_exists(
        &bridge,
        "default",
        "s26e-journal-write-ws"
    ));
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
    assert!(
        load_topology(&ctx, writer.clone(), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        list_topology_revisions(&ctx, auditor, None, None)
            .await
            .unwrap()
            .is_empty()
    );

    // The refused request left no ledger entry: the same request id
    // retries cleanly once the fault clears.
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "DROP TRIGGER s26e_block_journal_insert;
             DROP TRIGGER s26e_block_journal_update;",
        )
        .unwrap();
    }
    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-journal-write-ws")],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s26e-journal-write",
        None,
    )
    .await
    .unwrap();
    assert_eq!(applied.revision, 1);
    assert!(s26e_workspace_exists(
        &bridge,
        "default",
        "s26e-journal-write-ws"
    ));
}

#[tokio::test]
async fn s26e_apply_save_failure_clear_journal_fault_reports_both_and_keeps_journal() {
    // Save fails after CRUD commits; compensation restores both
    // databases; then clearing the journal faults. The caller must
    // hear BOTH facts — the save failed and the journal is still
    // pending — like every sibling compensation arm reports, or the
    // operator cannot tell a compensated deploy with a pending
    // journal from a plain settings fault. The journal itself must
    // survive so the next Apply/startup can finalize recovery.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "s26e-clearfail-1",
        None,
    )
    .await
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        conn.execute("DROP TABLE topology_revisions", []).unwrap();
        conn.execute_batch(&format!(
            "CREATE TRIGGER s26e_block_journal_delete
             BEFORE DELETE ON settings WHEN OLD.key = '{TOPOLOGY_APPLY_RECOVERY_KEY}'
             BEGIN SELECT RAISE(ABORT, 's26e journal delete blocked'); END;"
        ))
        .unwrap();
    }
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("s26e-clearfail-ws")],
        vec![],
        vec![],
        nodes,
        None,
        1,
        "s26e-clearfail-2",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("topology save failed")
                && m.contains("recovery journal could not be cleared")
                && m.contains("s26e journal delete blocked")),
        "save failure and pending journal are both reported, got {err:?}"
    );
    assert!(
        !s26e_workspace_exists(&bridge, "default", "s26e-clearfail-ws"),
        "compensation still removed the committed creation"
    );
    let loaded = load_topology(&ctx, writer, None)
        .await
        .unwrap()
        .expect("the previous diagram survives");
    assert_eq!(loaded["revision"], 1);
    assert!(
        slice19c_recovery_journal(&ctx).await.is_some(),
        "the journal survives while its clear is faulting"
    );
}

// ── Slice 27c: Apply log counts + audit-write fault arms ──────────
//
// The slice-26 measurement left commands.rs with three uncovered
// clusters: the `.len()` fields of the three Apply `tracing::info!`
// events (never evaluated without a subscriber, so no test had ever
// seen the counts an operator reads), the audit-write open/lock
// fault arms after a successful Apply, and two serialize `?` arms
// that cannot fault on `Value` inputs. The audit block is extracted
// to `write_topology_apply_audit` so its faults are driven directly
// instead of raced against a live Apply.

type S27cCaptureLog = std::sync::Arc<std::sync::Mutex<Vec<Vec<(String, String)>>>>;

#[derive(Debug, Clone, Default)]
struct S27cCapture(S27cCaptureLog);

impl tracing::Subscriber for S27cCapture {
    fn enabled(&self, _m: &tracing::Metadata) -> bool {
        true
    }
    fn event(&self, ev: &tracing::Event) {
        struct V(Vec<(String, String)>);
        impl tracing::field::Visit for V {
            fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                self.0.push((f.name().to_string(), val.to_string()));
            }
            fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                self.0.push((f.name().to_string(), format!("{val:?}")));
            }
        }
        let mut v = V(Vec::new());
        ev.record(&mut v);
        self.0.lock().unwrap().push(v.0);
    }
    fn new_span(&self, _s: &tracing::span::Attributes) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record) {}
    fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
    fn enter(&self, _i: &tracing::span::Id) {}
    fn exit(&self, _i: &tracing::span::Id) {}
}

fn s27c_event_fields<'a>(
    events: &'a [Vec<(String, String)>],
    message_part: &str,
) -> &'a [(String, String)] {
    events
        .iter()
        .find(|ev| {
            ev.iter()
                .any(|(k, v)| k == "message" && v.contains(message_part))
        })
        .unwrap_or_else(|| panic!("no event containing {message_part:?} in {events:?}"))
}

fn s27c_field<'a>(fields: &'a [(String, String)], key: &str) -> &'a str {
    fields
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("event has no {key} field: {fields:?}"))
}

#[tokio::test]
async fn s27c_apply_log_events_carry_the_real_batch_counts() {
    // An operator reconstructing a deploy from the log must see the
    // batch that actually ran: distinct creation/update/archive and
    // node/wire counts, so a swapped or stale field cannot pass.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    // Seed four workspaces: two to update, one to archive, one kept.
    slice8_apply(
        &ctx,
        &writer,
        vec![
            slice19c_creation("s27c-upd-a"),
            slice19c_creation("s27c-upd-b"),
            slice19c_creation("s27c-arc"),
            slice19c_creation("s27c-keep"),
        ],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "s27c-log-seed",
        None,
    )
    .await
    .unwrap();

    let capture = S27cCapture::default();
    let applied = {
        let _guard = tracing::subscriber::set_default(capture.clone());
        slice8_apply(
            &ctx,
            &writer,
            vec![
                slice19c_creation("s27c-new-a"),
                slice19c_creation("s27c-new-b"),
                slice19c_creation("s27c-new-c"),
            ],
            vec![
                UpdateInstanceRequest {
                    id: "s27c-upd-a".into(),
                    name: "Updated A".into(),
                    purpose_key: None,
                },
                UpdateInstanceRequest {
                    id: "s27c-upd-b".into(),
                    name: "Updated B".into(),
                    purpose_key: None,
                },
            ],
            vec!["s27c-arc".into()],
            nodes,
            None,
            1,
            "s27c-log-counts",
            None,
        )
        .await
        .unwrap()
    };
    assert_eq!(applied.revision, 2);

    let events = capture.0.lock().unwrap();
    for message in [
        "topology Apply: START",
        "opening store DB for workspace CRUD",
    ] {
        let fields = s27c_event_fields(&events, message);
        assert_eq!(s27c_field(fields, "creations"), "3", "{message}");
        assert_eq!(s27c_field(fields, "updates"), "2", "{message}");
        assert_eq!(s27c_field(fields, "archives"), "1", "{message}");
    }
    let saving = s27c_event_fields(&events, "workspace CRUD committed, saving diagram");
    assert_eq!(s27c_field(saving, "node_count"), "1");
    assert_eq!(s27c_field(saving, "wire_count"), "0");
}

fn s27c_revision_ctx<'a>(
    change_note: &'a str,
    user: &'a str,
) -> crate::topology::revisions::TopologyRevisionContext<'a> {
    crate::topology::revisions::TopologyRevisionContext {
        change_note,
        published_by: user,
        workspace_creations: 3,
        workspace_updates: 2,
        workspace_archives: 1,
        org_id: None,
        actor: Some(user),
        key_id: None,
        signature: None,
        base_revision: Some(1),
    }
}

#[tokio::test]
async fn s27c_audit_write_lands_in_the_effective_store() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let revision_ctx = s27c_revision_ctx("s27c audit", "user-1");
    crate::topology::commands::write_topology_apply_audit(
        &ctx,
        "default",
        Some("branch-a"),
        2,
        5,
        4,
        &revision_ctx,
    )
    .unwrap();

    let store = bridge.db_manager().open_store("default").unwrap();
    let db = store.lock().unwrap();
    let rows = kasirmu_core::Store::new(&db)
        .list_audit_entries(50, 0)
        .unwrap();
    let row = rows
        .iter()
        .find(|e| e.action == "topology.apply")
        .expect("the audit row lands in the effective store");
    assert_eq!(row.target_id.as_deref(), Some("branch-a"));
    let details: Value = serde_json::from_str(&row.details).unwrap();
    assert_eq!(details["revision"], 2);
    assert_eq!(details["nodes"], 5);
    assert_eq!(details["wires"], 4);
    assert_eq!(details["workspace_creations"], 3);
}

#[tokio::test]
async fn s27c_audit_write_open_fault_names_the_store_without_a_path() {
    // The store file replaced by a directory: the audit open faults
    // and the error names the store for the operator while leaking
    // no filesystem path (the M5/R3 discipline of its siblings).
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let manager = bridge.db_manager().clone();
    manager.close_store("default");
    let path = manager.store_db_path("default");
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    std::fs::create_dir(&path).expect("replace the store file with a directory");

    let revision_ctx = s27c_revision_ctx("s27c audit", "user-1");
    let err = crate::topology::commands::write_topology_apply_audit(
        &ctx,
        "default",
        None,
        2,
        1,
        0,
        &revision_ctx,
    )
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.contains("opening store db for topology audit")
                && m.contains("default")
                && !m.contains(&path.display().to_string())),
        "audit open fault names the store, not the path, got {err:?}"
    );
}

#[tokio::test]
async fn s27c_audit_write_poisoned_store_lock_is_internal() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let store = bridge.db_manager().open_store("default").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store.lock().unwrap();
        panic!("s27c poison the store lock");
    });
    assert!(poisoner.join().is_err(), "the poisoner must have panicked");

    let revision_ctx = s27c_revision_ctx("s27c audit", "user-1");
    let err = crate::topology::commands::write_topology_apply_audit(
        &ctx,
        "default",
        None,
        2,
        1,
        0,
        &revision_ctx,
    )
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("store db lock")),
        "poisoned audit lock is an Internal fault, got {err:?}"
    );
}

// ── Slice 34b: revision-envelope fault + committed-revision result ──

#[tokio::test]
async fn s34b_load_revision_with_corrupt_envelope_is_internal_not_not_found() {
    // A restorable row whose stored envelope no longer parses is a
    // fault, not an absent or deflated revision: answering either of
    // those would rewrite deploy history at the moment an operator is
    // reconstructing an incident. The history listing (metadata only)
    // must keep answering, and repairing the envelope restores the
    // graph read.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s34b-corrupt-revision",
        None,
    )
    .await
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = 'not-json'
             WHERE branch_id = '' AND revision = 1",
            [],
        )
        .unwrap();
    }

    let result = load_topology_revision(&ctx, auditor.clone(), None, 1).await;
    assert!(
        matches!(&result, Err(BridgeError::Internal(m))
            if m.contains("invalid topology revision JSON")),
        "a corrupt revision envelope is Internal, got {:?}",
        result.as_ref().map(|g| g.status)
    );
    let history = list_topology_revisions(&ctx, auditor.clone(), None, None)
        .await
        .unwrap();
    assert_eq!(history.len(), 1, "the record itself survives the fault");
    assert!(history[0].restorable);

    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = '{\"revision\":1}'
             WHERE branch_id = '' AND revision = 1",
            [],
        )
        .unwrap();
    }
    let graph = load_topology_revision(&ctx, auditor, None, 1)
        .await
        .expect("the repaired envelope reads back");
    assert_eq!(graph.status, "restorable");
    assert_eq!(graph.diagram.expect("diagram present")["revision"], 1);
}

#[tokio::test]
async fn s34b_apply_reports_its_committed_revision_not_a_reread() {
    // The save transaction returns the revision it committed. Apply
    // must report THAT revision: re-reading the envelope afterwards
    // can fault (or name a later writer's revision) after the deploy
    // has already committed, telling the merchant a committed deploy
    // failed. The trigger corrupts the envelope inside the save
    // transaction, after the revision row lands.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let auditor = slice8_auditor(&bridge).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER s34b_corrupt_envelope_after_revision
             AFTER INSERT ON topology_revisions
             BEGIN
                 UPDATE settings SET value = 'corrupt-after-commit'
                 WHERE key = 'oz-pos/topology';
             END;",
        )
        .unwrap();
    }

    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        vec![slice8_branch_node("default")],
        None,
        0,
        "s34b-committed-revision",
        None,
    )
    .await
    .expect("a committed Apply reports success even if a re-read would fault");
    assert_eq!(applied.revision, 1);

    // The trigger really fired, the revision row committed, and no
    // recovery journal was left behind.
    {
        let conn = ctx.db.lock().await;
        assert_eq!(
            kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
                .unwrap()
                .as_deref(),
            Some("corrupt-after-commit")
        );
    }
    let history = list_topology_revisions(&ctx, auditor, None, None)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].revision, 1);
    assert!(slice19c_recovery_journal(&ctx).await.is_none());
}

#[tokio::test]
async fn s34b_save_registries_slice_matches_the_gate_shape() {
    // The save boundary re-checks ownership against [global,
    // session, EFFECTIVE], collapsing to two registries when the
    // diagram names the session's own store — never a double-open
    // or double-lock of one database.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let global = ctx.db.lock().await;

    let same = crate::topology::commands::with_topology_save_registries(
        &ctx,
        &global,
        "store-pin",
        "store-pin",
        |registries| Ok(registries.len()),
    )
    .unwrap();
    assert_eq!(same, 2, "session == effective is one registry, not two");

    let distinct = crate::topology::commands::with_topology_save_registries(
        &ctx,
        &global,
        "store-pin",
        "default",
        |registries| Ok(registries.len()),
    )
    .unwrap();
    assert_eq!(distinct, 3, "a foreign effective store joins the slice");
}

#[tokio::test]
async fn s34b_save_registries_faults_never_reach_the_save() {
    // Each open/lock fault arm returns before the save closure
    // runs, so Apply's compensation path — not a half-save — owns
    // the failure. The effective-store lock arm is the one a live
    // Apply cannot reach deterministically (CRUD holds that lock).
    // Effective lock poisoned, session healthy.
    {
        let bridge = crate::testing::TestBridge::new();
        let ctx = bridge.ctx();
        s22b_poison_store(&bridge, "default");
        let global = ctx.db.lock().await;
        let ran = std::cell::Cell::new(false);
        let err = crate::topology::commands::with_topology_save_registries(
            &ctx,
            &global,
            "store-pin",
            "default",
            |_| {
                ran.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("store db lock")),
            "effective lock fault is Internal, got {err:?}"
        );
        assert!(!ran.get(), "the save must not run past a lock fault");
    }
    // Session lock poisoned.
    {
        let bridge = crate::testing::TestBridge::new();
        let ctx = bridge.ctx();
        s22b_poison_store(&bridge, "store-pin");
        let global = ctx.db.lock().await;
        let ran = std::cell::Cell::new(false);
        let err = crate::topology::commands::with_topology_save_registries(
            &ctx,
            &global,
            "store-pin",
            "default",
            |_| {
                ran.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("store db lock")),
            "session lock fault is Internal, got {err:?}"
        );
        assert!(!ran.get());
    }
    // Unsafe store ids fault at open, naming the store, path-free.
    for (session_store, effective_store) in [("../evil", "default"), ("store-pin", "../evil")] {
        let bridge = crate::testing::TestBridge::new();
        let ctx = bridge.ctx();
        let global = ctx.db.lock().await;
        let ran = std::cell::Cell::new(false);
        let err = crate::topology::commands::with_topology_save_registries(
            &ctx,
            &global,
            session_store,
            effective_store,
            |_| {
                ran.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Internal(m)
                if m.contains("opening store db for topology save")
                    && m.contains("../evil")),
            "open fault names the store, got {err:?}"
        );
        assert!(!ran.get());
    }
}

// ── Slice 35b: Apply stores the exact fingerprint and envelope ──────

#[tokio::test]
async fn s35b_apply_ledger_and_envelope_carry_the_serialised_payloads() {
    // The fingerprint and desired envelope are serialised under a
    // stated cannot-fail invariant. What must never drift is WHICH
    // payloads Apply serialises: the ledger entry a replay is judged
    // against must be the fingerprint of this exact request, and the
    // stored diagram must be the envelope of this exact graph at the
    // committed revision.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];

    let applied = slice8_apply(
        &ctx,
        &writer,
        vec![],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "s35b-ledger-envelope",
        None,
    )
    .await
    .expect("apply must commit");
    assert_eq!(applied.revision, 1);

    let expected_fingerprint =
        topology_apply_fingerprint("store-pin", None, 0, &[], &[], &[], &nodes, &[], &[]).unwrap();
    let ledger_raw = {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::get(
            &db,
            &topology_apply_request_key("s35b-ledger-envelope").unwrap(),
        )
        .unwrap()
        .expect("the Apply must leave its request ledger entry")
    };
    let ledger: Value = serde_json::from_str(&ledger_raw).unwrap();
    assert_eq!(ledger["revision"], 1);
    assert_eq!(
        ledger["fingerprint"], expected_fingerprint,
        "the ledger must bind the replay to this exact request"
    );

    let stored_raw = {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .expect("the Apply must store its diagram envelope")
    };
    assert_eq!(
        stored_raw,
        topology_envelope_json(&nodes, &[], 1, &[]).unwrap(),
        "the stored diagram must be this graph at the committed revision"
    );
}

#[tokio::test]
async fn s35b_recovery_journal_carries_the_desired_envelope() {
    // The desired envelope's only durable home before the save is
    // the recovery journal: after a crash, recovery compares the
    // stored diagram against exactly this string to decide whether
    // the deploy committed. It must be this graph at the NEXT
    // revision, byte for byte — a wrong revision there would make
    // recovery compensate a deploy that actually landed.
    let bridge = crate::testing::TestBridge::new();
    let writer = slice8_writer(&bridge).await;
    let ctx = bridge.ctx();
    let nodes = vec![slice8_branch_node("default")];
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(&format!(
            "CREATE TRIGGER s35b_block_journal_clear
             BEFORE DELETE ON settings
             WHEN OLD.key = '{TOPOLOGY_APPLY_RECOVERY_KEY}'
             BEGIN SELECT RAISE(ABORT, 's35b journal clear blocked'); END;"
        ))
        .unwrap();
    }
    // A duplicate creation rolls the CRUD batch back; the journal
    // clear then fails on the trigger, leaving the journal readable.
    let err = slice8_apply(
        &ctx,
        &writer,
        vec![slice19c_creation("default-admin")],
        vec![],
        vec![],
        nodes.clone(),
        None,
        0,
        "s35b-journal-envelope",
        None,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref m)
            if m.contains("recovery journal could not be cleared")),
        "got {err:?}"
    );

    let journal_raw = slice19c_recovery_journal(&ctx)
        .await
        .expect("the uncleared journal must still be there");
    let journal: Value = serde_json::from_str(&journal_raw).unwrap();
    assert_eq!(
        journal["desired_topology"],
        topology_envelope_json(&nodes, &[], 1, &[]).unwrap(),
        "the journal must carry this graph at the next revision"
    );
    assert_eq!(journal["previous_topology"], Value::Null);
}
