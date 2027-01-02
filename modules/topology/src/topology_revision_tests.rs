//! ADR #46 Phase 1: topology revision history write path.
//!
//! Mounted as `topology_revision_tests` beside `revisions.rs` in
//! `kasirmu_bridge::topology` via `#[path]`; the flat namespace resolves through
//! `use super::*`. `fresh_conn` delegates to the shared headless harness
//! (`crate::testing::temp_conn`). The load-bearing test here is
//! [`a_rejected_save_writes_no_revision_row`]: a save that aborts must
//! leave no revision row behind (ADR #46 §3).
use super::*;
use crate::persistence::save_topology_json_at_key_with_revision;
use crate::semantics::current_topology_revision;
use foundation::topology_model::TOPOLOGY_SETTING_KEY;

fn fresh_conn() -> rusqlite::Connection {
    crate::testing::temp_conn()
}

/// An empty graph envelope, shared by the tenant-isolation fixtures.
const EMPTY_GRAPH: TopologyRevisionGraph<'_> = TopologyRevisionGraph {
    envelope: "{}",
    node_count: 0,
    wire_count: 0,
};

use crate::error::TopologyError;
use rusqlite::OptionalExtension;
use serde_json::Value;

fn ctx<'a>(note: &'a str, who: &'a str) -> TopologyRevisionContext<'a> {
    TopologyRevisionContext {
        change_note: note,
        published_by: who,
        workspace_creations: 1,
        workspace_updates: 2,
        workspace_archives: 3,
        org_id: None,
        actor: None,
        key_id: None,
        signature: None,
        base_revision: None,
    }
}

fn store_node(id: &str) -> Value {
    serde_json::json!({ "id": id, "type": "store", "name": "Store", "x": 0.0, "y": 0.0 })
}

fn revision_count(conn: &rusqlite::Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM topology_revisions WHERE branch_id = ''",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn save(
    conn: &rusqlite::Connection,
    nodes: Vec<Value>,
    expected: Option<u64>,
    context: Option<&TopologyRevisionContext<'_>>,
) -> Result<u64, TopologyError> {
    save_topology_json_at_key_with_revision(
        conn,
        nodes,
        vec![],
        TOPOLOGY_SETTING_KEY,
        &[],
        expected,
        None,
        None,
        context,
    )
}

#[test]
fn an_apply_records_exactly_one_immutable_revision_row() {
    let conn = fresh_conn();
    let context = ctx("opened the warehouse feed", "user-rina");

    save(&conn, vec![store_node("store-1")], Some(0), Some(&context)).unwrap();

    assert_eq!(revision_count(&conn), 1);
    let (revision, note, who, creations, updates, archives, pinned): (
        i64,
        String,
        String,
        i64,
        i64,
        i64,
        i64,
    ) = conn
        .query_row(
            "SELECT revision, change_note, published_by,
                    workspace_creations, workspace_updates, workspace_archives, pinned
             FROM topology_revisions WHERE branch_id = ''",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .unwrap();

    assert_eq!(revision, 1);
    assert_eq!(note, "opened the warehouse feed");
    assert_eq!(who, "user-rina");
    // ADR #46 §2: the workspace diff is recorded as COUNTS, so a history row
    // can say "this Apply archived 3 workspaces" without copying their rows.
    assert_eq!((creations, updates, archives), (1, 2, 3));
    // Pinning is a Phase 2 UI action; every row enters unpinned.
    assert_eq!(pinned, 0);
}

#[test]
fn revision_rows_track_the_envelope_counter_with_no_gaps() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");

    for expected in 0..3u64 {
        let got = save(
            &conn,
            vec![store_node("store-1")],
            Some(expected),
            Some(&context),
        )
        .unwrap();
        assert_eq!(got, expected + 1);
    }

    let revisions: Vec<i64> = conn
        .prepare("SELECT revision FROM topology_revisions WHERE branch_id = '' ORDER BY revision")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // Apply is the ONLY production write path that bumps `revision` — the plain
    // `save_topology` command is cfg(test) — so the row numbers must be exactly
    // the envelope numbers. A gap here means a second write path appeared.
    assert_eq!(revisions, vec![1, 2, 3]);
}

#[test]
fn the_stored_diagram_is_byte_identical_to_the_envelope() {
    let conn = fresh_conn();
    let context = ctx("self-contained", "user-a");

    let revision = save(&conn, vec![store_node("store-1")], Some(0), Some(&context)).unwrap();

    // ADR #46 §2: a revision must be restorable without reconstruction, so the
    // row holds the same bytes `settings` holds — not a projection of them.
    let envelope = kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
        .unwrap()
        .expect("envelope written");
    let stored: String = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE branch_id = '' AND revision = ?1",
            rusqlite::params![revision as i64],
            |r| r.get(0),
        )
        .unwrap();

    assert_eq!(stored, envelope);
    assert!(stored.contains("\"revision\":1"));
}

#[test]
fn a_rejected_save_writes_no_revision_row() {
    let conn = fresh_conn();
    let context = ctx("never published", "user-a");

    // Stale writer: the envelope is at revision 0, this claims 999.
    let err = save(
        &conn,
        vec![store_node("store-1")],
        Some(999),
        Some(&context),
    );
    assert!(err.is_err(), "a stale writer must be rejected");

    // THE §3 CLAIM. If the INSERT sat at the Apply call site instead of inside
    // this transaction, a row would exist for a deploy that never happened —
    // and it would squat the revision number the next real Apply needs.
    assert_eq!(revision_count(&conn), 0);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0,
        "no branch may hold a row for a rejected Apply"
    );
}

#[test]
fn the_unscoped_graph_is_recorded_under_empty_string_not_null() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");

    save(&conn, vec![store_node("store-1")], Some(0), Some(&context)).unwrap();

    // `branch_id` is NOT NULL DEFAULT '' and the unscoped legacy path must land
    // there. UNIQUE ignores NULLs in both SQLite and Postgres, so a NULL here
    // would let the unscoped graph store one revision number twice.
    let stored_branch: Option<String> = conn
        .query_row(
            "SELECT branch_id FROM topology_revisions WHERE revision = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(stored_branch.as_deref(), Some(""));
}

#[test]
fn branch_scoped_applies_do_not_share_a_revision_sequence() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");
    let key_a = format!("{TOPOLOGY_SETTING_KEY}/branch-a");
    let key_b = format!("{TOPOLOGY_SETTING_KEY}/branch-b");

    for key in [&key_a, &key_b, &key_a] {
        save_topology_json_at_key_with_revision(
            &conn,
            vec![store_node("store-1")],
            vec![],
            key,
            &[],
            None,
            None,
            None,
            Some(&context),
        )
        .unwrap();
    }

    let rows_for_branch = |branch_id: &str| {
        conn.query_row(
            "SELECT COUNT(*) FROM topology_revisions WHERE branch_id = ?1",
            rusqlite::params![branch_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    // Per-location ownership (.agents/archived/done-todo-global-saas-1.md): each branch has its
    // own sequence, and branch-a reaching revision 2 must not collide with
    // branch-b's revision 1 under UNIQUE (branch_id, revision).
    assert_eq!(
        (rows_for_branch("branch-a"), rows_for_branch("branch-b")),
        (2, 1)
    );
}

#[test]
fn contract_schema_version_is_stamped_from_the_shared_constant() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");

    save(&conn, vec![store_node("store-1")], Some(0), Some(&context)).unwrap();

    // Read against ONE declaration rather than a copy that can drift: the
    // constant is owned by kasirmu_core, where the evaluator that understands it
    // lives. This is the axis ADR #46 §7 asks about — NOT the envelope's own
    // `schema_version`, which foundation/src/topology_model.rs:273-285 warns
    // must never be conflated with it.
    let stamped: i64 = conn
        .query_row(
            "SELECT contract_schema_version FROM topology_revisions WHERE branch_id = ''",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stamped as u64,
        kasirmu_core::topology::TOPOLOGY_CONTRACT_SCHEMA_VERSION
    );
}

#[test]
fn a_save_without_a_context_records_no_row() {
    let conn = fresh_conn();

    // The cfg(test) save helper is not a publish, so it must not pollute the
    // deploy history while still bumping the envelope counter.
    save(&conn, vec![store_node("store-1")], Some(0), None).unwrap();

    assert_eq!(revision_count(&conn), 0);
    assert_eq!(
        current_topology_revision(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
        1
    );
}

// ── ADR #46 §4: the retention sweep ────────────────────────────

/// Apply `n` times through the real write path, returning the revision numbers.
fn apply_n_times(conn: &rusqlite::Connection, n: u64) {
    let context = ctx("note", "user-sweep");
    for expected in 0..n {
        save(
            conn,
            vec![store_node("store-1")],
            Some(expected),
            Some(&context),
        )
        .unwrap();
    }
}

fn restorable_count(conn: &rusqlite::Connection, branch_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM topology_revisions
         WHERE branch_id = ?1 AND diagram IS NOT NULL",
        rusqlite::params![branch_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn sweep(conn: &rusqlite::Connection, keep: usize) -> usize {
    cleanup_old_topology_revisions(conn, keep).unwrap()
}

#[test]
fn the_sweep_deflates_beyond_the_budget_but_keeps_the_record() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);

    assert_eq!(sweep(&conn, 20), 5, "the 5 oldest snapshots go");
    assert_eq!(restorable_count(&conn, ""), 20);

    // THE POINT OF DEFLATION. The row survives with who/when/why intact, so
    // "what happened here?" stays answerable forever while "can I restore
    // this?" is bounded. If this query returns no row, the sweep deleted
    // history instead of pruning it, and §4's read-vs-restore split is gone.
    let (note, who, archives): (String, String, i64) = conn
        .query_row(
            "SELECT change_note, published_by, workspace_archives
             FROM topology_revisions WHERE branch_id = '' AND revision = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (note.as_str(), who.as_str(), archives),
        ("note", "user-sweep", 3)
    );

    // ...and that row is explicitly NOT restorable.
    let diagram: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE branch_id = '' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(diagram.is_none(), "revision 1 must be record-only");
}

#[test]
fn a_branch_inside_its_budget_is_untouched() {
    let conn = fresh_conn();
    apply_n_times(&conn, 20);

    assert_eq!(sweep(&conn, 20), 0);
    assert_eq!(restorable_count(&conn, ""), 20);
}

#[test]
fn a_keep_budget_beyond_i64_keeps_everything_instead_of_deflating_all() {
    // `keep_restorable` is a `usize` bound into SQLite as an `i64` OFFSET.
    // A budget above `i64::MAX` must mean "keep everything", never wrap
    // negative: SQLite treats a negative OFFSET as 0, which would make the
    // newest revision the cutoff and deflate EVERY unpinned snapshot —
    // the exact inverse of the budget the caller asked for.
    for keep in [usize::MAX, (i64::MAX as usize).saturating_add(1)] {
        let conn = fresh_conn();
        apply_n_times(&conn, 25);

        assert_eq!(
            sweep(&conn, keep),
            0,
            "keep={keep} is an unbounded budget; nothing may be deflated"
        );
        assert_eq!(restorable_count(&conn, ""), 25);
    }
}

#[test]
fn a_revision_counter_at_the_i64_ceiling_refuses_instead_of_wrapping_negative() {
    // The envelope counter is a `u64`, but every durable consumer of a
    // revision number is `i64`: the `topology_revisions` row, the
    // replication watermark, `base_revision`, and the restore lookup.
    // Minting past `i64::MAX` cast `as i64` wraps the row negative --
    // the newest revision then sorts oldest, the watermark never sees
    // it, and the retention sweep can deflate it first. The counter
    // must refuse at the ceiling, whole, leaving the live envelope
    // and history untouched (a restored/corrupt envelope can carry a
    // far-future counter even though honest Applies cannot reach it).
    let seed = |conn: &rusqlite::Connection, revision: u64| {
        kasirmu_core::Settings::set(
            conn,
            TOPOLOGY_SETTING_KEY,
            &serde_json::json!({ "revision": revision, "nodes": [], "wires": [] }).to_string(),
        )
        .unwrap();
    };
    let context = ctx("ceiling", "user-a");

    // Positive control: the last representable revision still mints
    // and lands as exactly `i64::MAX`.
    let conn = fresh_conn();
    seed(&conn, (i64::MAX - 1) as u64);
    assert_eq!(
        save(
            &conn,
            vec![store_node("store-1")],
            Some((i64::MAX - 1) as u64),
            Some(&context),
        )
        .unwrap(),
        i64::MAX as u64
    );
    let stored: i64 = conn
        .query_row(
            "SELECT revision FROM topology_revisions WHERE branch_id = ''",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, i64::MAX);

    // At and past the ceiling, with or without a revision context,
    // the save refuses and nothing moves.
    for ceiling in [i64::MAX as u64, u64::MAX] {
        for with_ctx in [true, false] {
            let conn = fresh_conn();
            seed(&conn, ceiling);
            let result = save(
                &conn,
                vec![store_node("store-1")],
                Some(ceiling),
                with_ctx.then_some(&context),
            );
            assert!(
                matches!(result, Err(TopologyError::Invalid(_))),
                "ceiling={ceiling} with_ctx={with_ctx} must refuse, got {result:?}"
            );
            assert_eq!(
                current_topology_revision(&conn, TOPOLOGY_SETTING_KEY).unwrap(),
                ceiling,
                "the live envelope must not advance past the ceiling"
            );
            assert_eq!(revision_count(&conn), 0);
        }
    }

    // The insert door itself refuses past the ceiling, so a direct
    // caller cannot land the wrapped negative row either.
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let result = insert_topology_revision(&tx, "", (i64::MAX as u64) + 1, &EMPTY_GRAPH, &context);
    assert!(
        matches!(result, Err(TopologyError::Invalid(_))),
        "direct insert past the ceiling must refuse, got {result:?}"
    );
    drop(tx);
    assert_eq!(revision_count(&conn), 0);
}

#[test]
fn insert_door_refuses_revision_zero_and_impossible_base_revision() {
    // Revisions are minted from 1: 0 is the "nothing applied"
    // watermark sentinel, and the replication door already refuses
    // a remote revision below 1 whole. The insert door is the
    // producer twin of that gate (and of the i64-ceiling refusal
    // above): landing a revision-0 row stores history no producer
    // minted, at a number the watermark reads as absent, so the
    // next save re-mints 1 beside it and a restore lookup can
    // publish the sentinel row. The signed base is the predecessor
    // counter, so a present base must satisfy 0 <= base < revision:
    // a negative, self, or future base stored verbatim makes the
    // legitimate replay diverge from the stored row forever.
    // Absent base stays legitimate (legacy rows carry none).
    for (revision, base) in [
        (0, None),
        (0, Some(0)),
        (1, Some(1)),
        (2, Some(2)),
        (2, Some(3)),
        (2, Some(-1)),
    ] {
        let conn = fresh_conn();
        let mut context = ctx("impossible ordering", "user-a");
        context.base_revision = base;
        let tx = conn.unchecked_transaction().unwrap();
        let result = insert_topology_revision(&tx, "", revision, &EMPTY_GRAPH, &context);
        assert!(
            matches!(result, Err(TopologyError::Invalid(_))),
            "revision={revision} base={base:?} must refuse, got {result:?}"
        );
        drop(tx);
        assert_eq!(revision_count(&conn), 0, "a refused insert writes no row");
    }

    // Controls: genesis with base 0 or absent, a legacy absent base
    // past genesis, and the ordinary predecessor all still land.
    for (revision, base) in [(1, Some(0)), (1, None), (2, None), (43, Some(42))] {
        let conn = fresh_conn();
        let mut context = ctx("possible ordering", "user-a");
        context.base_revision = base;
        let tx = conn.unchecked_transaction().unwrap();
        insert_topology_revision(&tx, "", revision, &EMPTY_GRAPH, &context).unwrap();
        tx.commit().unwrap();
        assert_eq!(
            revision_count(&conn),
            1,
            "revision={revision} base={base:?}"
        );
    }
}

#[test]
fn pinned_revisions_survive_and_do_not_consume_the_budget() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);

    // Pin the three OLDEST. They are excluded from the unpinned ranking, so the
    // 20-slot budget still holds 20 and the pins are additive: 23 restorable.
    conn.execute(
        "UPDATE topology_revisions SET pinned = 1
         WHERE branch_id = '' AND revision <= 3",
        [],
    )
    .unwrap();

    assert_eq!(
        sweep(&conn, 20),
        2,
        "only revs 4 and 5 fall out of the window"
    );
    assert_eq!(restorable_count(&conn, ""), 23);
    let pinned_still_there: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM topology_revisions
             WHERE branch_id = '' AND pinned = 1 AND diagram IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned_still_there, 3, "a pin is never deflated");
}

#[test]
fn the_sweep_is_idempotent() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);

    assert_eq!(sweep(&conn, 20), 5);
    // The `diagram IS NOT NULL` guard makes a re-run a no-op, which is what
    // lets the sweep skip a transaction: a partway failure finishes next tick.
    assert_eq!(sweep(&conn, 20), 0);
    assert_eq!(restorable_count(&conn, ""), 20);
}

#[test]
fn the_sweep_prunes_each_branch_against_its_own_budget() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");
    for branch in ["branch-a", "branch-b"] {
        let key = format!("{TOPOLOGY_SETTING_KEY}/{branch}");
        for expected in 0..25u64 {
            save_topology_json_at_key_with_revision(
                &conn,
                vec![store_node("store-1")],
                vec![],
                &key,
                &[],
                Some(expected),
                None,
                None,
                Some(&context),
            )
            .unwrap();
        }
    }

    // Both branches are over budget, so one pass must handle both — the sweep
    // enumerates branches rather than assuming a single graph.
    assert_eq!(sweep(&conn, 20), 10);
    assert_eq!(restorable_count(&conn, "branch-a"), 20);
    assert_eq!(restorable_count(&conn, "branch-b"), 20);
}

// ── ADR #46 §6: the audit record ───────────────────────────────

fn audit_rows(conn: &rusqlite::Connection) -> Vec<(String, String, Option<String>, String)> {
    kasirmu_core::Store::new(conn)
        .list_audit_entries(50, 0)
        .unwrap()
        .into_iter()
        .map(|e| (e.action, e.user_id, e.target_id, e.details))
        .collect()
}

#[test]
fn the_audit_record_describes_the_apply() {
    let store_db = kasirmu_core::migrations::fresh_db();
    let context = ctx("wired the second kitchen screen", "user-rina");

    audit_topology_apply(&store_db, "branch-a", 7, 12, 9, &context).unwrap();

    let rows = audit_rows(&store_db);
    assert_eq!(rows.len(), 1);
    let (action, who, target, details) = &rows[0];
    // `domain.action`, matching "sale.completed" / "system.export".
    assert_eq!(action, "topology.apply");
    assert_eq!(who, "user-rina");
    // target_id is the BRANCH, so the audit screen's entity filter can find
    // every change to one branch's graph.
    assert_eq!(target.as_deref(), Some("branch-a"));

    let parsed: Value = serde_json::from_str(details).unwrap();
    assert_eq!(parsed["revision"], 7);
    assert_eq!(parsed["change_note"], "wired the second kitchen screen");
    assert_eq!(parsed["nodes"], 12);
    assert_eq!(parsed["wires"], 9);
    assert_eq!(parsed["workspace_creations"], 1);
    assert_eq!(parsed["workspace_updates"], 2);
    assert_eq!(parsed["workspace_archives"], 3);
}

#[test]
fn no_audit_detail_key_collides_with_the_redaction_list() {
    let store_db = kasirmu_core::migrations::fresh_db();
    // log_audit sanitises `details` by matching KEY NAMES against
    // SENSITIVE_DETAIL_KEYS (db/audit.rs:16-37), which contains `pin`,
    // `token`, `secret`, `password`. Topology has PIN-pad hardware nodes, so
    // a key named `pin` here would be silently blanked forever.
    //
    // This pins the whole payload: every key must come back non-null. If a
    // future field is added under a sensitive name, this fails instead of
    // quietly losing data.
    let context = ctx("note", "user-a");
    audit_topology_apply(&store_db, "", 1, 3, 2, &context).unwrap();

    let details = &audit_rows(&store_db)[0].3;
    let parsed: Value = serde_json::from_str(details).unwrap();
    for key in [
        "branch_id",
        "revision",
        "change_note",
        "nodes",
        "wires",
        "workspace_creations",
        "workspace_updates",
        "workspace_archives",
    ] {
        assert!(
            parsed.get(key).is_some_and(|v| !v.is_null()),
            "`{key}` was redacted or dropped — its name collides with \
             SENSITIVE_DETAIL_KEYS, or the payload shape changed"
        );
    }

    // The complementary limit, recorded as a test because it is a decision
    // rather than an accident: redaction matches KEYS, never VALUES, so a
    // merchant who types a secret into the free-text note stores it verbatim.
    let leaky = ctx("reset the back register password to hunter2", "user-a");
    audit_topology_apply(&store_db, "", 2, 3, 2, &leaky).unwrap();
    let details = &audit_rows(&store_db)[0].3;
    assert!(
        details.contains("hunter2"),
        "change_note is free text and is NOT value-scanned by design (ADR #46 §6)"
    );
}

#[test]
fn the_unscoped_graph_is_audited_under_an_empty_target_id() {
    let store_db = kasirmu_core::migrations::fresh_db();
    let context = ctx("", "user-a");

    audit_topology_apply(&store_db, "", 1, 1, 0, &context).unwrap();

    // Same "" convention as the revision row, so the two records agree about
    // which graph they describe.
    assert_eq!(audit_rows(&store_db)[0].2.as_deref(), Some(""));
}

// ── ADR #46 §6: change-note validation ─────────────────────────

#[test]
fn an_absent_or_blank_change_note_normalises_to_empty() {
    // The field is optional: an Apply must never be blocked on a merchant
    // writing a comment, so "nothing given" and "nothing but spaces" are both
    // a valid empty note rather than errors.
    assert_eq!(normalize_topology_change_note(None).unwrap(), "");
    assert_eq!(normalize_topology_change_note(Some("")).unwrap(), "");
    assert_eq!(
        normalize_topology_change_note(Some("   \n\t ")).unwrap(),
        "",
        "whitespace-only must not consume budget or land as padding in history"
    );
    // Invisible-only is blank with a non-empty spelling: format and
    // bidi characters are neither whitespace (trim keeps them) nor
    // visible text, so the canonical stored form is the empty note
    // it renders as -- the same blank the replication door demands
    // of unsigned attribution. A visible note is untouched.
    assert_eq!(
        normalize_topology_change_note(Some("\u{200b}\u{feff}")).unwrap(),
        "",
        "invisible-only must normalise to the empty note it renders as"
    );
    assert_eq!(
        normalize_topology_change_note(Some(" \u{202e}\u{2066} ")).unwrap(),
        "",
        "bidi-control-only must normalise to the empty note it renders as"
    );
    assert_eq!(
        normalize_topology_change_note(Some("moved \u{200b}grill")).unwrap(),
        "moved \u{200b}grill",
        "a visible note keeps its spelling"
    );
}

#[test]
fn a_change_note_is_trimmed_but_not_otherwise_rewritten() {
    assert_eq!(
        normalize_topology_change_note(Some("  moved the grill station  ")).unwrap(),
        "moved the grill station"
    );
}

#[test]
fn the_change_note_limit_is_counted_in_characters_not_bytes() {
    let at_limit = "a".repeat(TOPOLOGY_CHANGE_NOTE_MAX_CHARS);
    assert_eq!(
        normalize_topology_change_note(Some(&at_limit)).unwrap(),
        at_limit,
        "exactly at the limit must pass"
    );

    let over = "a".repeat(TOPOLOGY_CHANGE_NOTE_MAX_CHARS + 1);
    let err = normalize_topology_change_note(Some(&over)).unwrap_err();
    assert!(
        matches!(&err, TopologyError::TopologyValidation { code, .. }
            if code == "topology-change-note-too-long"),
        "one over the limit must be rejected, not truncated: {err:?}"
    );

    // The reason for `chars()` over `len()`: a Thai note of the same visible
    // length is several times the BYTES. A byte limit would let the sentence
    // through in English and reject it in Thai.
    // 32 chars / 96 bytes per copy, so ten copies are 320 characters but 960
    // bytes: under the limit counted as characters, over it counted as bytes.
    let thai = "เปิดเครื่องเก็บเงินเครื่องที่สอง".repeat(10);
    assert!(thai.chars().count() < TOPOLOGY_CHANGE_NOTE_MAX_CHARS);
    assert!(thai.len() > TOPOLOGY_CHANGE_NOTE_MAX_CHARS);
    assert_eq!(
        normalize_topology_change_note(Some(&thai)).unwrap(),
        thai,
        "a multi-byte note within the CHARACTER limit must be accepted"
    );
}

// ── ADR #46 §1/§8: reading history back ────────────────────────

#[test]
fn the_listing_is_newest_first_and_carries_the_record() {
    let conn = fresh_conn();
    apply_n_times(&conn, 3);

    let rows = list_topology_revision_summaries(&conn, "", 50).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter().map(|r| r.revision).collect::<Vec<_>>(),
        vec![3, 2, 1],
        "history reads newest-first"
    );
    let first = &rows[0];
    assert_eq!(first.change_note, "note");
    assert_eq!(first.published_by, "user-sweep");
    assert!(first.restorable, "inside the budget, so still restorable");
    assert!(!first.pinned);
    // The counts came from the Apply, not recomputed from the diagram.
    assert_eq!(
        (
            first.workspace_creations,
            first.workspace_updates,
            first.workspace_archives
        ),
        (1, 2, 3)
    );
}

#[test]
fn the_listing_refuses_a_corrupt_pinned_boolean() {
    // `pinned` is an exact boolean: a stored 2 (only a rebuilt or
    // hand-edited table can hold one) must fault the listing whole
    // rather than read as pinned-or-not by truthiness -- the pin
    // flag decides what the retention sweep may deflate, so a
    // guessed reading could prune a revision the operator pinned.
    let conn = fresh_conn();
    apply_n_times(&conn, 2);
    assert_eq!(
        list_topology_revision_summaries(&conn, "", 50)
            .unwrap()
            .len(),
        2
    );

    // The schema CHECK refuses pinned = 2; ignore it to stand in
    // for a table rebuilt/restored without the constraint.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE topology_revisions SET pinned = 2 WHERE revision = 1",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let err = list_topology_revision_summaries(&conn, "", 50)
        .expect_err("a corrupt pinned value must fault the listing");
    assert!(
        matches!(err, TopologyError::Db(_)),
        "expected the row fault to surface, got {err:?}"
    );
}

#[test]
fn the_listing_marks_pruned_rows_without_dropping_them() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);
    sweep(&conn, 20);

    let rows = list_topology_revision_summaries(&conn, "", 50).unwrap();
    // 25 rows still listed — deflation prunes RESTORABILITY, never the record.
    assert_eq!(rows.len(), 25);
    let restorable: Vec<i64> = rows
        .iter()
        .filter(|r| r.restorable)
        .map(|r| r.revision)
        .collect();
    assert_eq!(restorable.len(), 20);
    assert_eq!(
        rows.iter()
            .find(|r| r.revision == 1)
            .map(|r| (r.restorable, r.change_note.clone())),
        Some((false, "note".to_string())),
        "a deflated row must still say who, when, and why"
    );
}

#[test]
fn load_distinguishes_deflated_from_absent() {
    // THE distinction §4's deflate-instead-of-delete buys. Collapsing these
    // would make a pruned deploy read as though it never happened — rewriting
    // history at the moment someone is reconstructing an incident.
    let conn = fresh_conn();
    apply_n_times(&conn, 25);
    sweep(&conn, 20);

    let deflated = load_topology_revision_row(&conn, "", 1).unwrap();
    assert!(
        matches!(&deflated, TopologyRevisionLookup::Deflated { change_note, .. }
            if change_note == "note"),
        "revision 1 was Applied, so it must not read as absent: {deflated:?}"
    );

    let absent = load_topology_revision_row(&conn, "", 999).unwrap();
    assert!(matches!(absent, TopologyRevisionLookup::NotFound));
}

#[test]
fn load_returns_the_envelope_byte_for_byte_when_it_can() {
    let conn = fresh_conn();
    apply_n_times(&conn, 1);

    let found = load_topology_revision_row(&conn, "", 1).unwrap();
    let TopologyRevisionLookup::Restorable {
        envelope,
        contract_schema_version,
        change_note,
        ..
    } = found
    else {
        panic!("revision 1 is inside the budget and must be restorable: {found:?}");
    };

    assert_eq!(change_note, "note");
    assert_eq!(
        contract_schema_version as u64,
        kasirmu_core::topology::TOPOLOGY_CONTRACT_SCHEMA_VERSION
    );
    // Same bytes `settings` holds, so the browser can diff and restore-to-draft
    // without reconstructing a graph the backend never wrote.
    let live = kasirmu_core::Settings::get(&conn, TOPOLOGY_SETTING_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(envelope, live);
    let parsed: Value = serde_json::from_str(&envelope).unwrap();
    assert_eq!(parsed["revision"], 1);
}

#[test]
fn the_listing_is_scoped_to_one_branch() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");
    for (branch, count) in [("branch-a", 2u64), ("branch-b", 1u64)] {
        let key = format!("{TOPOLOGY_SETTING_KEY}/{branch}");
        for expected in 0..count {
            save_topology_json_at_key_with_revision(
                &conn,
                vec![store_node("store-1")],
                vec![],
                &key,
                &[],
                Some(expected),
                None,
                None,
                Some(&context),
            )
            .unwrap();
        }
    }

    assert_eq!(
        list_topology_revision_summaries(&conn, "branch-a", 50)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        list_topology_revision_summaries(&conn, "branch-b", 50)
            .unwrap()
            .len(),
        1
    );
    // The unscoped legacy graph is its own scope, not a catch-all.
    assert!(
        list_topology_revision_summaries(&conn, "", 50)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_listing_limit_is_clamped_not_trusted() {
    // The parameter arrives from the renderer, so an unclamped LIMIT is both a
    // memory hazard and a way to ask for the whole table.
    assert_eq!(normalize_topology_revision_limit(None), 50);
    assert_eq!(normalize_topology_revision_limit(Some(5)), 5);
    assert_eq!(
        normalize_topology_revision_limit(Some(0)),
        1,
        "zero must not mean 'everything'"
    );
    assert_eq!(normalize_topology_revision_limit(Some(u32::MAX)), 200);
}

// ── ADR #46 §4: pinning ────────────────────────────────────────

fn is_restorable(conn: &rusqlite::Connection, branch_id: &str, revision: i64) -> bool {
    conn.query_row(
        "SELECT (diagram IS NOT NULL) FROM topology_revisions
         WHERE branch_id = ?1 AND revision = ?2",
        rusqlite::params![branch_id, revision],
        |r| r.get::<_, i64>(0).map(|v| v != 0),
    )
    .unwrap()
}

#[test]
fn a_pin_protects_a_row_the_sweep_would_otherwise_deflate() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);

    // Pin the OLDEST — the one a sweep always reaches first.
    let result = set_topology_revision_pinned(&conn, "", 1, true).unwrap();
    assert_eq!(result.status, "updated");
    assert!(result.pinned);
    assert!(result.restorable, "the snapshot is still there to protect");
    assert!(!result.pruned_by_next_sweep);

    sweep(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);
    assert!(
        is_restorable(&conn, "", 1),
        "§4: a known-good graph stays restorable however busy the branch gets after it"
    );
    // The rows the sweep WOULD have taken are gone, so the pin did something.
    for rev in 2..=5 {
        assert!(
            !is_restorable(&conn, "", rev),
            "revision {rev} should have been deflated"
        );
    }
    // Additive: 20 unpinned slots plus the one pin.
    assert_eq!(restorable_count(&conn, ""), 21);
}

#[test]
fn pinning_an_already_deflated_row_succeeds_but_is_not_restorable() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);
    sweep(&conn, 20);
    assert!(!is_restorable(&conn, "", 1));

    // Marking the record is legitimate; refusing would imply the graph could
    // come back. The result must say plainly that it cannot.
    let result = set_topology_revision_pinned(&conn, "", 1, true).unwrap();
    assert_eq!(result.status, "updated");
    assert!(result.pinned);
    assert!(
        !result.restorable,
        "a pin cannot resurrect a dropped snapshot"
    );
    // The invariant a real bug violated: a PINNED row is exempt from deflation
    // by definition, so a successful pin must never report that the sweep will
    // prune it — least of all for a row far outside the budget.
    assert!(
        !result.pruned_by_next_sweep,
        "a pin that reports its own pruning is self-contradictory"
    );
}

#[test]
fn unpinning_past_the_budget_warns_that_the_next_sweep_prunes_it() {
    let conn = fresh_conn();
    apply_n_times(&conn, 25);
    set_topology_revision_pinned(&conn, "", 1, true).unwrap();
    sweep(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);

    // Rev 1 is now outside the 20-slot window and survives ONLY because of the
    // pin. Unpinning must say so rather than let the UI report success and
    // watch the snapshot vanish minutes later.
    let result = set_topology_revision_pinned(&conn, "", 1, false).unwrap();
    assert!(!result.pinned);
    assert!(
        result.pruned_by_next_sweep,
        "§4's additive rule means this row is now past the budget"
    );

    // And the warning is accurate, not decorative.
    sweep(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);
    assert!(!is_restorable(&conn, "", 1));
}

#[test]
fn the_pin_result_and_the_sweep_agree_on_the_cutoff() {
    // Both ask `unpinned_cutoff_revision`. If they drifted, the UI would
    // promise retention the sweep then took back — the exact failure sharing
    // the helper exists to prevent. Asserted as a real biconditional: warned
    // <=> the next sweep drops it.
    let cases = [
        1i64, 4, 5, // at or below the cutoff
        6, 12, 25, // inside the 20-slot window
    ];
    for revision in cases {
        // Fresh database per case: pinning and sweeping mutate the branch, so
        // a shared one would make each iteration test a different budget.
        let conn = fresh_conn();
        apply_n_times(&conn, 25);

        let warned = set_topology_revision_pinned(&conn, "", revision, false)
            .unwrap()
            .pruned_by_next_sweep;
        let was_restorable = is_restorable(&conn, "", revision);
        sweep(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);
        let now_restorable = is_restorable(&conn, "", revision);
        let dropped = was_restorable && !now_restorable;

        assert_eq!(
            warned, dropped,
            "revision {revision}: pin result said pruned_by_next_sweep={warned} \
             but the sweep dropped it={dropped}"
        );
    }
}

#[test]
fn pinning_an_unknown_revision_reports_not_found_without_touching_history() {
    let conn = fresh_conn();
    apply_n_times(&conn, 3);

    let result = set_topology_revision_pinned(&conn, "", 999, true).unwrap();
    assert_eq!(result.status, "not-found");
    assert!(!result.restorable);
    assert_eq!(revision_count(&conn), 3, "no row may be created by a pin");
}

#[test]
fn pins_are_scoped_to_one_branch() {
    let conn = fresh_conn();
    let context = ctx("", "user-a");
    for branch in ["branch-a", "branch-b"] {
        let key = format!("{TOPOLOGY_SETTING_KEY}/{branch}");
        for expected in 0..3u64 {
            save_topology_json_at_key_with_revision(
                &conn,
                vec![store_node("store-1")],
                vec![],
                &key,
                &[],
                Some(expected),
                None,
                None,
                Some(&context),
            )
            .unwrap();
        }
    }

    set_topology_revision_pinned(&conn, "branch-a", 1, true).unwrap();

    let pinned_of = |b: &str| {
        conn.query_row(
            "SELECT COUNT(*) FROM topology_revisions WHERE branch_id = ?1 AND pinned = 1",
            rusqlite::params![b],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!((pinned_of("branch-a"), pinned_of("branch-b")), (1, 0));
}

#[test]
fn metadata_columns_persisted_and_read_back() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let ctx = TopologyRevisionContext {
        change_note: "phase 1 metadata commit",
        published_by: "user-author",
        workspace_creations: 2,
        workspace_updates: 1,
        workspace_archives: 0,
        org_id: Some("org-acme"),
        actor: Some("user-actor"),
        key_id: Some("key-2026-v1"),
        signature: Some("a1b2c3d4e5f6"),
        base_revision: Some(42),
    };

    let graph = TopologyRevisionGraph {
        envelope: r#"{"nodes":[],"wires":[]}"#,
        node_count: 2,
        wire_count: 1,
    };
    insert_topology_revision(&tx, "branch-meta", 43, &graph, &ctx).unwrap();
    tx.commit().unwrap();

    let summaries = list_topology_revision_summaries(&conn, "branch-meta", 10).unwrap();
    assert_eq!(summaries.len(), 1);
    let s = &summaries[0];
    assert_eq!(s.revision, 43);
    assert_eq!(s.change_note, "phase 1 metadata commit");
    assert_eq!(s.published_by, "user-author");
    assert_eq!(s.org_id, "org-acme");
    assert_eq!(s.actor, "user-actor");
    assert_eq!(s.key_id.as_deref(), Some("key-2026-v1"));
    assert_eq!(s.signature.as_deref(), Some("a1b2c3d4e5f6"));
    assert_eq!(s.base_revision, Some(42));

    match load_topology_revision_row(&conn, "branch-meta", 43).unwrap() {
        TopologyRevisionLookup::Restorable {
            org_id,
            actor,
            key_id,
            signature,
            base_revision,
            ..
        } => {
            assert_eq!(org_id, "org-acme");
            assert_eq!(actor, "user-actor");
            assert_eq!(key_id.as_deref(), Some("key-2026-v1"));
            assert_eq!(signature.as_deref(), Some("a1b2c3d4e5f6"));
            assert_eq!(base_revision, Some(42));
        }
        _ => panic!("expected restorable revision"),
    }
}

#[test]
fn scoped_listing_strictly_isolates_by_tenant_and_org() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();

    let ctx_a = TopologyRevisionContext {
        change_note: "tenant A org 1",
        published_by: "user-a",
        workspace_creations: 0,
        workspace_updates: 0,
        workspace_archives: 0,
        org_id: Some("org-1"),
        actor: Some("user-a"),
        key_id: None,
        signature: None,
        base_revision: None,
    };
    insert_topology_revision(&tx, "branch-common", 1, &EMPTY_GRAPH, &ctx_a).unwrap();

    let ctx_b = TopologyRevisionContext {
        change_note: "tenant A org 2",
        published_by: "user-b",
        workspace_creations: 0,
        workspace_updates: 0,
        workspace_archives: 0,
        org_id: Some("org-2"),
        actor: Some("user-b"),
        key_id: None,
        signature: None,
        base_revision: None,
    };
    insert_topology_revision(&tx, "branch-common", 2, &EMPTY_GRAPH, &ctx_b).unwrap();
    tx.commit().unwrap();

    // Isolated queries for tenant "default" + org-1 should only see revision 1
    let org1_revisions =
        list_topology_revision_summaries_scoped(&conn, "branch-common", "default", "org-1", 10)
            .unwrap();
    assert_eq!(org1_revisions.len(), 1);
    assert_eq!(org1_revisions[0].revision, 1);
    assert_eq!(org1_revisions[0].org_id, "org-1");

    // Isolated queries for tenant "default" + org-2 should only see revision 2
    let org2_revisions =
        list_topology_revision_summaries_scoped(&conn, "branch-common", "default", "org-2", 10)
            .unwrap();
    assert_eq!(org2_revisions.len(), 1);
    assert_eq!(org2_revisions[0].revision, 2);
    assert_eq!(org2_revisions[0].org_id, "org-2");

    // Query for a non-existent org gets 0 rows
    let empty_revisions = list_topology_revision_summaries_scoped(
        &conn,
        "branch-common",
        "default",
        "org-foreign",
        10,
    )
    .unwrap();
    assert_eq!(empty_revisions.len(), 0);
}

#[test]
fn cryptographic_signing_and_verification_roundtrip() {
    let key = b"secret-authoritative-signing-key";
    let tenant_id = "tenant-xyz";
    let org_id = "org-main";
    let branch_id = "branch-1";
    let revision = 10;
    let base_revision = Some(9);
    let envelope = r#"{"schema_version":1,"revision":10,"nodes":[],"wires":[]}"#;

    let payload = canonical_topology_revision_payload(
        tenant_id,
        org_id,
        branch_id,
        revision,
        base_revision,
        envelope,
    );

    let signature = sign_topology_revision_payload(key, &payload);
    assert!(!signature.is_empty());

    // Valid signature verifies true
    assert!(verify_topology_revision_signature(
        key, &payload, &signature
    ));

    // Tampered payload fails verification
    let tampered_payload = canonical_topology_revision_payload(
        tenant_id,
        org_id,
        branch_id,
        revision + 1,
        base_revision,
        envelope,
    );
    assert!(!verify_topology_revision_signature(
        key,
        &tampered_payload,
        &signature
    ));

    // Tampered key fails verification
    assert!(!verify_topology_revision_signature(
        b"wrong-key",
        &payload,
        &signature
    ));

    // Corrupted signature fails verification
    assert!(!verify_topology_revision_signature(
        key, &payload, "deadbeef"
    ));
}

// ── Slice 24b: summary Debug, scoped signed rows, verify refusals,
// ── broken-table arms, pin atomicity + deflated-unpin warning ─────

#[test]
fn s24b_revision_summary_debug_redacts_the_signature() {
    // The summary rides logs and error reports; its signature must
    // never print, while the fields an operator needs to identify
    // the row stay visible.
    let summary = TopologyRevisionSummary {
        revision: 7,
        change_note: "moved the kds".into(),
        published_at: "2026-12-26T00:00:00.000Z".into(),
        published_by: "user-rina".into(),
        pinned: true,
        node_count: 3,
        wire_count: 2,
        workspace_creations: 1,
        workspace_updates: 0,
        workspace_archives: 0,
        contract_schema_version: 1,
        restorable: true,
        org_id: "org-1".into(),
        actor: "user-rina".into(),
        key_id: Some("key-2026-v1".into()),
        signature: Some("s24b-secret-signature-value".into()),
        base_revision: Some(6),
    };
    let debug = format!("{summary:?}");
    assert!(
        !debug.contains("s24b-secret-signature-value"),
        "signature must be redacted in Debug: {debug}"
    );
    assert!(debug.contains("<redacted>"), "got {debug}");
    for visible in [
        "revision: 7",
        "moved the kds",
        "user-rina",
        "org-1",
        "key-2026-v1",
    ] {
        assert!(
            debug.contains(visible),
            "Debug must keep {visible}: {debug}"
        );
    }
}

#[test]
fn s24b_scoped_listing_carries_signed_metadata_and_isolates_tenant() {
    // The scoped listing is the replication/audit read: a signed row
    // must carry key_id + signature through (not collapse to None),
    // and another tenant's row on the same branch+org must not leak.
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let signed = TopologyRevisionContext::new("signed deploy", "user-a", 0, 0, 0)
        .with_signed_metadata(
            Some("org-1"),
            Some("actor-a"),
            Some("key-2026-v1"),
            Some("a1b2c3"),
            Some(0),
        );
    insert_topology_revision_scoped(&tx, "branch-s24b", "tenant-a", 1, &EMPTY_GRAPH, &signed)
        .unwrap();
    let foreign = TopologyRevisionContext::new("foreign deploy", "user-b", 0, 0, 0)
        .with_signed_metadata(Some("org-1"), Some("actor-b"), None, None, None);
    insert_topology_revision_scoped(&tx, "branch-s24b", "tenant-b", 2, &EMPTY_GRAPH, &foreign)
        .unwrap();
    tx.commit().unwrap();

    let rows =
        list_topology_revision_summaries_scoped(&conn, "branch-s24b", "tenant-a", "org-1", 10)
            .unwrap();
    assert_eq!(rows.len(), 1, "tenant-b row must not leak into tenant-a");
    assert_eq!(rows[0].revision, 1);
    assert_eq!(rows[0].key_id.as_deref(), Some("key-2026-v1"));
    assert_eq!(rows[0].signature.as_deref(), Some("a1b2c3"));
    assert_eq!(rows[0].actor, "actor-a");
    assert_eq!(rows[0].base_revision, Some(0));
}

#[test]
fn s24b_verify_refuses_malformed_signatures() {
    // A signature that is not even hex (or is odd-length / empty)
    // is a refusal, never a panic or a pass; the genuine signature
    // for the same payload still verifies, and an empty HMAC key is
    // a valid key whose signatures verify only under that key.
    let payload =
        canonical_topology_revision_payload("tenant-a", "org-1", "branch-1", 2, None, "{}");
    let signature = sign_topology_revision_payload(b"s24b-key", &payload);
    assert!(verify_topology_revision_signature(
        b"s24b-key",
        &payload,
        &signature
    ));
    for malformed in ["", "zz", "abc", "a1 b2", "0x12"] {
        assert!(
            !verify_topology_revision_signature(b"s24b-key", &payload, malformed),
            "malformed signature {malformed:?} must refuse"
        );
    }
    let empty_key_signature = sign_topology_revision_payload(b"", &payload);
    assert!(verify_topology_revision_signature(
        b"",
        &payload,
        &empty_key_signature
    ));
    assert!(!verify_topology_revision_signature(
        b"s24b-key",
        &payload,
        &empty_key_signature
    ));
    // Base revision is bound into the payload: none != some(0).
    let with_base =
        canonical_topology_revision_payload("tenant-a", "org-1", "branch-1", 2, Some(0), "{}");
    assert_ne!(payload, with_base);
    assert!(!verify_topology_revision_signature(
        b"s24b-key",
        &with_base,
        &signature
    ));
}

#[test]
fn s24b_broken_table_faults_surface_instead_of_empty_answers() {
    // With the revisions table gone, the scoped listing and the
    // retention sweep must surface the Db fault — an empty listing
    // reads as "never deployed" and a silent sweep as "retention
    // done", both false.
    let conn = fresh_conn();
    conn.execute("DROP TABLE topology_revisions", []).unwrap();
    assert!(matches!(
        list_topology_revision_summaries_scoped(&conn, "branch-a", "default", "org-1", 10),
        Err(TopologyError::Db(_))
    ));
    assert!(matches!(
        cleanup_old_topology_revisions(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP),
        Err(TopologyError::Db(_))
    ));
}

#[test]
fn s24b_sweep_update_fault_is_reported_and_keeps_snapshots() {
    // If the deflation UPDATE itself faults, the sweep reports it
    // and the snapshots it was about to drop are still there — a
    // swallowed fault would report retention done while history
    // silently kept growing (or worse, half-deflated).
    let conn = fresh_conn();
    apply_n_times(&conn, 25);
    conn.execute(
        "CREATE TRIGGER s24b_no_deflate
         BEFORE UPDATE OF diagram ON topology_revisions
         BEGIN SELECT RAISE(ABORT, 's24b deflate refused'); END",
        [],
    )
    .unwrap();
    assert!(
        cleanup_old_topology_revisions(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP).is_err(),
        "a faulting deflation update must surface"
    );
    assert_eq!(
        restorable_count(&conn, ""),
        25,
        "no snapshot may be dropped by a faulted sweep"
    );
}

#[test]
fn s24b_pin_fault_after_update_leaves_the_row_unpinned() {
    // Pin is one decision: if reading the row back faults, the
    // caller is told the pin failed — so the pin must not have
    // taken effect behind the error.
    let conn = fresh_conn();
    apply_n_times(&conn, 1);
    conn.execute("ALTER TABLE topology_revisions DROP COLUMN diagram", [])
        .unwrap();
    assert!(
        set_topology_revision_pinned(&conn, "", 1, true).is_err(),
        "the read-back fault must surface"
    );
    let pinned: i64 = conn
        .query_row(
            "SELECT pinned FROM topology_revisions WHERE branch_id = '' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 0, "a failed pin must not leave the row pinned");
}

#[test]
fn s24b_unpinning_a_deflated_row_does_not_warn_of_pruning() {
    // pruned_by_next_sweep is a biconditional with the sweep: it
    // warns exactly when the next sweep will drop a snapshot. A
    // row whose snapshot is already gone cannot be pruned again,
    // so unpinning it must not warn — the UI would tell the
    // merchant a snapshot is about to vanish that already has.
    let conn = fresh_conn();
    apply_n_times(&conn, 25);
    sweep(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);
    assert!(!is_restorable(&conn, "", 1));
    set_topology_revision_pinned(&conn, "", 1, true).unwrap();
    let result = set_topology_revision_pinned(&conn, "", 1, false).unwrap();
    assert_eq!(result.status, "updated");
    assert!(!result.restorable);
    assert!(
        !result.pruned_by_next_sweep,
        "an already-deflated row has nothing for the next sweep to prune"
    );
    // And the sweep indeed drops nothing more from this row.
    sweep(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);
    assert!(!is_restorable(&conn, "", 1));
}

// ── Slice 34b: corrupt-row conversion faults, verify invariant, ───
// ── summary/pin wire shapes ────────────────────────────────────────

#[test]
fn s34b_corrupt_row_faults_both_listings_instead_of_empty_history() {
    // A row whose stored types no longer convert (here `node_count`
    // holding text) must surface as a Db fault in BOTH listings.
    // Answering an empty or partial history would tell a merchant
    // the deploy never happened.
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let signed = TopologyRevisionContext::new("signed deploy", "user-a", 0, 0, 0)
        .with_signed_metadata(Some("org-1"), Some("actor-a"), None, None, None);
    insert_topology_revision_scoped(&tx, "branch-s34b", "tenant-a", 1, &EMPTY_GRAPH, &signed)
        .unwrap();
    tx.commit().unwrap();
    conn.execute(
        "UPDATE topology_revisions SET node_count = 'not-a-number'
         WHERE branch_id = 'branch-s34b' AND revision = 1",
        [],
    )
    .unwrap();

    for result in [
        list_topology_revision_summaries(&conn, "branch-s34b", 10),
        list_topology_revision_summaries_scoped(&conn, "branch-s34b", "tenant-a", "org-1", 10),
    ] {
        assert!(
            matches!(result, Err(TopologyError::Db(_))),
            "a corrupt row must fault, not vanish from history: {result:?}"
        );
    }

    // Repairing the row restores both listings.
    conn.execute(
        "UPDATE topology_revisions SET node_count = 0
         WHERE branch_id = 'branch-s34b' AND revision = 1",
        [],
    )
    .unwrap();
    assert_eq!(
        list_topology_revision_summaries(&conn, "branch-s34b", 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        list_topology_revision_summaries_scoped(&conn, "branch-s34b", "tenant-a", "org-1", 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn s34b_corrupt_row_faults_load_instead_of_not_found() {
    // The single-revision read draws the same line: a row that
    // exists but cannot convert is a fault, never NotFound.
    let conn = fresh_conn();
    apply_n_times(&conn, 1);
    conn.execute(
        "UPDATE topology_revisions SET contract_schema_version = 'not-a-number'
         WHERE branch_id = '' AND revision = 1",
        [],
    )
    .unwrap();
    assert!(matches!(
        load_topology_revision_row(&conn, "", 1),
        Err(TopologyError::Db(_))
    ));

    conn.execute(
        "UPDATE topology_revisions SET contract_schema_version = 2
         WHERE branch_id = '' AND revision = 1",
        [],
    )
    .unwrap();
    assert!(matches!(
        load_topology_revision_row(&conn, "", 1).unwrap(),
        TopologyRevisionLookup::Restorable {
            contract_schema_version: 2,
            ..
        }
    ));
}

#[test]
fn s34b_verify_accepts_any_key_length_and_refuses_cross_key() {
    // HMAC keys have no length limits (the invariant verify now
    // states): a key far past the block size signs and verifies,
    // and its signature is a refusal under any other key.
    let payload =
        canonical_topology_revision_payload("tenant-a", "org-1", "branch-1", 2, None, "{}");
    let long_key = vec![b'k'; 8192];
    let signature = sign_topology_revision_payload(&long_key, &payload);
    assert!(verify_topology_revision_signature(
        &long_key, &payload, &signature
    ));
    assert!(!verify_topology_revision_signature(
        b"s34b-key",
        &payload,
        &signature
    ));
}

#[test]
fn s34b_summary_and_pin_wire_shapes_omit_absent_authority() {
    // The browser consumes these two shapes beside the graph result:
    // camelCase throughout, and absent authority metadata omitted
    // rather than null, so presence itself is the signal.
    let summary = TopologyRevisionSummary {
        revision: 7,
        change_note: "moved the kds".into(),
        published_at: "2026-12-26T00:00:00.000Z".into(),
        published_by: "user-rina".into(),
        pinned: false,
        node_count: 3,
        wire_count: 2,
        workspace_creations: 1,
        workspace_updates: 0,
        workspace_archives: 0,
        contract_schema_version: 2,
        restorable: true,
        org_id: "org-1".into(),
        actor: "user-rina".into(),
        key_id: None,
        signature: None,
        base_revision: None,
    };
    let json = serde_json::to_value(&summary).unwrap();
    assert_eq!(json["changeNote"], "moved the kds");
    assert_eq!(json["publishedBy"], "user-rina");
    assert_eq!(json["contractSchemaVersion"], 2);
    assert_eq!(json["orgId"], "org-1");
    for absent in ["keyId", "signature", "baseRevision"] {
        assert!(
            json.get(absent).is_none(),
            "{absent} must be omitted: {json}"
        );
    }

    let pin = TopologyRevisionPinResult {
        status: "updated",
        revision: 7,
        pinned: false,
        restorable: true,
        pruned_by_next_sweep: true,
    };
    let json = serde_json::to_value(&pin).unwrap();
    assert_eq!(json["status"], "updated");
    assert_eq!(json["prunedByNextSweep"], true);
}

// ── Slice 35b: sweep fault on a corrupt branch id ───────────────────

#[test]
fn s35b_sweep_faults_on_a_corrupt_branch_id_instead_of_skipping_it() {
    // The sweep first enumerates branches that still hold snapshots.
    // A row whose branch_id no longer converts to text must surface
    // as the sweep error: silently skipping the branch would report
    // retention done while its snapshots grow forever. The refusal
    // isolates to the corrupt branch, though -- a healthy branch in
    // the same sweep still deflates (pinned by
    // sweep_isolates_a_corrupt_branch_id_and_still_deflates_healthy_branches),
    // because the surfaced error is what keeps the corruption visible,
    // not wedging every other branch behind it.
    let conn = fresh_conn();
    apply_n_times(&conn, 3);
    conn.execute(
        "UPDATE topology_revisions SET branch_id = X'FFFE' WHERE revision = 1",
        [],
    )
    .unwrap();

    let result = cleanup_old_topology_revisions(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP);
    assert!(
        matches!(result, Err(TopologyError::Db(_))),
        "a corrupt branch id must fault the sweep: {result:?}"
    );
    assert_eq!(
        restorable_count(&conn, ""),
        2,
        "within the keep budget nothing deflates; the corrupt row keeps its snapshot"
    );
}

#[test]
fn s35b_empty_authority_columns_read_as_absent_everywhere() {
    // The insert stores "" for a missing key/signature. Both listings
    // and the single-revision load must read that back as absent —
    // a blank key id presented as present would send a verifier
    // looking for a key that was never named.
    let conn = fresh_conn();
    apply_n_times(&conn, 1);

    let listed = list_topology_revision_summaries(&conn, "", 10).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].key_id, None);
    assert_eq!(listed[0].signature, None);

    let scoped =
        list_topology_revision_summaries_scoped(&conn, "", "default", "default", 10).unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].key_id, None);
    assert_eq!(scoped[0].signature, None);

    match load_topology_revision_row(&conn, "", 1).unwrap() {
        TopologyRevisionLookup::Restorable {
            key_id, signature, ..
        } => {
            assert_eq!(key_id, None);
            assert_eq!(signature, None);
        }
        other => panic!("expected a restorable revision, got {other:?}"),
    }
}

#[test]
fn canonical_payload_spells_absent_base_revision_as_none() {
    // Manual-mutant survivor (2026-12-31, Agent #3): spelling an
    // absent base revision as "" instead of "none" passed the
    // suite. The canonical payload is the signed format (ADR-66):
    // signer and verifier must agree byte-for-byte, and "none"
    // keeps an absent base distinct from every numeric spelling.
    let payload =
        canonical_topology_revision_payload("tenant-a", "org-hq", "branch-main", 7, None, "{}");
    let (scope, hash) = payload.rsplit_once(':').unwrap();
    assert_eq!(scope, "tenant-a:org-hq:branch-main:7:none");
    assert_eq!(hash.len(), 64, "envelope hash is SHA-256 hex: {payload}");
    assert!(
        hash.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );

    let with_base =
        canonical_topology_revision_payload("tenant-a", "org-hq", "branch-main", 7, Some(6), "{}");
    assert!(
        with_base.starts_with("tenant-a:org-hq:branch-main:7:6:"),
        "{with_base}"
    );
    assert_ne!(payload, with_base);
    // The envelope is hashed, never embedded verbatim.
    assert!(!payload.contains("{}"));
}

#[test]
fn revision_actor_falls_back_to_publisher_and_explicit_actor_wins() {
    // Manual-mutant survivor (2026-12-31, Agent #3): falling back
    // to "" instead of `published_by` for a missing actor passed
    // the suite, leaving history rows with blank attribution.
    let conn = fresh_conn();
    let context = ctx("first", "user-rina");
    save(&conn, vec![store_node("store-1")], Some(0), Some(&context)).unwrap();
    let (actor, org): (String, String) = conn
        .query_row(
            "SELECT actor, org_id FROM topology_revisions WHERE revision = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(actor, "user-rina");
    assert_eq!(org, "default");

    let mut explicit = ctx("second", "user-rina");
    explicit.actor = Some("user-bimo");
    explicit.org_id = Some("org-hq");
    save(&conn, vec![store_node("store-1")], Some(1), Some(&explicit)).unwrap();
    let (actor, org): (String, String) = conn
        .query_row(
            "SELECT actor, org_id FROM topology_revisions WHERE revision = 2",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(actor, "user-bimo");
    assert_eq!(org, "org-hq");
}

/// Rebuild `topology_revisions` the way a restore/rebuild outside the
/// writers could leave it: identity columns declaring a loosened
/// collation, and no UNIQUE(branch_id, revision) unless asked for.
fn rebuild_revisions_table(conn: &rusqlite::Connection, collation: &str, unique: bool) {
    let unique_clause = if unique {
        ", UNIQUE (branch_id, revision)"
    } else {
        ""
    };
    conn.execute_batch(&format!(
        "DROP TABLE topology_revisions;
         CREATE TABLE topology_revisions (
             id TEXT PRIMARY KEY,
             branch_id TEXT NOT NULL DEFAULT '' COLLATE {collation},
             tenant_id TEXT NOT NULL DEFAULT 'default' COLLATE {collation},
             org_id TEXT NOT NULL DEFAULT 'default' COLLATE {collation},
             revision INTEGER NOT NULL,
             change_note TEXT NOT NULL DEFAULT '',
             diagram TEXT,
             workspace_creations INTEGER NOT NULL DEFAULT 0,
             workspace_updates INTEGER NOT NULL DEFAULT 0,
             workspace_archives INTEGER NOT NULL DEFAULT 0,
             node_count INTEGER NOT NULL DEFAULT 0,
             wire_count INTEGER NOT NULL DEFAULT 0,
             contract_schema_version INTEGER NOT NULL DEFAULT 2,
             pinned INTEGER NOT NULL DEFAULT 0,
             published_at TEXT NOT NULL DEFAULT '',
             published_by TEXT NOT NULL DEFAULT '',
             actor TEXT NOT NULL DEFAULT '',
             key_id TEXT NOT NULL DEFAULT '',
             signature TEXT NOT NULL DEFAULT '',
             base_revision INTEGER
             {unique_clause}
         );"
    ))
    .unwrap();
}

fn insert_revision_row(conn: &rusqlite::Connection, id: &str, branch_id: &str, revision: i64) {
    conn.execute(
        "INSERT INTO topology_revisions
            (id, branch_id, tenant_id, org_id, revision, change_note, diagram,
             published_at, published_by, actor)
         VALUES (?1, ?2, 'tenant-a', 'org-hq', ?3, 'note', '{}',
                 '2027-01-02T00:00:00.000Z', 'user-rina', 'user-rina')",
        rusqlite::params![id, branch_id, revision],
    )
    .unwrap();
}

/// The branch identity match must not depend on the collation a
/// rebuilt/restored `topology_revisions` table declares, the twin of
/// the staff/crm exact-id pins: under `COLLATE NOCASE` a case-variant
/// branch spelling would otherwise list, load (restore), and pin
/// another branch's revision history, and the retention sweep would
/// rank two branches as one and deflate the other's snapshot. The
/// exact spelling still resolves on the same rebuilt schema, so the
/// refusal is the spelling, not the schema.
#[test]
fn revision_doors_match_branch_identity_exactly_not_by_column_collation() {
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "NOCASE", true);
    insert_revision_row(&conn, "row-1", "branch-case", 1);
    insert_revision_row(&conn, "row-2", "branch-case", 2);
    insert_revision_row(&conn, "row-3", "BRANCH-CASE", 3);
    insert_revision_row(&conn, "row-4", "BRANCH-CASE", 4);

    assert!(
        list_topology_revision_summaries(&conn, "Branch-Case", 10)
            .unwrap()
            .is_empty(),
        "case-variant branch must list no history even under COLLATE NOCASE"
    );
    assert_eq!(
        list_topology_revision_summaries(&conn, "branch-case", 10)
            .unwrap()
            .len(),
        2
    );
    assert!(
        list_topology_revision_summaries_scoped(&conn, "branch-case", "TENANT-A", "org-hq", 10)
            .unwrap()
            .is_empty(),
        "case-variant tenant must list no history even under COLLATE NOCASE"
    );
    assert!(
        list_topology_revision_summaries_scoped(&conn, "branch-case", "tenant-a", "ORG-HQ", 10)
            .unwrap()
            .is_empty(),
        "case-variant org must list no history even under COLLATE NOCASE"
    );
    assert_eq!(
        list_topology_revision_summaries_scoped(&conn, "branch-case", "tenant-a", "org-hq", 10)
            .unwrap()
            .len(),
        2
    );

    assert!(matches!(
        load_topology_revision_row(&conn, "Branch-Case", 1).unwrap(),
        TopologyRevisionLookup::NotFound
    ));
    assert!(matches!(
        load_topology_revision_row(&conn, "branch-case", 1).unwrap(),
        TopologyRevisionLookup::Restorable { .. }
    ));

    let pin = set_topology_revision_pinned(&conn, "Branch-Case", 1, true).unwrap();
    assert_eq!(pin.status, "not-found");
    let pinned: i64 = conn
        .query_row(
            "SELECT pinned FROM topology_revisions WHERE id = 'row-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 0, "case-variant pin must not pin the exact row");

    // Retention ranks each branch alone: keeping 1 restorable deflates
    // branch-case revision 1 and BRANCH-CASE revision 3; each branch's
    // newest snapshot survives. A DISTINCT that merges the spellings
    // would visit only one branch and leave the other's row-3 live.
    cleanup_old_topology_revisions(&conn, 1).unwrap();
    let survivor: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE id = 'row-3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        survivor, None,
        "sweep must visit BRANCH-CASE as its own branch and deflate row-3"
    );
    let other_kept: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE id = 'row-4'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(other_kept.as_deref(), Some("{}"));
    let deflated: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE id = 'row-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(deflated, None);
    let kept: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE id = 'row-2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        kept.as_deref(),
        Some("{}"),
        "merged ranking would deflate the exact branch's newest-but-one too"
    );
}

/// Two rows carrying one (branch_id, revision) identity — only
/// possible when the table was rebuilt/restored without its UNIQUE
/// constraint — must refuse as ambiguous instead of first-row-wins:
/// the rows can disagree on the diagram a restore would publish.
#[test]
fn duplicate_revision_rows_refuse_instead_of_first_row_wins() {
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "BINARY", false);
    insert_revision_row(&conn, "row-1", "branch-case", 1);
    insert_revision_row(&conn, "row-2", "branch-case", 1);

    let err = load_topology_revision_row(&conn, "branch-case", 1)
        .expect_err("duplicate revision identity must refuse, not pick a row");
    assert!(
        matches!(err, TopologyError::Invalid(_)),
        "ambiguous identity refusal, got {err:?}"
    );
}

/// The pin door is the mutation twin of the load door above: two
/// rows carrying one (branch_id, revision) identity must refuse as
/// ambiguous instead of pinning BOTH rows and reporting
/// `restorable` from whichever row the read-back happens to visit
/// first. The rows can disagree on the diagram, so a first-row
/// answer can promise a restorable known-good snapshot the other
/// row does not hold, and pinning both exempts an ambiguous
/// identity from retention forever. Refusal must mutate neither
/// row, in either direction.
#[test]
fn pinning_duplicate_revision_rows_refuses_and_mutates_neither() {
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "BINARY", false);
    insert_revision_row(&conn, "row-1", "branch-case", 1);
    insert_revision_row(&conn, "row-2", "branch-case", 1);
    // The twins disagree on restorability: row-2 is deflated.
    conn.execute(
        "UPDATE topology_revisions SET diagram = NULL WHERE id = 'row-2'",
        [],
    )
    .unwrap();

    let pinned_flags = |conn: &rusqlite::Connection| -> Vec<i64> {
        let mut stmt = conn
            .prepare("SELECT pinned FROM topology_revisions ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };

    let err = set_topology_revision_pinned(&conn, "branch-case", 1, true)
        .expect_err("duplicate revision identity must refuse, not pin both rows");
    assert!(
        matches!(err, TopologyError::Invalid(_)),
        "ambiguous identity refusal, got {err:?}"
    );
    assert_eq!(
        pinned_flags(&conn),
        vec![0, 0],
        "a refused pin must mutate neither ambiguous row"
    );

    // Unpinning is the same door: with both rows pinned by hand, an
    // unpin must likewise refuse and leave both flags untouched.
    conn.execute("UPDATE topology_revisions SET pinned = 1", [])
        .unwrap();
    let err = set_topology_revision_pinned(&conn, "branch-case", 1, false)
        .expect_err("duplicate revision identity must refuse, not unpin both rows");
    assert!(
        matches!(err, TopologyError::Invalid(_)),
        "ambiguous identity refusal, got {err:?}"
    );
    assert_eq!(
        pinned_flags(&conn),
        vec![1, 1],
        "a refused unpin must mutate neither ambiguous row"
    );

    // The duplicate probe itself matches identity exactly: under a
    // rebuilt `COLLATE NOCASE` table, a case-variant branch row at
    // the same revision is a DIFFERENT branch, not a duplicate, so
    // pinning the exact spelling succeeds and touches only it.
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "NOCASE", false);
    insert_revision_row(&conn, "row-1", "branch-case", 1);
    insert_revision_row(&conn, "row-2", "BRANCH-CASE", 1);
    let result = set_topology_revision_pinned(&conn, "branch-case", 1, true)
        .expect("case-variant twin is not a duplicate of the exact branch");
    assert_eq!(result.status, "updated");
    assert_eq!(
        pinned_flags(&conn),
        vec![1, 0],
        "only the exact branch row is pinned"
    );
}

/// The retention sweep is the third mutation door over one
/// (branch_id, revision) identity, after load and pin: two rows
/// carrying one identity — only possible without the UNIQUE
/// constraint — must refuse that branch instead of ranking the
/// twins as separate revisions. Ranking them separately lets a
/// duplicate of the NEWEST revision consume the whole keep budget,
/// so the cutoff lands on the newest revision itself and the
/// deflation UPDATE destroys every snapshot in the branch,
/// including both copies of the revision the budget exists to
/// keep. Deflated diagrams cannot be recovered, so the ambiguous
/// branch must lose nothing; a clean branch in the same sweep
/// still deflates, and the refusal surfaces as an error rather
/// than a silent skip the daemon would report as retention done.
#[test]
fn sweep_refuses_branch_with_duplicate_revision_rows_and_deflates_none_of_it() {
    fn diagrams(conn: &rusqlite::Connection) -> Vec<(String, Option<String>)> {
        let mut stmt = conn
            .prepare("SELECT id, diagram FROM topology_revisions ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "BINARY", false);
    // Duplicate of the newest revision, plus one older revision:
    // keep=1 must keep revision 2, never deflate the whole branch.
    insert_revision_row(&conn, "row-1", "branch-case", 2);
    insert_revision_row(&conn, "row-2", "branch-case", 2);
    insert_revision_row(&conn, "row-3", "branch-case", 1);
    // A clean branch in the same sweep still gets its retention.
    insert_revision_row(&conn, "clean-1", "branch-clean", 2);
    insert_revision_row(&conn, "clean-2", "branch-clean", 1);

    let err = cleanup_old_topology_revisions(&conn, 1)
        .expect_err("duplicate revision identity must refuse the branch, not deflate it");
    assert!(
        matches!(err, TopologyError::Invalid(_)),
        "ambiguous identity refusal, got {err:?}"
    );
    assert_eq!(
        diagrams(&conn),
        vec![
            ("clean-1".to_string(), Some("{}".to_string())),
            ("clean-2".to_string(), None),
            ("row-1".to_string(), Some("{}".to_string())),
            ("row-2".to_string(), Some("{}".to_string())),
            ("row-3".to_string(), Some("{}".to_string())),
        ],
        "the ambiguous branch loses no snapshot; the clean branch still sweeps"
    );

    // A deflated twin is still an ambiguous identity: the surviving
    // diagram is the only copy of that revision, and ranking the
    // pair separately would deflate it plus everything older.
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "BINARY", false);
    insert_revision_row(&conn, "row-1", "branch-case", 2);
    insert_revision_row(&conn, "row-2", "branch-case", 2);
    insert_revision_row(&conn, "row-3", "branch-case", 1);
    conn.execute(
        "UPDATE topology_revisions SET diagram = NULL WHERE id = 'row-2'",
        [],
    )
    .unwrap();
    let err = cleanup_old_topology_revisions(&conn, 1)
        .expect_err("a deflated duplicate twin must still refuse the branch");
    assert!(
        matches!(err, TopologyError::Invalid(_)),
        "ambiguous identity refusal, got {err:?}"
    );
    assert_eq!(
        diagrams(&conn),
        vec![
            ("row-1".to_string(), Some("{}".to_string())),
            ("row-2".to_string(), None),
            ("row-3".to_string(), Some("{}".to_string())),
        ],
        "a refused sweep must not destroy the only surviving diagram copy"
    );

    // The duplicate probe matches branch identity exactly: under a
    // rebuilt `COLLATE NOCASE` table, a case-variant branch at the
    // same revisions is a DIFFERENT branch, not a duplicate, so
    // both branches sweep normally.
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "NOCASE", false);
    insert_revision_row(&conn, "row-1", "branch-case", 2);
    insert_revision_row(&conn, "row-2", "branch-case", 1);
    insert_revision_row(&conn, "row-3", "BRANCH-CASE", 2);
    insert_revision_row(&conn, "row-4", "BRANCH-CASE", 1);
    assert_eq!(
        cleanup_old_topology_revisions(&conn, 1).unwrap(),
        2,
        "case-variant branches are distinct identities and both sweep"
    );
    assert_eq!(
        diagrams(&conn),
        vec![
            ("row-1".to_string(), Some("{}".to_string())),
            ("row-2".to_string(), None),
            ("row-3".to_string(), Some("{}".to_string())),
            ("row-4".to_string(), None),
        ]
    );
}

/// The pin result's `pruned_by_next_sweep` is a biconditional with
/// the sweep, so it must predict the sweep's duplicate-identity
/// refusal too: when duplicate (branch_id, revision) rows exist at
/// OTHER revisions of the branch, the sweep refuses the whole
/// branch and deflates nothing, however far past the keep budget
/// the unpinned row sits. Warning anyway tells the operator the
/// snapshot is about to vanish when the next sweep will in fact
/// preserve every row in the branch (and surface the ambiguity).
/// The duplicate probe matches branch identity exactly, like the
/// sweep's: a case-variant branch's row at the same revision under
/// a rebuilt `COLLATE NOCASE` table is a different branch, not a
/// duplicate, so the warning still fires and the sweep still drops
/// the row.
#[test]
fn unpinning_does_not_warn_of_pruning_the_sweep_refuses_for_duplicate_rows() {
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "BINARY", false);
    // 22 revisions against a keep budget of 20 puts revision 1 past
    // the cutoff; the duplicate of the newest revision makes the
    // sweep refuse the branch whole.
    for revision in 1..=22 {
        insert_revision_row(&conn, &format!("row-{revision}"), "branch-case", revision);
    }
    insert_revision_row(&conn, "row-22-twin", "branch-case", 22);

    let result = set_topology_revision_pinned(&conn, "branch-case", 1, false).unwrap();
    assert_eq!(result.status, "updated");
    assert!(result.restorable);
    assert!(
        !result.pruned_by_next_sweep,
        "the sweep refuses this branch for duplicate rows and deflates \
         nothing, so the pin result must not warn of pruning"
    );

    // The prediction is accurate, not decorative: the sweep refuses
    // and revision 1 keeps its snapshot.
    let err = cleanup_old_topology_revisions(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP)
        .expect_err("duplicate revision identity must refuse the branch");
    assert!(
        matches!(err, TopologyError::Invalid(_)),
        "ambiguous identity refusal, got {err:?}"
    );
    assert!(
        is_restorable(&conn, "branch-case", 1),
        "a refused sweep deflates nothing in the branch"
    );

    // Exact identity: under `COLLATE NOCASE`, a case-variant
    // branch's revision 22 is not a duplicate of this branch's, so
    // the warning fires and the sweep drops revision 1.
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "NOCASE", false);
    for revision in 1..=22 {
        insert_revision_row(&conn, &format!("row-{revision}"), "branch-case", revision);
    }
    insert_revision_row(&conn, "row-22-variant", "BRANCH-CASE", 22);

    let result = set_topology_revision_pinned(&conn, "branch-case", 1, false).unwrap();
    assert!(
        result.pruned_by_next_sweep,
        "a case-variant branch row is not a duplicate, so the \
         past-budget warning must still fire"
    );
    cleanup_old_topology_revisions(&conn, TOPOLOGY_REVISION_RESTORABLE_KEEP).unwrap();
    assert!(
        !is_restorable(&conn, "branch-case", 1),
        "the warned-of sweep drops the past-budget row"
    );
}

/// One corrupt branch must not wedge retention for every other
/// branch (the duplicate-identity refusal already isolates its
/// branch this way): a row whose `branch_id` no longer converts to
/// text surfaces as the sweep error, its snapshot is kept, and a
/// healthy branch in the same sweep still deflates past its budget
/// instead of growing forever behind the corrupt row.
#[test]
fn sweep_isolates_a_corrupt_branch_id_and_still_deflates_healthy_branches() {
    let conn = fresh_conn();
    rebuild_revisions_table(&conn, "BINARY", false);
    insert_revision_row(&conn, "clean-1", "branch-clean", 2);
    insert_revision_row(&conn, "clean-2", "branch-clean", 1);
    insert_revision_row(&conn, "corrupt-1", "branch-corrupt", 1);
    conn.execute(
        "UPDATE topology_revisions SET branch_id = X'FFFE' WHERE id = 'corrupt-1'",
        [],
    )
    .unwrap();

    let err = cleanup_old_topology_revisions(&conn, 1)
        .expect_err("a corrupt branch id must surface, not read as retention done");
    assert!(
        matches!(err, TopologyError::Db(_)),
        "corrupt branch id refusal, got {err:?}"
    );
    assert_eq!(
        restorable_count(&conn, "branch-clean"),
        1,
        "the healthy branch still deflates past its keep budget"
    );
    let corrupt_diagram: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE id = 'corrupt-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        corrupt_diagram.as_deref(),
        Some("{}"),
        "the corrupt branch keeps its snapshot; only its identity is refused"
    );
}
