//! Tests for the desktop topology-revision adapters.
//!
//! The bodies live in kasirmu_bridge::topology::revisions; these four adapters
//! are the AppError-typed copies the shell keeps because three command bodies
//! and one mounted test consume their results in positions the From seam
//! cannot reach. Nothing on the desktop had ever called them clause by clause.

use super::test_adapters::{
    audit_topology_apply, list_topology_revision_summaries, normalize_topology_change_note,
    set_topology_revision_pinned,
};
use super::*;

use kasirmu_core::migrations;

const BRANCH: &str = "branch-1";

fn fresh() -> rusqlite::Connection {
    migrations::fresh_db()
}

#[test]
fn a_change_note_is_trimmed_and_absent_notes_are_empty() {
    assert_eq!(normalize_topology_change_note(None).unwrap(), "");
    assert_eq!(normalize_topology_change_note(Some("   ")).unwrap(), "");
    assert_eq!(
        normalize_topology_change_note(Some("  moved the grill station  ")).unwrap(),
        "moved the grill station"
    );

    // One character over the documented limit is REJECTED, not truncated, so
    // the history never carries a silently shortened explanation.
    let over = "a".repeat(501);
    let err = normalize_topology_change_note(Some(&over)).expect_err("over the limit");
    let text = format!("{err:?}");
    assert!(text.contains("500 characters or fewer"), "{text}");
}

#[test]
fn listing_an_empty_branch_answers_no_rows() {
    let conn = fresh();
    let rows = list_topology_revision_summaries(&conn, BRANCH, 10).expect("the listing answers");
    assert!(rows.is_empty(), "no deploy history on a fresh database");
}

#[test]
fn pinning_a_revision_that_does_not_exist_reports_not_found() {
    let conn = fresh();
    let result = set_topology_revision_pinned(&conn, BRANCH, 1, true)
        .expect("an absent revision is a STATUS, not an error");
    assert_eq!(result.status, "not-found");
    assert_eq!(result.revision, 1);
    assert!(result.pinned, "the requested state is echoed for the UI");
}

#[test]
fn auditing_an_apply_writes_one_row_under_the_branch() {
    let conn = fresh();
    let ctx = TopologyRevisionContext {
        published_by: "user-owner",
        org_id: Some("org-1"),
        change_note: "first deploy",
        actor: Some("user-owner"),
        key_id: None,
        signature: None,
        base_revision: None,
        workspace_creations: 2,
        workspace_updates: 1,
        workspace_archives: 0,
    };
    audit_topology_apply(&conn, BRANCH, 7, 12, 13, &ctx).expect("the audit row is written");

    let (action, entity, target): (String, String, String) = conn
        .query_row(
            "SELECT action, target_type, target_id FROM audit_log
             WHERE action = 'topology.apply' ORDER BY rowid DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("the row is queryable");
    assert_eq!(action, "topology.apply");
    assert_eq!(entity, "topology"); // target_type carries the entity family
    assert_eq!(target, BRANCH, "the branch is the audit target");

    let details: String = conn
        .query_row(
            "SELECT details FROM audit_log WHERE action = 'topology.apply' ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(details.contains("\"revision\":7"), "{details}");
    assert!(details.contains("\"nodes\":12"), "{details}");
}
