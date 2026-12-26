//! Direct pins for the conflict-detection helpers in `conflicts.rs`.
//!
//! `sync_store_tests.rs` drives these paths end to end through
//! `push_batch`/`detect_conflicts`, which proves the wiring but leaves the
//! individual arms — the fold's flag rule, `decide`'s payload choice per
//! decision, the additive merge's refusal cases, the chunked SQLite
//! statements — asserted only in aggregate. These tests name each arm
//! directly, so a regression in one fails with its own name attached.

use super::*;
use crate::conflict_resolution::Severity;

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn vv(json: &str) -> VersionVector {
    serde_json::from_str(json).unwrap()
}

fn entity_write(vector: &str, payload: &str) -> EntityWrite {
    EntityWrite {
        merged: vv(vector),
        payload: payload.to_string(),
    }
}

fn conflict_row(id: &str, tenant_id: &str, severity: &str) -> SyncConflictRow {
    SyncConflictRow {
        id: id.to_string(),
        tenant_id: tenant_id.to_string(),
        entity_type: format!("type-{id}"),
        entity_id: format!("entity-{id}"),
        local_terminal_id: format!("term-{id}"),
        local_vector: r#"{"t1":1}"#.to_string(),
        remote_vector: r#"{"t2":1}"#.to_string(),
        local_payload: format!("local-{id}"),
        remote_payload: format!("remote-{id}"),
        severity: severity.to_string(),
        // Deliberately not "open": the insert statement hardcodes the
        // status, so a caller-supplied value must not leak into the row.
        status: "dismissed".to_string(),
        resolution: Some("ignored".to_string()),
        resolved_by: Some("ignored".to_string()),
        resolved_at: Some("ignored".to_string()),
        created_at: String::default(),
    }
}

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_entity(conn: &Connection, tenant: &str, entity_type: &str, entity_id: &str) {
    conn.execute(
        "INSERT INTO sync_entity_vectors (tenant_id, entity_type, entity_id, vector, last_payload)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            tenant,
            entity_type,
            entity_id,
            format!(r#"{{"seed":"{entity_type}/{entity_id}"}}"#),
            format!("body-{tenant}-{entity_type}-{entity_id}"),
        ],
    )
    .unwrap();
}

// ── Pure helpers: keys, plan state, stored-vector parsing ────────────────

#[test]
fn unique_entities_keeps_first_appearance_and_both_key_halves() {
    let v = vv(r#"{"t1":1}"#);
    let item = |entity_type: &'static str, entity_id: &'static str| DetectionInput {
        entity_type,
        entity_id,
        vector: &v,
        payload: "{}",
    };
    let items = [
        item("stock.adjusted", "P1"),
        item("customer.updated", "P1"), // same id, different type: distinct
        item("stock.adjusted", "P2"),   // same type, different id: distinct
        item("stock.adjusted", "P1"),   // exact duplicate: dropped
        item("customer.updated", "P1"), // exact duplicate: dropped
    ];
    assert_eq!(
        unique_entities(&items),
        vec![
            key_of("stock.adjusted", "P1"),
            key_of("customer.updated", "P1"),
            key_of("stock.adjusted", "P2"),
        ],
        "first-appearance order is the statement order the queue sorts on"
    );
    assert!(unique_entities(&[]).is_empty());
    assert_eq!(key_of("a", "b"), ("a".to_string(), "b".to_string()));
}

#[test]
fn state_of_is_absent_for_unseen_keys_and_exact_for_seen_ones() {
    let mut plan = Plan::new();
    let key = key_of("stock.adjusted", "P1");
    assert_eq!(state_of(&plan, &key), (None, None));
    plan.insert(
        key.clone(),
        PlanStep {
            state: (Some(r#"{"t1":2}"#.to_string()), Some("body".to_string())),
            write: None,
        },
    );
    assert_eq!(
        state_of(&plan, &key),
        (Some(r#"{"t1":2}"#.to_string()), Some("body".to_string()))
    );
    // A key differing in either half is a different entity.
    assert_eq!(
        state_of(&plan, &key_of("stock.adjusted", "P2")),
        (None, None)
    );
    assert_eq!(
        state_of(&plan, &key_of("customer.updated", "P1")),
        (None, None)
    );
}

#[test]
fn parse_stored_vector_collapses_unparseable_to_absent() {
    assert_eq!(parse_stored_vector(None), None);
    for raw in ["", "not json", "[1,2]", r#"{"t1":"one"}"#, "42", "null"] {
        assert_eq!(
            parse_stored_vector(Some(raw.to_string())),
            None,
            "unparseable stored vector {raw:?} must read as absent, never error"
        );
    }
    assert_eq!(
        parse_stored_vector(Some(r#"{"t1":2,"t2":3}"#.to_string())),
        Some(vv(r#"{"t1":2,"t2":3}"#))
    );
    // An empty object is a real, empty vector — not absent.
    assert_eq!(
        parse_stored_vector(Some("{}".to_string())),
        Some(VersionVector::new())
    );
}

// ── fold / surviving_entities: the intra-page plan ───────────────────────

#[test]
fn fold_flag_records_the_write_without_advancing_the_baseline() {
    let key = key_of("gift_card.redeem", "gc-1");
    let mut plan = Plan::new();
    plan.insert(
        key.clone(),
        PlanStep {
            state: (Some(r#"{"t1":1}"#.to_string()), Some("stored".to_string())),
            write: None,
        },
    );
    fold(
        &mut plan,
        &key,
        Some(entity_write(r#"{"t1":1,"t2":1}"#, "stored")),
        true,
    );
    // The next item for this key still compares against the baseline…
    assert_eq!(
        state_of(&plan, &key),
        (Some(r#"{"t1":1}"#.to_string()), Some("stored".to_string())),
        "an unresolved flag must not advance the comparison state"
    );
    // …but the merged vector is still the planned write.
    let surviving = surviving_entities(std::slice::from_ref(&key), &plan);
    assert_eq!(surviving.len(), 1);
    assert_eq!(surviving[0].1.merged, vv(r#"{"t1":1,"t2":1}"#));
}

#[test]
fn fold_non_flag_advances_state_and_stale_never_clears_the_write() {
    let key = key_of("stock.adjusted", "P1");
    let mut plan = Plan::new();
    fold(
        &mut plan,
        &key,
        Some(entity_write(r#"{"t1":1}"#, "first")),
        false,
    );
    assert_eq!(
        state_of(&plan, &key),
        (Some(r#"{"t1":1}"#.to_string()), Some("first".to_string())),
        "a writing decision is what the next same-key item compares against"
    );
    // A stale item (no write) leaves both state and planned write intact.
    fold(&mut plan, &key, None, false);
    assert_eq!(
        state_of(&plan, &key),
        (Some(r#"{"t1":1}"#.to_string()), Some("first".to_string()))
    );
    let surviving = surviving_entities(std::slice::from_ref(&key), &plan);
    assert_eq!(surviving.len(), 1);
    assert_eq!(surviving[0].1.payload, "first");
    // The last writing decision wins over an earlier planned write.
    fold(
        &mut plan,
        &key,
        Some(entity_write(r#"{"t1":2}"#, "second")),
        false,
    );
    let surviving = surviving_entities(std::slice::from_ref(&key), &plan);
    assert_eq!(surviving[0].1.payload, "second");
    assert_eq!(surviving[0].1.merged, vv(r#"{"t1":2}"#));
}

#[test]
fn surviving_entities_preserves_order_and_skips_unwritten_keys() {
    let keys = vec![
        key_of("a", "1"),
        key_of("b", "2"),
        key_of("c", "3"),
        key_of("d", "4"),
    ];
    let mut plan = Plan::new();
    // "a" never entered the plan; "b" entered via a stale fold (no write);
    // "c" and "d" carry writes.
    fold(&mut plan, &keys[1], None, false);
    fold(
        &mut plan,
        &keys[2],
        Some(entity_write(r#"{"t1":1}"#, "c-body")),
        false,
    );
    fold(
        &mut plan,
        &keys[3],
        Some(entity_write(r#"{"t1":1}"#, "d-body")),
        true,
    );
    let surviving = surviving_entities(&keys, &plan);
    let got: Vec<(&str, &str)> = surviving
        .iter()
        .map(|(key, write)| (key.0.as_str(), write.payload.as_str()))
        .collect();
    assert_eq!(got, vec![("c", "c-body"), ("d", "d-body")]);
    assert!(surviving_entities(&[], &plan).is_empty());
}

// ── decide: one pin per decision arm's payload choice ────────────────────

#[test]
fn decide_apply_identical_and_stale_choose_the_right_body() {
    // Apply: incoming strictly dominates, its body replaces the stored one.
    let (decision, write) = decide(
        "gift_card.redeem",
        &vv(r#"{"t1":2}"#),
        "newer",
        Some(r#"{"t1":1}"#.to_string()),
        Some("older".to_string()),
    );
    assert_eq!(decision, Decision::Apply);
    let write = write.expect("apply writes");
    assert_eq!(write.payload, "newer");
    assert_eq!(write.merged, vv(r#"{"t1":2}"#));

    // Identical vectors: nothing new was learned, the stored body stands
    // even when the incoming body differs.
    let (decision, write) = decide(
        "gift_card.redeem",
        &vv(r#"{"t1":1}"#),
        "impostor",
        Some(r#"{"t1":1}"#.to_string()),
        Some("stored".to_string()),
    );
    assert_eq!(decision, Decision::Identical);
    assert_eq!(write.expect("identical still writes").payload, "stored");

    // Identical with no stored side at all (both empty): the incoming body
    // is the only side there is.
    let (decision, write) = decide(
        "gift_card.redeem",
        &VersionVector::new(),
        "only",
        None,
        None,
    );
    assert_eq!(decision, Decision::Identical);
    assert_eq!(write.expect("writes").payload, "only");

    // Stale: dominated incoming writes nothing at all.
    let (decision, write) = decide(
        "gift_card.redeem",
        &vv(r#"{"t1":1}"#),
        "older",
        Some(r#"{"t1":1,"t2":1}"#.to_string()),
        Some("stored".to_string()),
    );
    assert_eq!(decision, Decision::Stale);
    assert!(write.is_none(), "stale must not touch stored state");
}

#[test]
fn decide_last_writer_wins_follows_the_named_winner() {
    // Remote saw more events: remote wins, its body persists, and the
    // merged vector observes both sides.
    let (decision, write) = decide(
        "catalog.updated",
        &vv(r#"{"t2":2}"#),
        "remote",
        Some(r#"{"t1":1}"#.to_string()),
        Some("local".to_string()),
    );
    assert_eq!(
        decision,
        Decision::LastWriterWins {
            winner_is_remote: true
        }
    );
    let write = write.expect("lww writes");
    assert_eq!(write.payload, "remote");
    assert_eq!(write.merged, vv(r#"{"t1":1,"t2":2}"#));

    // Stored saw more events: stored wins and its body must survive.
    let (decision, write) = decide(
        "catalog.updated",
        &vv(r#"{"t2":1}"#),
        "remote",
        Some(r#"{"t1":2}"#.to_string()),
        Some("local".to_string()),
    );
    assert_eq!(
        decision,
        Decision::LastWriterWins {
            winner_is_remote: false
        }
    );
    let write = write.expect("lww writes");
    assert_eq!(write.payload, "local");
    assert_eq!(write.merged, vv(r#"{"t1":2,"t2":1}"#));
}

#[test]
fn decide_flag_keeps_the_stored_body_and_fails_closed_on_unreadable_bodies() {
    // Overlapping customer fields: flag, stored body preserved for review.
    let (decision, write) = decide(
        "customer.updated",
        &vv(r#"{"t2":1}"#),
        r#"{"entity_id":"c-1","email":"b@x"}"#,
        Some(r#"{"t1":1}"#.to_string()),
        Some(r#"{"entity_id":"c-1","email":"a@x"}"#.to_string()),
    );
    assert_eq!(
        decision,
        Decision::Flag {
            severity: Severity::Medium
        }
    );
    let write = write.expect("flag still advances the vector");
    assert_eq!(write.payload, r#"{"entity_id":"c-1","email":"a@x"}"#);
    assert_eq!(write.merged, vv(r#"{"t1":1,"t2":1}"#));

    // An unparseable INCOMING body cannot prove disjointness: flag, never
    // a silent field merge.
    let (decision, _) = decide(
        "customer.updated",
        &vv(r#"{"t2":1}"#),
        "not json",
        Some(r#"{"t1":1}"#.to_string()),
        Some(r#"{"entity_id":"c-1","email":"a@x"}"#.to_string()),
    );
    assert!(
        matches!(decision, Decision::Flag { .. }),
        "got {decision:?}"
    );

    // Same for an unparseable STORED body.
    let (decision, write) = decide(
        "customer.updated",
        &vv(r#"{"t2":1}"#),
        r#"{"entity_id":"c-1","phone":"555"}"#,
        Some(r#"{"t1":1}"#.to_string()),
        Some("not json".to_string()),
    );
    assert!(
        matches!(decision, Decision::Flag { .. }),
        "got {decision:?}"
    );
    assert_eq!(write.expect("writes").payload, "not json");
}

#[test]
fn decide_auto_merge_sums_deltas_and_falls_back_without_inventing() {
    let (decision, write) = decide(
        "stock.adjusted",
        &vv(r#"{"t2":1}"#),
        r#"{"entity_id":"P1","delta":3,"incoming_only":true}"#,
        Some(r#"{"t1":1}"#.to_string()),
        Some(r#"{"entity_id":"P1","delta":-5,"sku":"P1"}"#.to_string()),
    );
    assert_eq!(
        decision,
        Decision::AutoMerge {
            severity: Severity::High
        }
    );
    let merged: Value = serde_json::from_str(&write.expect("writes").payload).unwrap();
    assert_eq!(merged["delta"].as_i64(), Some(-2), "both deltas apply");
    assert_eq!(merged["sku"], "P1", "stored fields survive the merge");
    assert!(
        merged.get("incoming_only").is_none(),
        "the merged body is the stored shape, not a union"
    );

    // No numeric delta on the incoming side: keep the stored body verbatim.
    let (decision, write) = decide(
        "stock.adjusted",
        &vv(r#"{"t2":1}"#),
        r#"{"entity_id":"P1","quantity":3}"#,
        Some(r#"{"t1":1}"#.to_string()),
        Some(r#"{"entity_id":"P1","delta":-5}"#.to_string()),
    );
    assert!(matches!(decision, Decision::AutoMerge { .. }));
    assert_eq!(
        write.expect("writes").payload,
        r#"{"entity_id":"P1","delta":-5}"#
    );
}

#[test]
fn decide_treats_an_unparseable_stored_vector_as_a_first_push() {
    // Concurrent-looking money write, but the stored vector is corrupt:
    // absent means the incoming side applies and no verdict is manufactured.
    let (decision, write) = decide(
        "gift_card.redeem",
        &vv(r#"{"t2":1}"#),
        "incoming",
        Some("corrupt{".to_string()),
        Some("stored".to_string()),
    );
    assert_eq!(decision, Decision::Apply);
    let write = write.expect("writes");
    assert_eq!(write.payload, "incoming");
    assert_eq!(
        write.merged,
        vv(r#"{"t2":1}"#),
        "nothing from the corrupt side is observed"
    );
}

// ── conflict_row_for / merge_additive_deltas ─────────────────────────────

#[test]
fn conflict_row_for_attributes_the_stored_side_and_defaults_the_rest() {
    let row = conflict_row_for(
        "tenant-a",
        "gift_card.redeem",
        "gc-1",
        &vv(r#"{"t2":1}"#),
        r#"{"_terminal":"t2","amount_minor":7500}"#,
        Some(&vv(r#"{"t1":1}"#)),
        Some(r#"{"_terminal":"t1","amount_minor":5000}"#),
    );
    assert_eq!(row.tenant_id, "tenant-a");
    assert_eq!(row.entity_type, "gift_card.redeem");
    assert_eq!(row.entity_id, "gc-1");
    assert_eq!(
        row.local_terminal_id, "t1",
        "local_* names the stored writer, not the arriving peer"
    );
    assert_eq!(row.local_vector, r#"{"t1":1}"#);
    assert_eq!(row.remote_vector, r#"{"t2":1}"#);
    assert!(row.local_payload.contains("5000"));
    assert!(row.remote_payload.contains("7500"));
    assert_eq!(row.severity, "high");
    assert_eq!(row.status, "open");
    assert_eq!(row.resolution, None);
    assert!(
        uuid::Uuid::parse_str(&row.id).is_ok(),
        "row id is a minted uuid: {}",
        row.id
    );

    // No stored side: terminal is unknown, vector is the empty object,
    // payload is empty — never the incoming side dressed as local.
    for stored_payload in [None, Some("not json"), Some(r#"{"_terminal":7}"#)] {
        let row = conflict_row_for(
            "tenant-a",
            "customer.updated",
            "c-1",
            &vv(r#"{"t2":1}"#),
            r#"{"_terminal":"t2"}"#,
            None,
            stored_payload,
        );
        assert_eq!(row.local_terminal_id, "unknown");
        assert_eq!(row.local_vector, "{}");
        assert_eq!(row.local_payload, stored_payload.unwrap_or(""));
        assert_eq!(row.severity, "medium");
    }
}

#[test]
fn merge_additive_deltas_refuses_every_unsummable_shape() {
    let merged = merge_additive_deltas(
        Some(r#"{"delta":-5,"sku":"P1","nested":{"a":1}}"#),
        Some(r#"{"delta":3,"extra":"dropped"}"#),
    )
    .expect("summable pair merges");
    let merged: Value = serde_json::from_str(&merged).unwrap();
    assert_eq!(merged["delta"].as_i64(), Some(-2));
    assert_eq!(merged["sku"], "P1");
    assert_eq!(merged["nested"]["a"].as_i64(), Some(1));
    assert!(merged.get("extra").is_none());

    // Zero is a real delta, not an absent one.
    let merged = merge_additive_deltas(Some(r#"{"delta":0}"#), Some(r#"{"delta":0}"#))
        .expect("zero deltas merge");
    assert_eq!(
        serde_json::from_str::<Value>(&merged).unwrap()["delta"].as_i64(),
        Some(0)
    );

    for (stored, incoming) in [
        (None, Some(r#"{"delta":1}"#)),
        (Some(r#"{"delta":1}"#), None),
        (None, None),
        (Some("not json"), Some(r#"{"delta":1}"#)),
        (Some(r#"{"delta":1}"#), Some("not json")),
        (Some(r#"{"sku":"P1"}"#), Some(r#"{"delta":1}"#)),
        (Some(r#"{"delta":1}"#), Some(r#"{"sku":"P1"}"#)),
        (Some(r#"{"delta":"1"}"#), Some(r#"{"delta":1}"#)),
        (Some(r#"{"delta":1.5}"#), Some(r#"{"delta":1}"#)),
        (Some(r#"{"delta":1}"#), Some(r#"{"delta":null}"#)),
        (Some("[1,2]"), Some(r#"{"delta":1}"#)),
        // Overflow must refuse rather than wrap into a quantity neither
        // terminal reported.
        (
            Some(r#"{"delta":9223372036854775807}"#),
            Some(r#"{"delta":1}"#),
        ),
        (
            Some(r#"{"delta":-9223372036854775808}"#),
            Some(r#"{"delta":-1}"#),
        ),
    ] {
        assert_eq!(
            merge_additive_deltas(stored, incoming),
            None,
            "stored={stored:?} incoming={incoming:?} must not invent a sum"
        );
    }
}

// ── SQLite helpers ───────────────────────────────────────────────────────

#[test]
fn sqlite_load_entity_state_absent_present_tenant_scoped_and_erroring() {
    let conn = fresh();
    assert_eq!(
        SyncStore::load_entity_state_locked(&conn, "tenant-a", "stock.adjusted", "P1").unwrap(),
        (None, None),
        "an unseen entity is absent, not an error"
    );
    seed_entity(&conn, "tenant-a", "stock.adjusted", "P1");
    seed_entity(&conn, "tenant-b", "stock.adjusted", "P1");
    let (vector, payload) =
        SyncStore::load_entity_state_locked(&conn, "tenant-a", "stock.adjusted", "P1").unwrap();
    assert_eq!(vector.as_deref(), Some(r#"{"seed":"stock.adjusted/P1"}"#));
    assert_eq!(payload.as_deref(), Some("body-tenant-a-stock.adjusted-P1"));
    // The other tenant's row is not this tenant's state.
    assert_eq!(
        SyncStore::load_entity_state_locked(&conn, "tenant-c", "stock.adjusted", "P1").unwrap(),
        (None, None)
    );

    conn.execute_batch("DROP TABLE sync_entity_vectors")
        .unwrap();
    let err = SyncStore::load_entity_state_locked(&conn, "tenant-a", "stock.adjusted", "P1")
        .expect_err("a missing table is an error, not an unseen entity");
    assert!(err.contains("sync_entity_vectors"), "got: {err}");
}

#[test]
fn sqlite_load_states_filters_the_cross_product_and_keeps_key_order() {
    let conn = fresh();
    // Decoys: rows whose type and id each appear in the page but paired
    // differently, plus the same key under another tenant. The IN (…)
    // cross product surfaces all of them; only exact keys may come back.
    seed_entity(&conn, "tenant-a", "stock.adjusted", "P1");
    seed_entity(&conn, "tenant-a", "customer.updated", "c-1");
    seed_entity(&conn, "tenant-a", "stock.adjusted", "c-1");
    seed_entity(&conn, "tenant-a", "customer.updated", "P1");
    seed_entity(&conn, "tenant-b", "stock.adjusted", "P1");

    let keys = vec![
        key_of("customer.updated", "c-1"),
        key_of("stock.adjusted", "missing"),
        key_of("stock.adjusted", "P1"),
    ];
    let states = SyncStore::load_states_locked_sqlite(&conn, "tenant-a", &keys).unwrap();
    assert_eq!(states.len(), 3);
    assert_eq!(
        states[0].1.as_deref(),
        Some("body-tenant-a-customer.updated-c-1")
    );
    assert_eq!(states[1], (None, None), "unseen key stays absent in place");
    assert_eq!(
        states[2].1.as_deref(),
        Some("body-tenant-a-stock.adjusted-P1")
    );

    assert!(
        SyncStore::load_states_locked_sqlite(&conn, "tenant-a", &[])
            .unwrap()
            .is_empty(),
        "an empty page reads nothing"
    );

    conn.execute_batch("DROP TABLE sync_entity_vectors")
        .unwrap();
    assert!(
        SyncStore::load_states_locked_sqlite(&conn, "tenant-a", &keys).is_err(),
        "a missing table errors instead of reporting every entity unseen"
    );
}

#[test]
fn sqlite_chunk_insert_binds_each_row_and_ignores_duplicate_ids() {
    let conn = fresh();
    sync_conflicts_chunk_sqlite(&[], &conn).unwrap();
    let rows = vec![
        conflict_row("r1", "tenant-a", "high"),
        conflict_row("r2", "tenant-a", "medium"),
        conflict_row("r3", "tenant-b", "low"),
    ];
    sync_conflicts_chunk_sqlite(&rows, &conn).unwrap();

    // Each tuple bound its OWN row (numbered placeholders), and the status
    // was forced open with no resolution fields despite the input row.
    let mut stmt = conn
        .prepare(
            "SELECT id, tenant_id, entity_id, severity, status, resolution
             FROM sync_conflicts ORDER BY id",
        )
        .unwrap();
    let got: Vec<(String, String, String, String, String, Option<String>)> = stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "r1".into(),
                "tenant-a".into(),
                "entity-r1".into(),
                "high".into(),
                "open".into(),
                None
            ),
            (
                "r2".into(),
                "tenant-a".into(),
                "entity-r2".into(),
                "medium".into(),
                "open".into(),
                None
            ),
            (
                "r3".into(),
                "tenant-b".into(),
                "entity-r3".into(),
                "low".into(),
                "open".into(),
                None
            ),
        ]
    );

    // Re-inserting an existing id is a no-op, not an overwrite.
    let mut changed = conflict_row("r1", "tenant-a", "low");
    changed.local_payload = "overwritten".to_string();
    insert_conflict_locked_sqlite_row(&conn, &changed).unwrap();
    let payload: String = conn
        .query_row(
            "SELECT local_payload FROM sync_conflicts WHERE id = 'r1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(payload, "local-r1");

    // A severity outside the CHECK constraint is an error, not a silent row.
    let bad = conflict_row("r4", "tenant-a", "urgent");
    assert!(sync_conflicts_chunk_sqlite(&[bad], &conn).is_err());
}

#[test]
fn sqlite_upserts_insert_update_and_stay_tenant_scoped() {
    let conn = fresh();
    upsert_entities_chunk_sqlite(&[], &conn, "tenant-a").unwrap();
    SyncStore::upsert_entities_locked_sqlite(&conn, "tenant-a", &[]).unwrap();

    let k1 = key_of("stock.adjusted", "P1");
    let k2 = key_of("stock.adjusted", "P2");
    let w1 = entity_write(r#"{"t1":1}"#, "body-1");
    let w2 = entity_write(r#"{"t1":1}"#, "body-2");
    upsert_entities_chunk_sqlite(&[(&k1, &w1), (&k2, &w2)], &conn, "tenant-a").unwrap();

    // Second chunk updates P1 in place and adds P3; the single-row form
    // writes the same key under another tenant without touching tenant-a.
    let k3 = key_of("customer.updated", "c-1");
    let w1b = entity_write(r#"{"t1":2,"t2":1}"#, "body-1b");
    let w3 = entity_write(r#"{"t2":1}"#, "body-3");
    SyncStore::upsert_entities_locked_sqlite(&conn, "tenant-a", &[(&k1, &w1b), (&k3, &w3)])
        .unwrap();
    upsert_entity_embedding_locked_sqlite(
        &conn,
        "tenant-b",
        "stock.adjusted",
        "P1",
        entity_write(r#"{"t9":9}"#, "other-tenant"),
    )
    .unwrap();

    let read = |tenant: &str, entity_type: &str, entity_id: &str| {
        SyncStore::load_entity_state_locked(&conn, tenant, entity_type, entity_id).unwrap()
    };
    assert_eq!(
        read("tenant-a", "stock.adjusted", "P1"),
        (
            Some(r#"{"t1":2,"t2":1}"#.to_string()),
            Some("body-1b".to_string())
        ),
        "the update arm replaces vector and body together"
    );
    assert_eq!(
        read("tenant-a", "stock.adjusted", "P2").1.as_deref(),
        Some("body-2")
    );
    assert_eq!(
        read("tenant-a", "customer.updated", "c-1").1.as_deref(),
        Some("body-3")
    );
    assert_eq!(
        read("tenant-b", "stock.adjusted", "P1").1.as_deref(),
        Some("other-tenant")
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sync_entity_vectors", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 4, "update in place, never a duplicate row");

    conn.execute_batch("DROP TABLE sync_entity_vectors")
        .unwrap();
    assert!(
        upsert_entity_embedding_locked_sqlite(
            &conn,
            "tenant-a",
            "stock.adjusted",
            "P1",
            entity_write(r#"{"t1":3}"#, "x"),
        )
        .is_err()
    );
    assert!(upsert_entities_chunk_sqlite(&[(&k1, &w1)], &conn, "tenant-a").is_err());
}

#[test]
fn sqlite_chunked_writes_cross_the_detection_chunk_boundary() {
    let conn = fresh();
    let n = DETECTION_CHUNK + 1;
    let rows: Vec<SyncConflictRow> = (0..n)
        .map(|i| conflict_row(&format!("bulk-{i}"), "tenant-a", "low"))
        .collect();
    SyncStore::insert_conflicts_locked_sqlite(&conn, &[]).unwrap();
    SyncStore::insert_conflicts_locked_sqlite(&conn, &rows).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sync_conflicts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, n as i64, "the second chunk must not be dropped");

    let keys: Vec<(String, String)> = (0..n)
        .map(|i| key_of("stock.adjusted", &format!("P{i}")))
        .collect();
    let writes: Vec<EntityWrite> = (0..n)
        .map(|i| entity_write(r#"{"t1":1}"#, &format!("body-{i}")))
        .collect();
    let entities: Vec<(&(String, String), &EntityWrite)> = keys.iter().zip(&writes).collect();
    SyncStore::upsert_entities_locked_sqlite(&conn, "tenant-a", &entities).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sync_entity_vectors", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, n as i64);
    // The entity past the boundary carries its own body, not a chunk-mate's.
    let (_, payload) = SyncStore::load_entity_state_locked(
        &conn,
        "tenant-a",
        "stock.adjusted",
        &format!("P{}", DETECTION_CHUNK),
    )
    .unwrap();
    assert_eq!(
        payload.as_deref(),
        Some(format!("body-{DETECTION_CHUNK}").as_str())
    );
}

#[test]
fn conflict_row_from_sqlite_maps_every_column_and_rejects_nulls() {
    let conn = fresh();
    let row = conn
        .query_row(
            "SELECT 'id1','ten','type','ent','term','lv','rv','lp','rp',
                    'high','resolved','keep_local','alice','2026-01-01T00:00:00Z',
                    '2025-12-31T00:00:00Z'",
            [],
            conflict_row_from_sqlite,
        )
        .unwrap();
    assert_eq!(row.id, "id1");
    assert_eq!(row.tenant_id, "ten");
    assert_eq!(row.entity_type, "type");
    assert_eq!(row.entity_id, "ent");
    assert_eq!(row.local_terminal_id, "term");
    assert_eq!(row.local_vector, "lv");
    assert_eq!(row.remote_vector, "rv");
    assert_eq!(row.local_payload, "lp");
    assert_eq!(row.remote_payload, "rp");
    assert_eq!(row.severity, "high");
    assert_eq!(row.status, "resolved");
    assert_eq!(row.resolution.as_deref(), Some("keep_local"));
    assert_eq!(row.resolved_by.as_deref(), Some("alice"));
    assert_eq!(row.resolved_at.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(row.created_at, "2025-12-31T00:00:00Z");

    // The three audit columns are the only nullable ones.
    let row = conn
        .query_row(
            "SELECT 'id1','ten','type','ent','term','lv','rv','lp','rp',
                    'low','open',NULL,NULL,NULL,'created'",
            [],
            conflict_row_from_sqlite,
        )
        .unwrap();
    assert_eq!(row.resolution, None);
    assert_eq!(row.resolved_by, None);
    assert_eq!(row.resolved_at, None);

    // A NULL in a required column is a mapping error, not a default.
    assert!(
        conn.query_row(
            "SELECT NULL,'ten','type','ent','term','lv','rv','lp','rp',
                    'low','open',NULL,NULL,NULL,'created'",
            [],
            conflict_row_from_sqlite,
        )
        .is_err()
    );
}

// ── Public SQLite surface: insert / list / resolve / detect ──────────────

fn sqlite_store() -> (std::sync::Arc<tokio::sync::Mutex<Connection>>, SyncStore) {
    let conn = std::sync::Arc::new(tokio::sync::Mutex::new(fresh()));
    let store = SyncStore::sqlite(conn.clone());
    (conn, store)
}

#[tokio::test]
async fn sqlite_insert_list_filters_order_and_resolve_refusals() {
    let (conn, store) = sqlite_store();
    for (id, severity) in [("old", "high"), ("mid", "low"), ("new", "high")] {
        store
            .insert_conflict(&conflict_row(id, "tenant-a", severity))
            .await
            .unwrap();
    }
    store
        .insert_conflict(&conflict_row("other", "tenant-b", "high"))
        .await
        .unwrap();
    {
        let db = conn.lock().await;
        for (id, created) in [
            ("old", "2026-01-01T00:00:00.000Z"),
            ("mid", "2026-01-02T00:00:00.000Z"),
            ("new", "2026-01-03T00:00:00.000Z"),
        ] {
            db.execute(
                "UPDATE sync_conflicts SET created_at = ?2 WHERE id = ?1",
                params![id, created],
            )
            .unwrap();
        }
        db.execute(
            "UPDATE sync_conflicts SET status = 'dismissed' WHERE id = 'mid'",
            [],
        )
        .unwrap();
    }

    let ids = |rows: Vec<SyncConflictRow>| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    // Newest first, tenant-scoped.
    assert_eq!(
        ids(store.list_conflicts("tenant-a", None, None).await.unwrap()),
        vec!["new", "mid", "old"]
    );
    assert_eq!(
        ids(store
            .list_conflicts("tenant-a", Some("open"), None)
            .await
            .unwrap()),
        vec!["new", "old"]
    );
    assert_eq!(
        ids(store
            .list_conflicts("tenant-a", None, Some("high"))
            .await
            .unwrap()),
        vec!["new", "old"]
    );
    assert_eq!(
        ids(store
            .list_conflicts("tenant-a", Some("dismissed"), Some("low"))
            .await
            .unwrap()),
        vec!["mid"],
        "both filters apply together"
    );
    assert!(
        store
            .list_conflicts("tenant-a", Some("open"), Some("low"))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        ids(store.list_conflicts("tenant-b", None, None).await.unwrap()),
        vec!["other"]
    );

    // Unknown id and an already-dismissed row both refuse to resolve.
    assert!(
        !store
            .resolve_conflict("tenant-a", "nope", "keep_local", "alice")
            .await
            .unwrap()
    );
    assert!(
        !store
            .resolve_conflict("tenant-a", "mid", "keep_local", "alice")
            .await
            .unwrap()
    );
    let mid = &store
        .list_conflicts("tenant-a", Some("dismissed"), None)
        .await
        .unwrap()[0];
    assert_eq!(mid.resolution, None, "a refused resolve writes no audit");
}

#[tokio::test]
async fn sqlite_detect_empty_page_and_single_item_identical_then_stale() {
    let (_conn, store) = sqlite_store();
    assert_eq!(
        store.detect_conflicts("tenant-a", &[]).await.unwrap(),
        Vec::<Option<Decision>>::new(),
        "an empty page decides nothing and touches nothing"
    );

    let first = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1}"#),
            r#"{"_terminal":"t1","amount_minor":100}"#,
        )
        .await
        .unwrap();
    assert_eq!(first, Some(Decision::Apply));

    // Same vector, different body: identical, and the stored body stands —
    // proven by the flag row a later concurrent push raises against it.
    let again = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1}"#),
            r#"{"_terminal":"t1","amount_minor":999}"#,
        )
        .await
        .unwrap();
    assert_eq!(again, Some(Decision::Identical));
    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty()
    );

    let flagged = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t2":1}"#),
            r#"{"_terminal":"t2","amount_minor":200}"#,
        )
        .await
        .unwrap();
    assert!(matches!(flagged, Some(Decision::Flag { .. })));
    let rows = store.list_conflicts("tenant-a", None, None).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0].local_payload.contains("100"),
        "the identical push must not have replaced the stored body: {}",
        rows[0].local_payload
    );

    // Now dominated by the merged vector: stale, no second row.
    let stale = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1}"#),
            r#"{"_terminal":"t1","amount_minor":100}"#,
        )
        .await
        .unwrap();
    assert_eq!(stale, Some(Decision::Stale));
    assert_eq!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn sqlite_public_surface_errors_when_tables_are_gone() {
    let (conn, store) = sqlite_store();
    {
        let db = conn.lock().await;
        db.execute_batch("DROP TABLE sync_conflicts; DROP TABLE sync_entity_vectors;")
            .unwrap();
    }
    assert!(
        store
            .insert_conflict(&conflict_row("x", "tenant-a", "high"))
            .await
            .is_err()
    );
    assert!(store.list_conflicts("tenant-a", None, None).await.is_err());
    assert!(
        store
            .resolve_conflict("tenant-a", "x", "keep_local", "alice")
            .await
            .is_err()
    );
    assert!(
        store
            .detect_conflict(
                "tenant-a",
                "gift_card.redeem",
                "gc-1",
                &vv(r#"{"t1":1}"#),
                "{}",
            )
            .await
            .is_err()
    );
    let v = vv(r#"{"t1":1}"#);
    let input = DetectionInput {
        entity_type: "gift_card.redeem",
        entity_id: "gc-1",
        vector: &v,
        payload: "{}",
    };
    assert!(store.detect_conflicts("tenant-a", &[input]).await.is_err());
}

// ── Postgres public surface: insert / list / resolve / detect ──────────
//
// The SQLite arms above prove the contract, but a PG deployment never
// executes them: `insert_conflict` / `list_conflicts` / `resolve_conflict`
// / single-item `detect_conflict` on `SyncStore::Postgres` — plus the
// `*_locked_pg` helpers and `conflict_row_from_pg` they drive — had no
// executed coverage at all (the batch form is exercised through
// `push_batch` in `sync_store_tests.rs`, these single-row seams are not).
// A PG-only divergence — a missing `oz.tenant_id` GUC making RLS hide
// every row, a filter bound to the wrong parameter, a resolve that
// overwrites a closed row's audit trail — would ship silently, and the
// failure mode is a review queue that looks permanently clean or a
// resolution record that lies.
//
// Each test runs in its own throwaway database (the established
// pattern), dropped afterwards. Skip pattern matches the crate: ignored
// without `pg-tests`, loud failure with it when Postgres is unreachable.

/// Create a throwaway database, apply the schema, and return
/// `(store, pool, db_name, admin_pool)`; the pool clone lets a test
/// arrange rows directly, and the admin pool stays on the base DB so
/// the caller can drop the throwaway. `None` = skip.
async fn pg_throwaway_store(
    prefix: &str,
) -> Option<(
    SyncStore,
    deadpool_postgres::Pool,
    String,
    deadpool_postgres::Pool,
)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Admin connection is raw (apply_schema = false): it only sweeps
    // stale throwaways and creates this one, so it must not re-apply
    // PG_INIT to the shared base DB.
    let admin_pool = match crate::db::DbPool::connect_postgres(&url, false, 4, false).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        Ok(_) => {
            eprintln!("PG conflicts test skipped: OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(not(feature = "pg-tests"))]
            return None;
        }
        Err(e) => {
            eprintln!("PG conflicts test skipped: {e}");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
            #[cfg(not(feature = "pg-tests"))]
            return None;
        }
    };
    let admin = admin_pool.get().await.expect("admin client");
    let db_name = format!(
        "{prefix}_{}_{}",
        std::process::id(),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    // Sweep stale throwaways a crashed run left behind: same prefix,
    // no live session, never this test's own database.
    let stale: Vec<String> = admin
        .query(
            "SELECT datname FROM pg_database \
             WHERE datname LIKE $1 \
               AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a \
                               WHERE a.datname = pg_database.datname)",
            &[&format!("{prefix}\\_%")],
        )
        .await
        .expect("stale database query")
        .iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|name| name != &db_name)
        .collect();
    for d in &stale {
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await
            .expect("drop stale test database");
    }
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG conflicts test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but CREATE DATABASE failed - see the skip message above");
        #[cfg(not(feature = "pg-tests"))]
        return None;
    }
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url.as_str(), None),
    };
    let (head, _old_db) = base
        .rsplit_once('/')
        .expect("URL must have a database path");
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 8, true).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG conflicts test skipped: {e}");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the throwaway is unreachable - see the skip message above");
            #[cfg(not(feature = "pg-tests"))]
            return None;
        }
    };
    let store = SyncStore::postgres(pool.clone());
    Some((store, pool, db_name, admin_pool))
}

async fn pg_drop_throwaway(
    store: SyncStore,
    pool: deadpool_postgres::Pool,
    db_name: &str,
    admin_pool: deadpool_postgres::Pool,
) {
    drop(store); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.expect("admin client");
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway conflicts database");
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_insert_list_filters_order_and_resolve_refusals() {
    let Some((store, pool, db_name, admin_pool)) = pg_throwaway_store("oz_conflicts_surface").await
    else {
        return;
    };
    for (id, severity) in [("old", "high"), ("mid", "low"), ("new", "high")] {
        store
            .insert_conflict(&conflict_row(id, "tenant-a", severity))
            .await
            .unwrap();
    }
    store
        .insert_conflict(&conflict_row("other", "tenant-b", "high"))
        .await
        .unwrap();
    // A duplicate id is a no-op, not an overwrite: the first row stands.
    store
        .insert_conflict(&conflict_row("new", "tenant-a", "low"))
        .await
        .unwrap();
    {
        let client = pool.get().await.unwrap();
        for (id, created) in [
            ("old", "2026-01-01T00:00:00.000Z"),
            ("mid", "2026-01-02T00:00:00.000Z"),
            ("new", "2026-01-03T00:00:00.000Z"),
        ] {
            client
                .execute(
                    "UPDATE sync_conflicts SET created_at = $2 WHERE id = $1",
                    &[&id, &created],
                )
                .await
                .unwrap();
        }
        client
            .execute(
                "UPDATE sync_conflicts SET status = 'dismissed' WHERE id = 'mid'",
                &[],
            )
            .await
            .unwrap();
    }

    let ids = |rows: Vec<SyncConflictRow>| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    // Newest first, tenant-scoped — and visible at all, which on PG
    // means the oz.tenant_id GUC was set before the SELECT (RLS would
    // otherwise hide every row and the queue would read clean).
    let all = store.list_conflicts("tenant-a", None, None).await.unwrap();
    assert_eq!(ids(all.clone()), vec!["new", "mid", "old"]);
    // The insert hardcodes status 'open' and writes no audit fields,
    // whatever the caller supplied; the duplicate insert changed nothing.
    let new = &all[0];
    assert_eq!(new.status, "open");
    assert_eq!(new.severity, "high", "duplicate id must not overwrite");
    assert_eq!(new.resolution, None);
    assert_eq!(new.resolved_by, None);
    assert_eq!(new.resolved_at, None);
    assert_eq!(new.entity_type, "type-new");
    assert_eq!(new.local_payload, "local-new");
    assert_eq!(new.remote_payload, "remote-new");
    assert_eq!(
        ids(store
            .list_conflicts("tenant-a", Some("open"), None)
            .await
            .unwrap()),
        vec!["new", "old"]
    );
    assert_eq!(
        ids(store
            .list_conflicts("tenant-a", None, Some("high"))
            .await
            .unwrap()),
        vec!["new", "old"]
    );
    assert_eq!(
        ids(store
            .list_conflicts("tenant-a", Some("dismissed"), Some("low"))
            .await
            .unwrap()),
        vec!["mid"],
        "both filters apply together"
    );
    assert!(
        store
            .list_conflicts("tenant-a", Some("open"), Some("low"))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        ids(store.list_conflicts("tenant-b", None, None).await.unwrap()),
        vec!["other"]
    );

    // Unknown id, another tenant's id, and an already-dismissed row all
    // refuse to resolve, and a refused resolve writes no audit fields.
    assert!(
        !store
            .resolve_conflict("tenant-a", "nope", "keep_local", "alice")
            .await
            .unwrap()
    );
    assert!(
        !store
            .resolve_conflict("tenant-b", "new", "keep_local", "mallory")
            .await
            .unwrap(),
        "tenant B must not resolve tenant A's conflict"
    );
    assert!(
        !store
            .resolve_conflict("tenant-a", "mid", "keep_local", "alice")
            .await
            .unwrap()
    );
    let mid = &store
        .list_conflicts("tenant-a", Some("dismissed"), None)
        .await
        .unwrap()[0];
    assert_eq!(mid.resolution, None, "a refused resolve writes no audit");

    // The owning tenant resolves an open row exactly once; the audit
    // trail records who decided, and a second resolve cannot overwrite it.
    assert!(
        store
            .resolve_conflict("tenant-a", "new", "keep_remote", "alice")
            .await
            .unwrap()
    );
    assert!(
        !store
            .resolve_conflict("tenant-a", "new", "keep_local", "bob")
            .await
            .unwrap(),
        "resolving twice must not overwrite the first decision"
    );
    let resolved = &store
        .list_conflicts("tenant-a", Some("resolved"), None)
        .await
        .unwrap()[0];
    assert_eq!(resolved.id, "new");
    assert_eq!(resolved.resolution.as_deref(), Some("keep_remote"));
    assert_eq!(resolved.resolved_by.as_deref(), Some("alice"));
    assert!(
        resolved
            .resolved_at
            .as_deref()
            .is_some_and(|t| !t.is_empty()),
        "resolved_at must be stamped"
    );

    pg_drop_throwaway(store, pool, &db_name, admin_pool).await;
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_detect_single_item_apply_identical_flag_stale_tenant_scoped() {
    let Some((store, pool, db_name, admin_pool)) = pg_throwaway_store("oz_conflicts_detect").await
    else {
        return;
    };
    let first = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1}"#),
            r#"{"_terminal":"t1","amount_minor":100}"#,
        )
        .await
        .unwrap();
    assert_eq!(first, Some(Decision::Apply));

    // The same entity under another tenant is a first push there, not a
    // comparison against tenant A's stored vector.
    let other_tenant = store
        .detect_conflict(
            "tenant-b",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t2":1}"#),
            r#"{"_terminal":"t2","amount_minor":200}"#,
        )
        .await
        .unwrap();
    assert_eq!(other_tenant, Some(Decision::Apply));

    // Same vector, different body: identical, and the stored body stands
    // — proven by the flag row a later concurrent push raises against it.
    let again = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1}"#),
            r#"{"_terminal":"t1","amount_minor":999}"#,
        )
        .await
        .unwrap();
    assert_eq!(again, Some(Decision::Identical));
    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty()
    );

    let flagged = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t2":1}"#),
            r#"{"_terminal":"t2","amount_minor":200}"#,
        )
        .await
        .unwrap();
    assert!(matches!(flagged, Some(Decision::Flag { .. })));
    let rows = store.list_conflicts("tenant-a", None, None).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "open");
    assert_eq!(rows[0].entity_type, "gift_card.redeem");
    assert_eq!(rows[0].entity_id, "gc-1");
    assert!(
        rows[0].local_payload.contains("100"),
        "the identical push must not have replaced the stored body: {}",
        rows[0].local_payload
    );
    assert!(
        rows[0].remote_payload.contains("200"),
        "the flag row must carry the incoming body: {}",
        rows[0].remote_payload
    );
    assert!(
        store
            .list_conflicts("tenant-b", None, None)
            .await
            .unwrap()
            .is_empty(),
        "tenant A's flag must not leak into tenant B's queue"
    );

    // Now dominated by the merged vector: stale, no second row.
    let stale = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1}"#),
            r#"{"_terminal":"t1","amount_minor":100}"#,
        )
        .await
        .unwrap();
    assert_eq!(stale, Some(Decision::Stale));
    assert_eq!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .len(),
        1
    );

    // A causally later push dominates the merged vector and applies
    // cleanly — the stored vector really advanced on PG.
    let later = store
        .detect_conflict(
            "tenant-a",
            "gift_card.redeem",
            "gc-1",
            &vv(r#"{"t1":1,"t2":2}"#),
            r#"{"_terminal":"t2","amount_minor":300}"#,
        )
        .await
        .unwrap();
    assert_eq!(later, Some(Decision::Apply));
    assert_eq!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .len(),
        1
    );

    pg_drop_throwaway(store, pool, &db_name, admin_pool).await;
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_public_surface_errors_when_tables_are_gone() {
    let Some((store, pool, db_name, admin_pool)) = pg_throwaway_store("oz_conflicts_errors").await
    else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute("DROP TABLE sync_conflicts; DROP TABLE sync_entity_vectors;")
            .await
            .unwrap();
    }
    // Every arm surfaces the failure as an error — never an empty list,
    // a false "unknown id", or a swallowed detection.
    assert!(
        store
            .insert_conflict(&conflict_row("x", "tenant-a", "high"))
            .await
            .is_err()
    );
    assert!(store.list_conflicts("tenant-a", None, None).await.is_err());
    assert!(
        store
            .resolve_conflict("tenant-a", "x", "keep_local", "alice")
            .await
            .is_err()
    );
    assert!(
        store
            .detect_conflict(
                "tenant-a",
                "gift_card.redeem",
                "gc-1",
                &vv(r#"{"t1":1}"#),
                "{}",
            )
            .await
            .is_err()
    );
    let v = vv(r#"{"t1":1}"#);
    let input = DetectionInput {
        entity_type: "gift_card.redeem",
        entity_id: "gc-1",
        vector: &v,
        payload: "{}",
    };
    assert!(store.detect_conflicts("tenant-a", &[input]).await.is_err());

    pg_drop_throwaway(store, pool, &db_name, admin_pool).await;
}
