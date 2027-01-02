//! Equivalent tests for the pure topology revision shapes and rules
//! moved from kasirmu-bridge, for foundation coverage attribution; the
//! bridge revision tests stay as the database/wire-shape pins.

use super::*;
use crate::topology_envelope::TopologyEnvelopeError;

#[test]
fn context_new_defaults_authority_and_signed_metadata_attaches() {
    let ctx = TopologyRevisionContext::new("note", "user-1", 1, 2, 3);
    assert_eq!(ctx.change_note, "note");
    assert_eq!(ctx.published_by, "user-1");
    assert_eq!(ctx.workspace_creations, 1);
    assert_eq!(ctx.workspace_updates, 2);
    assert_eq!(ctx.workspace_archives, 3);
    assert!(ctx.org_id.is_none() && ctx.actor.is_none());
    assert!(ctx.key_id.is_none() && ctx.signature.is_none() && ctx.base_revision.is_none());

    let signed = ctx.with_signed_metadata(
        Some("org-1"),
        Some("actor-1"),
        Some("key-1"),
        Some("sig-1"),
        Some(4),
    );
    assert_eq!(signed.org_id, Some("org-1"));
    assert_eq!(signed.actor, Some("actor-1"));
    assert_eq!(signed.key_id, Some("key-1"));
    assert_eq!(signed.signature, Some("sig-1"));
    assert_eq!(signed.base_revision, Some(4));
    assert_eq!(signed.change_note, "note", "signing keeps the base fields");
}

#[test]
fn change_note_trims_defaults_and_bounds_in_characters() {
    assert_eq!(normalize_topology_change_note(None).unwrap(), "");
    assert_eq!(normalize_topology_change_note(Some("")).unwrap(), "");
    assert_eq!(
        normalize_topology_change_note(Some("   \n\t ")).unwrap(),
        ""
    );
    assert_eq!(
        normalize_topology_change_note(Some("  moved the grill station  ")).unwrap(),
        "moved the grill station"
    );
    let at_limit = "ก".repeat(TOPOLOGY_CHANGE_NOTE_MAX_CHARS);
    assert_eq!(
        normalize_topology_change_note(Some(&at_limit)).unwrap(),
        at_limit
    );
    let over = "a".repeat(TOPOLOGY_CHANGE_NOTE_MAX_CHARS + 1);
    match normalize_topology_change_note(Some(&over)) {
        Err(TopologyEnvelopeError::Validation(v)) => {
            assert_eq!(v.code, "topology-change-note-too-long");
            assert!(v.node_id.is_none() && v.wire_id.is_none() && v.port_id.is_none());
            assert!(v.message.contains("500 characters or fewer"));
            assert!(v.message.contains("501"));
        }
        other => panic!("expected validation refusal, got {other:?}"),
    }
}

#[test]
fn revision_limit_defaults_and_clamps() {
    assert_eq!(TOPOLOGY_REVISION_LIST_DEFAULT_LIMIT, 50);
    assert_eq!(TOPOLOGY_REVISION_LIST_MAX_LIMIT, 200);
    assert_eq!(normalize_topology_revision_limit(None), 50);
    assert_eq!(normalize_topology_revision_limit(Some(5)), 5);
    assert_eq!(normalize_topology_revision_limit(Some(0)), 1);
    assert_eq!(normalize_topology_revision_limit(Some(200)), 200);
    assert_eq!(normalize_topology_revision_limit(Some(u32::MAX)), 200);
}

fn summary() -> TopologyRevisionSummary {
    TopologyRevisionSummary {
        revision: 7,
        change_note: "moved the grill".into(),
        published_at: "2026-12-28T00:00:00.000Z".into(),
        published_by: "user-1".into(),
        pinned: true,
        node_count: 3,
        wire_count: 2,
        workspace_creations: 1,
        workspace_updates: 0,
        workspace_archives: 0,
        contract_schema_version: 2,
        restorable: true,
        org_id: "org-1".into(),
        actor: "actor-1".into(),
        key_id: None,
        signature: Some("secret-signature".into()),
        base_revision: Some(6),
    }
}

#[test]
fn summary_serialises_camel_case_and_skips_absent_authority() {
    let value = serde_json::to_value(summary()).unwrap();
    assert_eq!(value["revision"], 7);
    assert_eq!(value["changeNote"], "moved the grill");
    assert_eq!(value["publishedAt"], "2026-12-28T00:00:00.000Z");
    assert_eq!(value["publishedBy"], "user-1");
    assert_eq!(value["pinned"], true);
    assert_eq!(value["nodeCount"], 3);
    assert_eq!(value["wireCount"], 2);
    assert_eq!(value["workspaceCreations"], 1);
    assert_eq!(value["contractSchemaVersion"], 2);
    assert_eq!(value["restorable"], true);
    assert_eq!(value["orgId"], "org-1");
    assert_eq!(value["actor"], "actor-1");
    assert!(value.get("keyId").is_none(), "absent key id is omitted");
    assert_eq!(value["signature"], "secret-signature");
    assert_eq!(value["baseRevision"], 6);

    let mut bare = summary();
    bare.signature = None;
    bare.base_revision = None;
    bare.key_id = Some("key-1".into());
    let value = serde_json::to_value(bare).unwrap();
    assert_eq!(value["keyId"], "key-1");
    assert!(value.get("signature").is_none());
    assert!(value.get("baseRevision").is_none());
}

#[test]
fn summary_debug_redacts_the_signature() {
    let debug = format!("{:?}", summary());
    assert!(debug.contains("TopologyRevisionSummary"));
    assert!(debug.contains("moved the grill"));
    assert!(debug.contains("<redacted>"));
    assert!(
        !debug.contains("secret-signature"),
        "signature must never print: {debug}"
    );
}

#[test]
fn lookup_variants_stay_distinct() {
    assert!(matches!(
        TopologyRevisionLookup::NotFound,
        TopologyRevisionLookup::NotFound
    ));
    let deflated = TopologyRevisionLookup::Deflated {
        change_note: "old".into(),
        published_at: "2026-01-01T00:00:00.000Z".into(),
        published_by: "user-1".into(),
        org_id: "org-1".into(),
        actor: "actor-1".into(),
        key_id: None,
        signature: None,
        base_revision: None,
    };
    match deflated {
        TopologyRevisionLookup::Deflated { change_note, .. } => assert_eq!(change_note, "old"),
        other => panic!("expected Deflated, got {other:?}"),
    }
    let restorable = TopologyRevisionLookup::Restorable {
        change_note: "new".into(),
        published_at: "2026-12-28T00:00:00.000Z".into(),
        published_by: "user-1".into(),
        contract_schema_version: 2,
        envelope: "{\"nodes\":[]}".into(),
        org_id: "org-1".into(),
        actor: "actor-1".into(),
        key_id: Some("key-1".into()),
        signature: Some("sig".into()),
        base_revision: Some(6),
    };
    match restorable {
        TopologyRevisionLookup::Restorable {
            envelope,
            contract_schema_version,
            ..
        } => {
            assert_eq!(envelope, "{\"nodes\":[]}");
            assert_eq!(contract_schema_version, 2);
        }
        other => panic!("expected Restorable, got {other:?}"),
    }
}

#[test]
fn pin_result_graph_and_retention_constant() {
    assert_eq!(TOPOLOGY_REVISION_RESTORABLE_KEEP, 20);
    let pin = TopologyRevisionPinResult {
        status: "updated",
        revision: 7,
        pinned: true,
        restorable: false,
        pruned_by_next_sweep: true,
    };
    let value = serde_json::to_value(&pin).unwrap();
    assert_eq!(value["status"], "updated");
    assert_eq!(value["revision"], 7);
    assert_eq!(value["pinned"], true);
    assert_eq!(value["restorable"], false);
    assert_eq!(value["prunedByNextSweep"], true);
    assert!(format!("{pin:?}").contains("TopologyRevisionPinResult"));

    let graph = TopologyRevisionGraph {
        envelope: "{}",
        node_count: 2,
        wire_count: 1,
    };
    assert_eq!(graph.envelope, "{}");
    assert_eq!(graph.node_count, 2);
    assert_eq!(graph.wire_count, 1);

    let row: TopologyRevisionRowTuple = (
        None,
        "note".into(),
        "2026-12-28T00:00:00.000Z".into(),
        "user-1".into(),
        2,
        "org-1".into(),
        "actor-1".into(),
        String::default(),
        String::default(),
        None,
    );
    assert!(row.0.is_none());
    assert_eq!(row.1, "note");
    assert_eq!(row.4, 2);
}
