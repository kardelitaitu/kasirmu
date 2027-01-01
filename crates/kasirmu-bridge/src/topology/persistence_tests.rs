//! Unit tests for topology persistence: settings-key validation
//! (`topology_setting_key`, `topology_runtime_setting_key`) and the
//! diagram-payload validation gate.
//!
//! Mounted as `persistence_tests` beside `persistence.rs` in
//! `kasirmu_bridge::topology` via `#[path]`; the flat namespace resolves
//! through `use super::*`.
use super::*;
use crate::topology::model::TOPOLOGY_RUNTIME_SETTING_KEY;
use crate::topology::model::TOPOLOGY_SETTING_KEY;

// ── topology_setting_key ────────────────────────────────────

#[test]
fn topology_setting_key_none_returns_base() {
    let key = topology_setting_key(None).unwrap();
    assert_eq!(key, TOPOLOGY_SETTING_KEY);
}

#[test]
fn topology_setting_key_with_branch() {
    let key = topology_setting_key(Some("main")).unwrap();
    assert_eq!(key, format!("{TOPOLOGY_SETTING_KEY}/main"));
}

#[test]
fn topology_setting_key_empty_branch_rejected() {
    assert!(topology_setting_key(Some("")).is_err());
    assert!(topology_setting_key(Some("  ")).is_err());
}

#[test]
fn topology_setting_key_slash_rejected() {
    assert!(topology_setting_key(Some("a/b")).is_err());
}

#[test]
fn topology_setting_key_control_chars_rejected() {
    assert!(topology_setting_key(Some("branch\u{0}test")).is_err());
    assert!(topology_setting_key(Some("branch\u{1}test")).is_err());
}

#[test]
fn topology_setting_key_too_long_rejected() {
    let long = "a".repeat(201);
    assert!(topology_setting_key(Some(&long)).is_err());
}

#[test]
fn topology_setting_key_max_length_ok() {
    let ok = "a".repeat(200);
    assert!(topology_setting_key(Some(&ok)).is_ok());
}

// ── topology_runtime_setting_key ────────────────────────────

#[test]
fn topology_runtime_setting_key_base_returns_runtime_base() {
    let key = topology_runtime_setting_key(TOPOLOGY_SETTING_KEY).unwrap();
    assert_eq!(key, TOPOLOGY_RUNTIME_SETTING_KEY);
}

#[test]
fn topology_runtime_setting_key_branch_returns_runtime_branch() {
    let branch_key = format!("{TOPOLOGY_SETTING_KEY}/west");
    let key = topology_runtime_setting_key(&branch_key).unwrap();
    assert_eq!(key, format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/west"));
}

#[test]
fn topology_runtime_setting_key_invalid_prefix_rejected() {
    assert!(topology_runtime_setting_key("wrong-prefix").is_err());
}

// ── validate_topology_structure ─────────────────────────────

fn make_node(id: &str, node_type: &str) -> TopologyNodePayload {
    TopologyNodePayload {
        id: id.into(),
        node_type: node_type.into(),
        name: format!("Name {id}"),
        subtitle: None,
        x: 0.0,
        y: 0.0,
        tier_requirement: None,
        telemetry_badge: None,
        telemetry_status: None,
        metadata: None,
    }
}

fn make_wire(id: &str, from: &str, to: &str) -> TopologyWirePayload {
    TopologyWirePayload {
        id: id.into(),
        from_node_id: from.into(),
        to_node_id: to.into(),
        direction: WireDirection::OneWay,
        label: None,
        from_port: None,
        to_port: None,
    }
}

#[test]
fn validate_topology_empty_is_ok() {
    assert!(validate_topology_structure(&[], &[]).is_ok());
}

#[test]
fn validate_topology_single_node_no_wires() {
    let nodes = vec![make_node("n1", "store")];
    assert!(validate_topology_structure(&nodes, &[]).is_ok());
}

#[test]
fn validate_topology_valid_wire() {
    let nodes = vec![make_node("n1", "store"), make_node("n2", "workspace")];
    let wires = vec![make_wire("w1", "n1", "n2")];
    assert!(validate_topology_structure(&nodes, &wires).is_ok());
}

#[test]
fn validate_topology_duplicate_node_id_rejected() {
    let nodes = vec![make_node("n1", "store"), make_node("n1", "workspace")];
    let err = validate_topology_structure(&nodes, &[]).unwrap_err();
    assert!(format!("{err}").contains("duplicate node id"));
}

#[test]
fn validate_topology_unknown_node_type_rejected() {
    let nodes = vec![make_node("n1", "teleporter")];
    let err = validate_topology_structure(&nodes, &[]).unwrap_err();
    assert!(format!("{err}").contains("unknown type"));
}

#[test]
fn validate_topology_duplicate_wire_id_rejected() {
    let nodes = vec![make_node("n1", "store"), make_node("n2", "workspace")];
    let wires = vec![make_wire("w1", "n1", "n2"), make_wire("w1", "n2", "n1")];
    let err = validate_topology_structure(&nodes, &wires).unwrap_err();
    assert!(format!("{err}").contains("duplicate wire id"));
}

#[test]
fn validate_topology_unknown_wire_direction_rejected() {
    let nodes = vec![make_node("n1", "store"), make_node("n2", "workspace")];
    let mut wire = make_wire("w1", "n1", "n2");
    wire.direction = WireDirection::Unknown;
    let err = validate_topology_structure(&nodes, &[wire]).unwrap_err();
    assert!(format!("{err}").contains("unknown direction"));
}

#[test]
fn validate_topology_unknown_port_rejected() {
    let nodes = vec![make_node("n1", "store"), make_node("n2", "workspace")];
    let mut wire = make_wire("w1", "n1", "n2");
    wire.from_port = Some(PortName::Unknown);
    let err = validate_topology_structure(&nodes, &[wire]).unwrap_err();
    assert!(format!("{err}").contains("unknown port"));
}

#[test]
fn validate_topology_wire_references_unknown_node() {
    let nodes = vec![make_node("n1", "store")];
    let wires = vec![make_wire("w1", "n1", "nonexistent")];
    let err = validate_topology_structure(&nodes, &wires).unwrap_err();
    assert!(
        format!("{err}").contains("unknown from_node_id")
            || format!("{err}").contains("unknown to_node_id")
    );
}

#[test]
fn validate_topology_valid_wire_with_ports() {
    let nodes = vec![make_node("n1", "store"), make_node("n2", "workspace")];
    let mut wire = make_wire("w1", "n1", "n2");
    wire.from_port = Some(PortName::Right);
    wire.to_port = Some(PortName::Left);
    wire.direction = WireDirection::TwoWay;
    assert!(validate_topology_structure(&nodes, &[wire]).is_ok());
}

// ── validate_warehouse_quota ────────────────────────────────

fn wh_node(id: &str) -> Value {
    serde_json::json!({"id": id, "type": "warehouse", "name": "WH", "x": 0, "y": 0})
}

fn store_node_val(id: &str) -> Value {
    serde_json::json!({"id": id, "type": "store", "name": "Store", "x": 0, "y": 0})
}

#[test]
fn validate_warehouse_quota_no_warehouses_always_ok() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes = vec![store_node_val("n1")];
    assert!(validate_warehouse_quota(&nodes, &SubscriptionTier::Free).is_ok());
    assert!(validate_warehouse_quota(&nodes, &SubscriptionTier::Pro).is_ok());
}

#[test]
fn validate_warehouse_quota_free_tier_one_warehouse() {
    use kasirmu_core::subscription::SubscriptionTier;
    // The warehouse workspace is Premium+ only (owner's ruling 2026-09-29), so
    // Free caps warehouses at 0: a single one is already over quota.
    let nodes = vec![wh_node("n1")];
    let err = validate_warehouse_quota(&nodes, &SubscriptionTier::Free).unwrap_err();
    assert!(format!("{err}").contains("limit 0"));
}

#[test]
fn validate_warehouse_quota_free_tier_two_warehouses_rejected() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes = vec![wh_node("n1"), wh_node("n2")];
    let err = validate_warehouse_quota(&nodes, &SubscriptionTier::Free).unwrap_err();
    assert!(format!("{err}").contains("quota exceeded"));
}

#[test]
fn validate_warehouse_quota_plus_and_pro_are_also_zero() {
    use kasirmu_core::subscription::SubscriptionTier;
    // Store/Plus/Pro tiers keep every other workspace type, but not warehouses:
    // the gate moved to Premium+ for all three together. Free is asserted in its
    // own cases above; these three are the rest of the sub-Premium band.
    let nodes = vec![wh_node("n1")];
    for tier in [SubscriptionTier::Plus, SubscriptionTier::Pro] {
        let err = validate_warehouse_quota(&nodes, &tier).unwrap_err();
        assert!(
            format!("{err}").contains("limit 0"),
            "tier {tier:?} must cap at 0"
        );
    }
}

/// The legacy `OneTime` variant is gated exactly like the live sub-Premium tiers.
///
/// Separated from the case above rather than folded into its array, because
/// `OneTime` carries `#[deprecated]` ("legacy perpetual license — kept only for
/// database back-compat") and clippy's `-D warnings` lane refuses the reference.
/// The assertion is still worth making — a row written before the Premium+ ruling
/// can still hold this tier in the field, and the quota path must not let it
/// through — so the deprecation is acknowledged here instead of avoided.
#[test]
#[allow(deprecated)]
fn validate_warehouse_quota_legacy_one_time_is_also_zero() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes = vec![wh_node("n1")];
    let err = validate_warehouse_quota(&nodes, &SubscriptionTier::OneTime).unwrap_err();
    assert!(
        format!("{err}").contains("limit 0"),
        "legacy OneTime must cap at 0"
    );
}

#[test]
fn validate_warehouse_quota_no_limit_for_tier_without_cap() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes: Vec<Value> = (0..100).map(|i| wh_node(&format!("w{i}"))).collect();
    // Premium/Enterprise have no warehouse cap (§3).
    assert!(validate_warehouse_quota(&nodes, &SubscriptionTier::Premium).is_ok());
    assert!(validate_warehouse_quota(&nodes, &SubscriptionTier::Enterprise).is_ok());
}

// ── validate_diagram_payloads ───────────────────────────────

#[test]
fn validate_diagram_payloads_empty_is_ok() {
    assert!(validate_diagram_payloads(&[], &[]).is_ok());
}

#[test]
fn validate_diagram_payloads_valid_node_wire() {
    let nodes = vec![serde_json::json!({"id":"n1","type":"store","name":"S","x":0,"y":0})];
    let wires = vec![];
    assert!(validate_diagram_payloads(&nodes, &wires).is_ok());
}

#[test]
fn validate_diagram_payloads_invalid_node_type_rejected() {
    let nodes = vec![serde_json::json!({"id":"n1","type":"teleporter","name":"S","x":0,"y":0})];
    let err = validate_diagram_payloads(&nodes, &[]).unwrap_err();
    assert!(
        format!("{err}").contains("unknown type") || format!("{err}").contains("invalid topology")
    );
}

#[test]
fn validate_diagram_payloads_branch_location_mapped_to_store() {
    // "branch-location" should be silently mapped to "store"
    let nodes =
        vec![serde_json::json!({"id":"n1","type":"branch-location","name":"S","x":0,"y":0})];
    assert!(validate_diagram_payloads(&nodes, &[]).is_ok());
}

#[test]
fn validate_diagram_payloads_invalid_json_rejected() {
    let nodes = vec![serde_json::json!({"missing_fields": true})];
    let err = validate_diagram_payloads(&nodes, &[]).unwrap_err();
    assert!(format!("{err}").contains("invalid topology nodes"));
}

// ── ADR #45 §4.2: template names and keys ───────────────────────────

#[test]
fn normalize_template_name_trims_and_keeps_inner_whitespace() {
    // A template name is a label the merchant reads, so "Weekend Setup" is
    // legitimate; only the surrounding padding is storage noise.
    assert_eq!(
        normalize_template_name("  Weekend Setup \n").unwrap(),
        "Weekend Setup"
    );
}

#[test]
fn normalize_template_name_keeps_unicode_labels() {
    assert_eq!(normalize_template_name("café").unwrap(), "café");
    assert_eq!(normalize_template_name("開店セット").unwrap(), "開店セット");
}

#[test]
fn normalize_template_name_rejects_empty_and_whitespace_only() {
    assert!(normalize_template_name("").is_err());
    assert!(normalize_template_name("   ").is_err());
    assert!(normalize_template_name("\t\n ").is_err());
}

#[test]
fn normalize_template_name_rejects_separators() {
    // The name is a key SEGMENT. A separator would let one template forge a key
    // outside the template namespace, or make listing ambiguous.
    assert!(normalize_template_name("a/b").is_err());
    assert!(normalize_template_name("a\\b").is_err());
    assert!(normalize_template_name("../apply-recovery").is_err());
}

#[test]
fn normalize_template_name_rejects_control_characters() {
    assert!(normalize_template_name("a\u{0}b").is_err());
    assert!(normalize_template_name("a\u{7}b").is_err());
}

#[test]
fn normalize_template_name_bounds_length_in_characters_not_bytes() {
    let at_limit = "a".repeat(MAX_TEMPLATE_NAME_CHARS);
    assert_eq!(
        normalize_template_name(&at_limit).unwrap().chars().count(),
        MAX_TEMPLATE_NAME_CHARS
    );
    assert!(normalize_template_name(&"a".repeat(MAX_TEMPLATE_NAME_CHARS + 1)).is_err());

    // Multibyte: 64 characters of Japanese is ~192 bytes. Counting bytes would
    // reject a perfectly short name for a Japanese-language store.
    let wide = "開".repeat(MAX_TEMPLATE_NAME_CHARS);
    assert!(wide.len() > MAX_TEMPLATE_NAME_CHARS * 2);
    assert_eq!(
        normalize_template_name(&wide).unwrap().chars().count(),
        MAX_TEMPLATE_NAME_CHARS
    );
}

#[test]
fn template_key_is_nested_under_the_branch_topology_key() {
    let topo = topology_setting_key(Some("main")).unwrap();
    let key = template_setting_key(&topo, "Weekend Setup");
    assert_eq!(
        key,
        format!("{TOPOLOGY_SETTING_KEY}/main/template/Weekend Setup")
    );
}

#[test]
fn template_prefix_is_a_strict_prefix_of_every_template_key() {
    // Listing filters by this prefix, so a key that did not start with it would
    // be invisible while still existing.
    let topo = topology_setting_key(Some("main")).unwrap();
    let prefix = template_key_prefix(&topo);
    assert!(template_setting_key(&topo, "a").starts_with(&prefix));
    assert!(template_setting_key(&topo, "café").starts_with(&prefix));
}

#[test]
fn unscoped_and_branch_templates_do_not_share_a_namespace() {
    // The legacy unscoped diagram must not see a branch's templates, or a
    // single-branch install would leak its templates into every branch view.
    let unscoped = template_key_prefix(&topology_setting_key(None).unwrap());
    let branch = template_key_prefix(&topology_setting_key(Some("main")).unwrap());
    assert!(!branch.starts_with(&unscoped[..unscoped.len() - 1]));
    assert_ne!(unscoped, branch);
}

#[test]
fn sort_template_names_is_case_insensitive_with_a_stable_tiebreak() {
    let sorted = sort_template_names(vec![
        "Zebra".into(),
        "apple".into(),
        "Banana".into(),
        "banana".into(),
    ]);
    assert_eq!(sorted, vec!["apple", "Banana", "banana", "Zebra"]);
}

#[test]
fn sort_template_names_is_a_total_order() {
    // The list is rendered from this order, so equal names must not shuffle.
    let a = sort_template_names(vec!["x".into(), "x".into(), "A".into()]);
    let b = sort_template_names(vec!["A".into(), "x".into(), "x".into()]);
    assert_eq!(a, b);
}

// ── topo15: recovery journal, save refusals, capacity branches ──────
//
// The cross-database Apply recovery cluster (persist/clear/restore/
// recover/snapshot/compensate) had no bridge-side tests: a crash between
// the workspace write and the global diagram write is exactly the state
// these helpers exist to unwind, so each refusal must leave the journal
// (and both databases) untouched for a retry.

fn topo15_conn() -> rusqlite::Connection {
    crate::testing::temp_conn()
}

fn topo15_creation(id: &str) -> CreateInstanceRequest {
    CreateInstanceRequest {
        id: id.into(),
        type_key: "store-pos".into(),
        store_id: "default".into(),
        name: format!("Created {id}"),
        description: None,
        colour: None,
        purpose_key: None,
    }
}

fn topo15_recovery(
    store_id: &str,
    creations: Vec<CreateInstanceRequest>,
    snapshots: Vec<WorkspaceApplySnapshot>,
    previous_topology: Option<String>,
    desired_topology: Option<String>,
) -> TopologyApplyRecovery {
    TopologyApplyRecovery {
        store_id: store_id.into(),
        topology_branch_id: None,
        creations,
        snapshots,
        previous_topology,
        desired_topology,
    }
}

// Seeds the row exactly as a topo15_creation Apply insert would store it
// (absent description empty, absent colour NULL, absent purpose 'general',
// status 'active'; callers pass the creation name): compensation only
// deletes a row still matching its creation payload, so a seed that
// differs in any compared field would survive compensation by design.
fn topo15_seed_store_workspace(tb: &crate::testing::TestBridge, id: &str, name: &str) {
    let conn = tb.db_manager().open_store("default").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO workspace_instances \
         (id, type_key, location_id, name, description, colour, purpose_key, status, last_accessed_at) \
         VALUES (?1, 'store-pos', 'default', ?2, '', NULL, 'general', 'active', \
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![id, name],
    )
    .unwrap();
}

fn topo15_store_workspace_field(
    tb: &crate::testing::TestBridge,
    id: &str,
    column: &str,
) -> Option<String> {
    let conn = tb.db_manager().open_store("default").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        &format!("SELECT {column} FROM workspace_instances WHERE id = ?1"),
        rusqlite::params![id],
        |row| row.get::<_, Option<String>>(0),
    )
    .ok()
    .flatten()
}

#[test]
fn topo15_restore_setting_writes_exact_previous_and_none_removes() {
    let conn = topo15_conn();
    kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, "current").unwrap();

    // Compensation must restore the EXACT prior bytes, legacy envelope
    // included — not a re-serialised approximation.
    restore_topology_setting(&conn, TOPOLOGY_SETTING_KEY, Some("{\"legacy\":true}")).unwrap();
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("{\"legacy\":true}")
    );

    // No previous diagram (first Apply) means the key disappears again.
    restore_topology_setting(&conn, TOPOLOGY_SETTING_KEY, None).unwrap();
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        None
    );
    // Removing an already-absent key is a retry-safe no-op.
    restore_topology_setting(&conn, TOPOLOGY_SETTING_KEY, None).unwrap();
}

#[test]
fn topo15_recovery_journal_persist_read_clear_roundtrip() {
    let conn = topo15_conn();
    let recovery = topo15_recovery(
        "default",
        vec![topo15_creation("ws-new")],
        vec![],
        Some("prev".into()),
        Some("desired".into()),
    );
    persist_topology_recovery(&conn, &recovery).unwrap();

    let raw = kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
        .unwrap()
        .expect("journal persisted");
    let parsed: TopologyApplyRecovery = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed.store_id, "default");
    assert_eq!(parsed.creations.len(), 1);
    assert_eq!(parsed.creations[0].id, "ws-new");
    assert_eq!(parsed.previous_topology.as_deref(), Some("prev"));
    assert_eq!(parsed.desired_topology.as_deref(), Some("desired"));

    clear_topology_recovery(&conn).unwrap();
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
    // Clearing twice (crash after clear, before ack) must not error.
    clear_topology_recovery(&conn).unwrap();
}

#[tokio::test]
async fn topo15_recover_without_journal_is_ok() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap();
    recover_pending_topology_apply_at_startup(ctx.db, ctx.db_manager, ctx.topology_apply_lock)
        .await
        .unwrap();
}

#[tokio::test]
async fn topo15_recover_wrong_store_refuses_and_retains_journal() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    {
        let db = ctx.db.lock().await;
        persist_topology_recovery(
            &db,
            &topo15_recovery("other-store", vec![], vec![], None, None),
        )
        .unwrap();
    }
    let err = recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(message) if message.contains("other-store")),
        "wrong-store journal must be an Internal refusal naming the owner"
    );
    // Retained: the owning store's recovery still needs it.
    let db = ctx.db.lock().await;
    assert!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY)
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn topo15_recover_desired_already_present_only_clears_journal() {
    // Crash AFTER the global commit: compensating would undo a successful
    // Apply, so recovery only finalises the journal.
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-created", "Created ws-created");
    {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::set(&db, TOPOLOGY_SETTING_KEY, "desired-json").unwrap();
        persist_topology_recovery(
            &db,
            &topo15_recovery(
                "default",
                vec![topo15_creation("ws-created")],
                vec![],
                Some("previous-json".into()),
                Some("desired-json".into()),
            ),
        )
        .unwrap();
    }
    recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap();

    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name").as_deref(),
        Some("Created ws-created"),
        "a committed Apply's creations must survive recovery"
    );
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("desired-json")
    );
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
}

#[tokio::test]
async fn topo15_recover_compensates_creations_snapshots_and_previous() {
    // Crash BEFORE the global commit: creations are deleted, mutated rows
    // restored from snapshots, previous diagram restored, journal cleared.
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-created", "Created ws-created");
    // The Apply renamed/repurposed/archived the seeded KDS before
    // crashing; description/colour were edited after the snapshot
    // (Apply CRUD never writes them), so compensation must preserve
    // those edits while restoring the Apply footprint.
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE workspace_instances SET name = 'Mutated', description = 'x', \
             colour = '#000000', purpose_key = 'changed', status = 'archived' \
             WHERE id = 'default-kds'",
            [],
        )
        .unwrap();
    }
    let snapshot = WorkspaceApplySnapshot {
        id: "default-kds".into(),
        name: "Kitchen Display".into(),
        description: "Kitchen order queue display".into(),
        colour: None,
        purpose_key: "general".into(),
        status: "active".into(),
    };
    {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::set(&db, TOPOLOGY_SETTING_KEY, "half-written").unwrap();
        persist_topology_recovery(
            &db,
            &topo15_recovery(
                "default",
                vec![topo15_creation("ws-created")],
                vec![snapshot],
                Some("previous-json".into()),
                Some("desired-json".into()),
            ),
        )
        .unwrap();
    }
    recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap();

    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name"),
        None,
        "compensated creation must be deleted"
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-kds", "name").as_deref(),
        Some("Kitchen Display")
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-kds", "status").as_deref(),
        Some("active")
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-kds", "purpose_key").as_deref(),
        Some("general")
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-kds", "description").as_deref(),
        Some("x"),
        "compensation preserves description Apply never writes"
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-kds", "colour").as_deref(),
        Some("#000000"),
        "compensation preserves colour Apply never writes"
    );
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("previous-json")
    );
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
}

#[tokio::test]
async fn topo15_recover_without_previous_removes_half_written_diagram() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::set(&db, TOPOLOGY_SETTING_KEY, "half-written").unwrap();
        persist_topology_recovery(&db, &topo15_recovery("default", vec![], vec![], None, None))
            .unwrap();
    }
    recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap();
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY).unwrap(),
        None
    );
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
}

#[tokio::test]
async fn topo15_recover_invalid_journal_is_internal_and_retained() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::set(&db, TOPOLOGY_APPLY_RECOVERY_KEY, "{not json").unwrap();
    }
    let err = recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(message) if message.contains("invalid topology recovery journal")),
        "corrupt journal must refuse, not silently drop compensation state"
    );
    // Startup recovery reads the store id first and refuses the same way.
    let err =
        recover_pending_topology_apply_at_startup(ctx.db, ctx.db_manager, ctx.topology_apply_lock)
            .await
            .unwrap_err();
    assert!(matches!(err, BridgeError::Internal(_)));
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY)
            .unwrap()
            .as_deref(),
        Some("{not json"),
        "an unreadable journal is retained for operator inspection"
    );
}

#[tokio::test]
async fn topo15_recover_at_startup_compensates_pending_apply() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-created", "Created ws-created");
    {
        let db = ctx.db.lock().await;
        persist_topology_recovery(
            &db,
            &topo15_recovery(
                "default",
                vec![topo15_creation("ws-created")],
                vec![],
                None,
                Some("desired-json".into()),
            ),
        )
        .unwrap();
    }
    recover_pending_topology_apply_at_startup(ctx.db, ctx.db_manager, ctx.topology_apply_lock)
        .await
        .unwrap();
    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name"),
        None
    );
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
}

#[tokio::test]
async fn topo15_snapshot_rows_dedups_updates_and_archives() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let updates = vec![
        UpdateInstanceRequest {
            id: "default-kds".into(),
            name: "Renamed".into(),
            purpose_key: None,
        },
        UpdateInstanceRequest {
            id: "default-admin".into(),
            name: "Renamed".into(),
            purpose_key: None,
        },
    ];
    // default-kds appears as both an update and an archive: one snapshot.
    let snapshots = snapshot_workspace_rows(
        ctx.db_manager,
        "default",
        &updates,
        &["default-kds".to_string()],
    )
    .await
    .unwrap();
    assert_eq!(snapshots.len(), 2);
    let kds = snapshots.iter().find(|s| s.id == "default-kds").unwrap();
    assert_eq!(kds.name, "Kitchen Display");
    assert_eq!(kds.status, "active");
    assert_ne!(kds.purpose_key, "");

    // Empty diff snapshots nothing.
    assert!(
        snapshot_workspace_rows(ctx.db_manager, "default", &[], &[])
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn topo15_snapshot_unknown_workspace_is_internal() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let err = snapshot_workspace_rows(
        ctx.db_manager,
        "default",
        &[],
        &["no-such-workspace".to_string()],
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(message) if message.contains("no-such-workspace")),
        "snapshotting a missing row must fail before any mutation"
    );
}

#[tokio::test]
async fn topo15_compensate_deletes_creations_and_restores_snapshots() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-created", "Created ws-created");
    let snapshot = WorkspaceApplySnapshot {
        id: "default-admin".into(),
        name: "Admin Restored".into(),
        description: "restored desc".into(),
        colour: Some("#abcdef".into()),
        purpose_key: "ops".into(),
        status: "active".into(),
    };
    // Post-snapshot state: Apply wrote name/purpose/status, while
    // description/colour carry edits Apply CRUD never writes, so
    // compensation restores the former and preserves the latter.
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE workspace_instances SET name = 'Applied', \
             description = 'edited later', colour = '#123456', \
             purpose_key = 'retail', status = 'archived' \
             WHERE id = 'default-admin'",
            [],
        )
        .unwrap();
    }
    // A snapshot whose row vanished meanwhile updates zero rows: the rest
    // of the compensation must still land (retry after partial unwind).
    let vanished = WorkspaceApplySnapshot {
        id: "already-gone".into(),
        name: "Gone".into(),
        description: String::default(),
        colour: None,
        purpose_key: "general".into(),
        status: "active".into(),
    };
    compensate_workspace_diff(
        ctx.db_manager,
        "default",
        &[topo15_creation("ws-created")],
        &[snapshot, vanished],
    )
    .await
    .unwrap();
    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name"),
        None
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-admin", "name").as_deref(),
        Some("Admin Restored")
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-admin", "description").as_deref(),
        Some("edited later"),
        "compensation preserves description Apply never writes"
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-admin", "colour").as_deref(),
        Some("#123456"),
        "compensation preserves colour Apply never writes"
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-admin", "purpose_key").as_deref(),
        Some("ops")
    );
    assert_eq!(
        topo15_store_workspace_field(&tb, "default-admin", "status").as_deref(),
        Some("active")
    );
}

fn topo15_store_node(id: &str) -> Value {
    serde_json::json!({"id": id, "type": "store", "name": "S", "x": 0, "y": 0})
}

#[test]
fn topo15_save_registries_revision_conflict_refuses_without_write() {
    let conn = topo15_conn();
    let revision = save_topology_json_at_key_with_registries(
        &conn,
        vec![topo15_store_node("n1")],
        vec![],
        TOPOLOGY_SETTING_KEY,
        &[],
        Some(0),
        None,
        &[&conn],
        None,
    )
    .unwrap();
    assert_eq!(revision, 1);
    let before = kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap();

    // A writer that planned against revision 0 loses to the committed 1.
    let err = save_topology_json_at_key_with_registries(
        &conn,
        vec![topo15_store_node("n2")],
        vec![],
        TOPOLOGY_SETTING_KEY,
        &[],
        Some(0),
        None,
        &[&conn],
        None,
    )
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::TopologyValidation { code, .. } if code == "topology-revision-conflict"),
        "stale expected_revision must surface the conflict code"
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        before,
        "a conflicted save writes nothing"
    );
}

#[test]
fn topo15_save_registries_request_ledger_clears_recovery_and_scopes_runtime() {
    let conn = topo15_conn();
    kasirmu_core::Settings::set(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, "stale-journal").unwrap();
    let branch_key = topology_setting_key(Some("west")).unwrap();
    let revision = save_topology_json_at_key_with_registries(
        &conn,
        vec![topo15_store_node("n1")],
        vec![],
        &branch_key,
        &["issue-1".to_string()],
        None,
        Some(("oz-pos/topology/apply-request/req-1", "fingerprint-1")),
        &[&conn],
        None,
    )
    .unwrap();
    assert_eq!(revision, 1);

    // Ledger + journal clear commit with the envelope.
    let ledger: Value = serde_json::from_str(
        &kasirmu_core::Settings::get(&conn, "oz-pos/topology/apply-request/req-1")
            .unwrap()
            .expect("request ledger written"),
    )
    .unwrap();
    assert_eq!(ledger["revision"], 1);
    assert_eq!(ledger["fingerprint"], "fingerprint-1");
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
    // Runtime plan is branch-scoped; the unscoped keys stay untouched.
    let runtime: Value = serde_json::from_str(
        &kasirmu_core::Settings::get(&conn, &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/west"))
            .unwrap()
            .expect("branch runtime plan written"),
    )
    .unwrap();
    assert_eq!(runtime["branch_id"], "west");
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        None
    );
    let envelope: Value = serde_json::from_str(
        &kasirmu_core::Settings::get(&conn, &branch_key)
            .unwrap()
            .expect("branch envelope written"),
    )
    .unwrap();
    assert_eq!(envelope["revision"], 1);
    assert_eq!(envelope["resolved_issue_keys"][0], "issue-1");
}

#[test]
fn topo15_save_registries_invalid_setting_key_refuses_without_write() {
    let conn = topo15_conn();
    let err = save_topology_json_at_key_with_registries(
        &conn,
        vec![topo15_store_node("n1")],
        vec![],
        "not-a-topology-key",
        &[],
        None,
        None,
        &[&conn],
        None,
    )
    .unwrap_err();
    assert!(matches!(err, BridgeError::Internal(_)));
    assert_eq!(
        kasirmu_core::Settings::get(&conn, "not-a-topology-key").unwrap(),
        None,
        "an unresolvable runtime key aborts before any write"
    );
}

#[test]
fn topo15_save_adapter_records_revision_row_for_branch() {
    let conn = topo15_conn();
    let registry = topo15_conn();
    let branch_key = topology_setting_key(Some("east")).unwrap();
    let ctx = TopologyRevisionContext::new("note", "user-1", 1, 2, 3);
    let revision = save_topology_json_at_key_with_revision(
        &conn,
        vec![topo15_store_node("n1")],
        vec![],
        &branch_key,
        &[],
        None,
        None,
        Some(&registry),
        Some(&ctx),
    )
    .unwrap();
    assert_eq!(revision, 1);
    let (branch_id, note, creations): (String, String, i64) = conn
        .query_row(
            "SELECT branch_id, change_note, workspace_creations FROM topology_revisions \
             WHERE revision = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(branch_id, "east");
    assert_eq!(note, "note");
    assert_eq!(creations, 1);
}

#[test]
fn topo15_warehouse_capacity_skips_tiers_and_incomplete_metadata() {
    use kasirmu_core::subscription::SubscriptionTier;
    let full = vec![serde_json::json!({
        "id": "wh-1", "type": "warehouse",
        "metadata": { "stock": 10, "capacity": 10 }
    })];
    let route = vec![serde_json::json!({
        "id": "w1", "to_node_id": "wh-1",
        "relationship_type": "stock-routing", "to_port_id": "stock-in"
    })];
    // Capacity routing is a Pro+ invariant; lower tiers never gate on it.
    for tier in [SubscriptionTier::Free, SubscriptionTier::Plus] {
        assert!(validate_warehouse_capacity(&full, &route, &tier, &[]).is_ok());
    }
    // Incomplete/non-numeric metadata cannot prove fullness: skip, never
    // invent a refusal from absent numbers.
    for node in [
        serde_json::json!({"id": "wh-1", "type": "warehouse"}),
        serde_json::json!({"id": "wh-1", "type": "warehouse", "metadata": {}}),
        serde_json::json!({"id": "wh-1", "type": "warehouse",
            "metadata": { "stock": "10", "capacity": 10 }}),
        serde_json::json!({"id": "wh-1", "type": "warehouse",
            "metadata": { "stock": 10 }}),
        serde_json::json!({"id": "ws-1", "type": "workspace",
            "metadata": { "stock": 10, "capacity": 10 }}),
    ] {
        assert!(
            validate_warehouse_capacity(&[node], &route, &SubscriptionTier::Pro, &[]).is_ok(),
            "incomplete capacity metadata must not refuse"
        );
    }
}

#[test]
fn topo15_warehouse_capacity_full_room_needs_operational_route_to_refuse() {
    use kasirmu_core::subscription::SubscriptionTier;
    let full = vec![serde_json::json!({
        "id": "wh-1", "type": "warehouse",
        "metadata": { "stock": 12, "capacity": 10 }
    })];
    // Over capacity alone is not a refusal: only routing MORE stock in is.
    assert!(validate_warehouse_capacity(&full, &[], &SubscriptionTier::Premium, &[]).is_ok());
    for wire in [
        // Location ownership edge into the warehouse.
        serde_json::json!({"id": "w1", "to_node_id": "wh-1",
            "relationship_type": "location", "to_port_id": "location-in"}),
        // Stock routing to a non-operational port.
        serde_json::json!({"id": "w1", "to_node_id": "wh-1",
            "relationship_type": "stock-routing", "to_port_id": "location-in"}),
        // Operational port but a non-stock relationship.
        serde_json::json!({"id": "w1", "to_node_id": "wh-1",
            "relationship_type": "generic", "to_port_id": "stock-in"}),
        // Operational route into a DIFFERENT warehouse.
        serde_json::json!({"id": "w1", "to_node_id": "wh-2",
            "relationship_type": "stock-routing", "to_port_id": "stock-in"}),
    ] {
        assert!(
            validate_warehouse_capacity(&full, &[wire], &SubscriptionTier::Enterprise, &[]).is_ok(),
            "only an operational stock route into THIS warehouse refuses"
        );
    }
}

#[test]
fn topo15_warehouse_capacity_transfer_route_and_room_with_route() {
    use kasirmu_core::subscription::SubscriptionTier;
    let full = vec![serde_json::json!({
        "id": "wh-1", "type": "warehouse",
        "metadata": { "stock": 10, "capacity": 10 }
    })];
    let transfer = vec![serde_json::json!({
        "id": "wire-t", "to_node_id": "wh-1",
        "relationship_type": "inventory-transfer", "to_port_id": "transfer-in"
    })];
    match validate_warehouse_capacity(&full, &transfer, &SubscriptionTier::Pro, &[]) {
        Err(BridgeError::TopologyValidation {
            code,
            node_id,
            wire_id,
            port_id,
            ..
        }) => {
            assert_eq!(code, "warehouse-at-capacity");
            assert_eq!(node_id.as_deref(), Some("wh-1"));
            assert_eq!(wire_id.as_deref(), Some("wire-t"));
            assert_eq!(port_id.as_deref(), Some("transfer-in"));
        }
        other => panic!("expected warehouse-at-capacity, got {other:?}"),
    }

    // Room + operational route is the healthy shape.
    let room = vec![serde_json::json!({
        "id": "wh-1", "type": "warehouse",
        "metadata": { "stock": 3, "capacity": 10 }
    })];
    assert!(validate_warehouse_capacity(&room, &transfer, &SubscriptionTier::Pro, &[]).is_ok());
    // Room + only a location edge still misses stock routing.
    let location_only = vec![serde_json::json!({
        "id": "w1", "to_node_id": "wh-1",
        "relationship_type": "location", "to_port_id": "location-in"
    })];
    assert!(matches!(
        validate_warehouse_capacity(&room, &location_only, &SubscriptionTier::Pro, &[]),
        Err(BridgeError::TopologyValidation { code, .. })
            if code == "warehouse-missing-stock-routing"
    ));
}

#[test]
fn topo15_template_invalid_names_refuse_without_writing() {
    let conn = topo15_conn();
    let key = topology_setting_key(Some("main")).unwrap();
    let payload = serde_json::json!({"nodes": []});
    for bad in ["", "  ", "a/b", "a\\b"] {
        assert!(
            matches!(
                template_save(&conn, &key, bad, &payload),
                Err(BridgeError::Invalid(_))
            ),
            "template_save must refuse {bad:?} as Invalid"
        );
        assert!(matches!(
            template_load(&conn, &key, bad),
            Err(BridgeError::Invalid(_))
        ));
        assert!(matches!(
            template_delete(&conn, &key, bad),
            Err(BridgeError::Invalid(_))
        ));
    }
    assert_eq!(template_list(&conn, &key).unwrap(), Vec::<String>::new());
    // Absent-but-valid loads as None and deletes as false.
    assert_eq!(template_load(&conn, &key, "never-saved").unwrap(), None);
    assert!(!template_delete(&conn, &key, "never-saved").unwrap());
}

#[test]
fn topo15_template_list_like_wildcards_do_not_leak_across_branches() {
    // `%` and `_` are legal branch-id characters and LIKE wildcards: the
    // SQL prefilter over-matches, so the prefix recheck is what keeps one
    // branch's templates out of another branch's panel.
    let conn = topo15_conn();
    let underscore = topology_setting_key(Some("a_b")).unwrap();
    let lookalike = topology_setting_key(Some("aXb")).unwrap();
    let percent = topology_setting_key(Some("a%b")).unwrap();
    let payload = serde_json::json!({"nodes": []});
    template_save(&conn, &underscore, "Mine", &payload).unwrap();
    template_save(&conn, &lookalike, "Theirs", &payload).unwrap();
    template_save(&conn, &percent, "Percent", &payload).unwrap();

    assert_eq!(template_list(&conn, &underscore).unwrap(), vec!["Mine"]);
    assert_eq!(template_list(&conn, &lookalike).unwrap(), vec!["Theirs"]);
    assert_eq!(template_list(&conn, &percent).unwrap(), vec!["Percent"]);
}

#[test]
fn topo15_compile_runtime_plan_defaults_missing_wire_fields() {
    let nodes = vec![
        serde_json::json!({"id": "a", "type": "workspace"}),
        // No id: cannot be a route endpoint, ignored by the index.
        serde_json::json!({"type": "workspace"}),
        // No type: target kind defaults to empty, route still compiles.
        serde_json::json!({"id": "b"}),
    ];
    let wires = vec![serde_json::json!({
        "from_node_id": "a", "to_node_id": "b"
    })];
    let plan = compile_topology_runtime_plan(&nodes, &wires, None);
    assert_eq!(plan["branch_id"], Value::Null);
    let routes = plan["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0]["wire_id"], "");
    assert_eq!(routes[0]["source_instance_id"], "a");
    assert_eq!(routes[0]["target_instance_id"], "b");
    assert_eq!(routes[0]["from_port_id"], "");
    assert_eq!(routes[0]["relationship_type"], "");
    assert_eq!(routes[0]["target_node_kind"], "");
}

#[test]
fn topo15_validate_diagram_payloads_rejects_malformed_wires() {
    let nodes = vec![topo15_store_node("n1")];
    let err = validate_diagram_payloads(&nodes, &[serde_json::json!({"id": "w1"})]).unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(message) if message.contains("invalid topology wires")),
        "a wire missing its endpoints must refuse as malformed"
    );
    // Ghost endpoints are structural refusals, not payload parse errors.
    let ghost = vec![serde_json::json!({
        "id": "w1", "from_node_id": "n1", "to_node_id": "ghost",
        "direction": "one-way"
    })];
    let err = validate_diagram_payloads(&nodes, &ghost).unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(message) if message.contains("unknown to_node_id")),
        "ghost endpoint must be named"
    );
}

// ── Slice 29c: persistence fault arms and save atomicity ────────────
//
// The topo15 cluster pins the recovery happy paths and refusals, but
// the fault arms underneath them — a settings write that aborts
// mid-save, a journal clear that faults after a committed Apply, a
// compensation delete that faults — could silently half-commit and
// no test would notice. Each fault below must leave every database
// exactly as it was, so the operation stays retryable.

fn s29c_block_settings_write(conn: &rusqlite::Connection, name: &str, key: &str) {
    conn.execute_batch(&format!(
        "CREATE TRIGGER {name}_insert BEFORE INSERT ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 's29c {name} blocked'); END; \
         CREATE TRIGGER {name}_update BEFORE UPDATE ON settings \
         WHEN NEW.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 's29c {name} blocked'); END;"
    ))
    .unwrap();
}

fn s29c_block_settings_delete(conn: &rusqlite::Connection, name: &str, key: &str) {
    conn.execute_batch(&format!(
        "CREATE TRIGGER {name} BEFORE DELETE ON settings \
         WHEN OLD.key = '{key}' \
         BEGIN SELECT RAISE(ABORT, 's29c {name} blocked'); END;"
    ))
    .unwrap();
}

#[test]
fn s29c_template_doors_fault_on_dropped_settings_never_absent() {
    // A corrupt template VALUE reads as absent by design; a missing
    // settings TABLE is a fault and must not impersonate absence —
    // the panel would show an empty template list and a save would
    // report success into the void.
    let conn = topo15_conn();
    let key = topology_setting_key(Some("main")).unwrap();
    let payload = serde_json::json!({"nodes": []});
    template_save(&conn, &key, "Weekend", &payload).unwrap();
    conn.execute_batch("DROP TABLE settings").unwrap();

    assert!(template_save(&conn, &key, "Weekend", &payload).is_err());
    assert!(
        template_load(&conn, &key, "Weekend").is_err(),
        "a dropped table is not an absent template"
    );
    assert!(template_list(&conn, &key).is_err());
    assert!(
        template_delete(&conn, &key, "Weekend").is_err(),
        "a dropped table is not a successful delete of nothing"
    );
}

#[test]
fn s29c_restore_persist_clear_faults_preserve_prior_state() {
    // Restore (Some): the write faults, the current diagram stays.
    let conn = topo15_conn();
    kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, "current").unwrap();
    s29c_block_settings_write(&conn, "s29c_restore", TOPOLOGY_SETTING_KEY);
    assert!(restore_topology_setting(&conn, TOPOLOGY_SETTING_KEY, Some("previous")).is_err());
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("current"),
        "a faulted restore must not half-replace the diagram"
    );

    // Restore (None): the delete faults, the diagram stays.
    let conn = topo15_conn();
    kasirmu_core::Settings::set(&conn, TOPOLOGY_SETTING_KEY, "current").unwrap();
    s29c_block_settings_delete(&conn, "s29c_restore_none", TOPOLOGY_SETTING_KEY);
    assert!(restore_topology_setting(&conn, TOPOLOGY_SETTING_KEY, None).is_err());
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("current")
    );

    // Persist journal: the write faults, no journal appears — Apply
    // must not proceed believing compensation is recorded.
    let conn = topo15_conn();
    s29c_block_settings_write(&conn, "s29c_persist", TOPOLOGY_APPLY_RECOVERY_KEY);
    let recovery = topo15_recovery("default", vec![], vec![], None, None);
    assert!(persist_topology_recovery(&conn, &recovery).is_err());
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );

    // Clear journal: the delete faults, the journal is retained for
    // the next recovery attempt.
    let conn = topo15_conn();
    persist_topology_recovery(&conn, &recovery).unwrap();
    s29c_block_settings_delete(&conn, "s29c_clear", TOPOLOGY_APPLY_RECOVERY_KEY);
    assert!(clear_topology_recovery(&conn).is_err());
    assert!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
            .unwrap()
            .is_some(),
        "a faulted clear retains the journal"
    );
}

#[test]
fn s29c_save_faults_roll_back_envelope_runtime_ledger_and_journal() {
    // Runtime-plan write faults after the envelope write inside the
    // same transaction: neither may survive.
    let conn = topo15_conn();
    s29c_block_settings_write(&conn, "s29c_runtime", TOPOLOGY_RUNTIME_SETTING_KEY);
    let err = save_topology_json_at_key_with_registries(
        &conn,
        vec![topo15_store_node("n1")],
        vec![],
        TOPOLOGY_SETTING_KEY,
        &[],
        None,
        None,
        &[&conn],
        None,
    )
    .unwrap_err();
    assert!(format!("{err}").contains("s29c_runtime"), "got {err:?}");
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        None,
        "the envelope rolls back with the faulted runtime plan"
    );

    // Ledger write faults: envelope, runtime plan and ledger all roll
    // back, and the recovery journal the save would have cleared is
    // retained — the Apply is still owed compensation.
    let conn = topo15_conn();
    kasirmu_core::Settings::set(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, "journal").unwrap();
    s29c_block_settings_write(
        &conn,
        "s29c_ledger",
        "oz-pos/topology/apply-request/req-s29c",
    );
    assert!(
        save_topology_json_at_key_with_registries(
            &conn,
            vec![topo15_store_node("n1")],
            vec![],
            TOPOLOGY_SETTING_KEY,
            &[],
            None,
            Some(("oz-pos/topology/apply-request/req-s29c", "fp")),
            &[&conn],
            None,
        )
        .is_err()
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        None
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_RUNTIME_SETTING_KEY).unwrap(),
        None
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
            .unwrap()
            .as_deref(),
        Some("journal"),
        "a faulted save must not clear the recovery journal"
    );

    // Revision-row insert faults: the envelope it would have recorded
    // must not commit without its history row (ADR #46 §3).
    let conn = topo15_conn();
    conn.execute_batch(
        "CREATE TRIGGER s29c_revision BEFORE INSERT ON topology_revisions \
         BEGIN SELECT RAISE(ABORT, 's29c revision blocked'); END;",
    )
    .unwrap();
    let ctx = TopologyRevisionContext::new("note", "user-1", 0, 0, 0);
    assert!(
        save_topology_json_at_key_with_registries(
            &conn,
            vec![topo15_store_node("n1")],
            vec![],
            TOPOLOGY_SETTING_KEY,
            &[],
            None,
            None,
            &[&conn],
            Some(&ctx),
        )
        .is_err()
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        None,
        "no envelope without its revision row"
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_RUNTIME_SETTING_KEY).unwrap(),
        None
    );
}

#[tokio::test]
async fn s29c_snapshot_and_compensate_poisoned_lock_refuse_internal() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-s29c", "Seeded");
    // Control: both helpers answer before the poison.
    assert!(
        snapshot_workspace_rows(ctx.db_manager, "default", &[], &["ws-s29c".to_string()])
            .await
            .is_ok()
    );

    let conn = tb.db_manager().open_store("default").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("s29c deliberate poison");
    });
    assert!(poisoner.join().is_err());

    let err = snapshot_workspace_rows(ctx.db_manager, "default", &[], &["ws-s29c".to_string()])
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(message) if message.contains("store db lock for compensation")),
        "snapshot on a poisoned lock must refuse Internal, got {err:?}"
    );
    let err = compensate_workspace_diff(
        ctx.db_manager,
        "default",
        &[topo15_creation("ws-s29c")],
        &[],
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(message) if message.contains("store db lock for rollback")),
        "compensate on a poisoned lock must refuse Internal, got {err:?}"
    );
}

#[tokio::test]
async fn s29c_recover_clear_fault_after_commit_retains_journal_and_creations() {
    // Crash after the global commit, and the journal clear itself
    // faults: recovery must report the fault and retain the journal —
    // never compensate the committed Apply on the retry either.
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-created", "Created ws-created");
    {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::set(&db, TOPOLOGY_SETTING_KEY, "desired-json").unwrap();
        persist_topology_recovery(
            &db,
            &topo15_recovery(
                "default",
                vec![topo15_creation("ws-created")],
                vec![],
                Some("previous-json".into()),
                Some("desired-json".into()),
            ),
        )
        .unwrap();
        s29c_block_settings_delete(&db, "s29c_recover_clear", TOPOLOGY_APPLY_RECOVERY_KEY);
    }
    assert!(
        recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
            .await
            .is_err(),
        "a faulted journal clear is a reported fault, not a silent success"
    );
    {
        let db = ctx.db.lock().await;
        assert!(
            kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY)
                .unwrap()
                .is_some(),
            "the journal survives for the retry"
        );
        assert_eq!(
            kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY)
                .unwrap()
                .as_deref(),
            Some("desired-json")
        );
        db.execute_batch("DROP TRIGGER s29c_recover_clear").unwrap();
    }
    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name").as_deref(),
        Some("Created ws-created"),
        "the committed Apply's creations are never compensated"
    );
    // Retry once the fault clears: only the journal is finalised.
    recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap();
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
}

#[tokio::test]
async fn s29c_recover_compensation_fault_retains_journal_and_diagram() {
    // The workspace compensation delete faults: recovery must stop
    // before restoring the previous diagram or clearing the journal,
    // so the whole compensation can be retried as one unit.
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_store_workspace(&tb, "ws-created", "Created ws-created");
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s29c_compensate BEFORE DELETE ON workspace_instances \
             BEGIN SELECT RAISE(ABORT, 's29c compensate blocked'); END;",
        )
        .unwrap();
    }
    {
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::set(&db, TOPOLOGY_SETTING_KEY, "half-written").unwrap();
        persist_topology_recovery(
            &db,
            &topo15_recovery(
                "default",
                vec![topo15_creation("ws-created")],
                vec![],
                Some("previous-json".into()),
                Some("desired-json".into()),
            ),
        )
        .unwrap();
    }
    assert!(
        recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
            .await
            .is_err()
    );
    {
        let db = ctx.db.lock().await;
        assert!(
            kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY)
                .unwrap()
                .is_some(),
            "journal retained while compensation is still owed"
        );
        assert_eq!(
            kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY)
                .unwrap()
                .as_deref(),
            Some("half-written"),
            "the previous diagram is not restored ahead of compensation"
        );
    }
    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name").as_deref(),
        Some("Created ws-created")
    );

    // Fault cleared: the retry compensates and restores as one unit.
    {
        let conn = tb.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TRIGGER s29c_compensate").unwrap();
    }
    recover_pending_topology_apply(ctx.db, ctx.db_manager, "default")
        .await
        .unwrap();
    assert_eq!(
        topo15_store_workspace_field(&tb, "ws-created", "name"),
        None
    );
    let db = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_SETTING_KEY)
            .unwrap()
            .as_deref(),
        Some("previous-json")
    );
    assert_eq!(
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY).unwrap(),
        None
    );
}

#[test]
fn s29c_semantic_ownership_empty_and_broken_registries_refuse() {
    let nodes = vec![
        serde_json::json!({
            "id": "branch", "type": "branch-location",
            "name": "branch", "x": 0.0, "y": 0.0,
            "store_profile_id": "default"
        }),
        serde_json::json!({
            "id": "ws-1", "type": "workspace", "name": "ws-1", "x": 0.0, "y": 0.0
        }),
    ];
    let wires = vec![serde_json::json!({
        "id": "wire-1", "from_node_id": "branch", "to_node_id": "ws-1",
        "direction": "one-way", "from_port_id": "location-out",
        "to_port_id": "location-in", "relationship_type": "location"
    })];

    // Control: the seeded registry vouches for "default".
    let conn = topo15_conn();
    validate_semantic_ownership_in(&[&conn], &nodes, &wires).unwrap();

    // No registry at all can vouch for nothing: unknown branch, never
    // a vacuous pass.
    let err = validate_semantic_ownership_in(&[], &nodes, &wires).unwrap_err();
    assert!(
        matches!(&err, BridgeError::TopologyValidation { code, .. } if code == "unknown-branch-location"),
        "an empty registry set must refuse, got {err:?}"
    );

    // A registry whose locations table is gone faults as a DB error,
    // not as "unknown branch" — the two send the operator to very
    // different repairs.
    let broken = topo15_conn();
    broken
        .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE locations")
        .unwrap();
    let err = validate_semantic_ownership_in(&[&broken], &nodes, &wires).unwrap_err();
    assert!(
        !matches!(&err, BridgeError::TopologyValidation { .. }),
        "a broken registry is a fault, not an unknown branch: {err:?}"
    );
}

// ── Slice 31e: persistence fault doors ───────────────────────────────
//
// The slice-30 measurement left nine uncovered lines in
// topology/persistence.rs: three serialize-fault closures (a Value or
// a plain struct cannot fail to serialize, so the arms were
// unreachable at their call sites), the snapshot helper's store-open
// fault, a dead fail-open arm in the ownership gate, and the
// unknown-from_node_id refusal. The serialize arms are one helper now
// and are pinned with a serializer that actually fails.

#[test]
fn s31e_serialize_json_fault_is_internal_naming_the_payload() {
    struct Boom;
    impl serde::Serialize for Boom {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("boom-serialize"))
        }
    }
    for label in [
        "topology template",
        "topology runtime plan",
        "topology recovery",
    ] {
        let err = serialize_json(&Boom, label).expect_err("a failing serializer must refuse");
        assert!(
            matches!(&err, BridgeError::Internal(m)
                if m.contains(&format!("serialize {label}:")) && m.contains("boom-serialize")),
            "{label}: got {err:?}"
        );
    }
    // Control: a serializable payload round-trips byte-identically.
    assert_eq!(
        serialize_json(&serde_json::json!({"a": 1}), "topology template").unwrap(),
        "{\"a\":1}"
    );
}

#[tokio::test]
async fn s31e_snapshot_unsafe_store_id_is_internal() {
    // A store id that would escape the data directory refuses at the
    // snapshot helper's open — Internal naming the compensation open,
    // never an empty snapshot list that compensation would read as
    // "nothing to restore".
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    assert!(
        snapshot_workspace_rows(ctx.db_manager, "default", &[], &[])
            .await
            .unwrap()
            .is_empty(),
        "control: the default store snapshots empty"
    );
    let err = snapshot_workspace_rows(ctx.db_manager, "../s31e-escape", &[], &[])
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("opening store db for compensation")),
        "got {err:?}"
    );
}

#[test]
fn s31e_validate_topology_wire_unknown_from_node_rejected() {
    // The mirror of the unknown-to_node_id arm: a wire whose SOURCE
    // is not a node refuses naming the source, never a diagram that
    // silently drops the wire at save.
    let nodes = vec![make_node("n1", "store"), make_node("n2", "workspace")];
    assert!(
        validate_topology_structure(&nodes, &[make_wire("w1", "n1", "n2")]).is_ok(),
        "control: the same wire between real nodes passes"
    );
    let err = validate_topology_structure(&nodes, &[make_wire("w1", "ghost", "n2")]).unwrap_err();
    assert!(
        format!("{err}").contains("unknown from_node_id: ghost"),
        "got {err}"
    );
}

#[test]
fn s31e_semantic_ownership_branch_without_identity_refuses() {
    // A semantic graph whose Branch Location carries no
    // store_profile_id must refuse — ownership has no profile to
    // vouch for, and answering Ok would let an unidentified branch
    // publish. The semantic validator names the missing identity.
    let wires = vec![serde_json::json!({
        "id": "wire-1", "from_node_id": "branch", "to_node_id": "ws-1",
        "direction": "one-way", "from_port_id": "location-out",
        "to_port_id": "location-in", "relationship_type": "location"
    })];
    let identified = vec![
        serde_json::json!({
            "id": "branch", "type": "branch-location",
            "name": "branch", "x": 0.0, "y": 0.0,
            "store_profile_id": "default"
        }),
        serde_json::json!({
            "id": "ws-1", "type": "workspace", "name": "ws-1", "x": 0.0, "y": 0.0
        }),
    ];
    let conn = topo15_conn();
    validate_semantic_ownership_in(&[&conn], &identified, &wires)
        .expect("control: the identified branch vouches against the seeded registry");

    let mut anonymous = identified.clone();
    anonymous[0]
        .as_object_mut()
        .unwrap()
        .remove("store_profile_id");
    let err = validate_semantic_ownership_in(&[&conn], &anonymous, &wires).unwrap_err();
    assert!(
        matches!(&err, BridgeError::TopologyValidation { code, .. }
            if code == "branch-location-missing-identity"),
        "an unidentified branch must refuse, got {err:?}"
    );
}
