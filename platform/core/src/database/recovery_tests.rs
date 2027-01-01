//! Restore-candidate and rollback tests for the extracted recovery
//! machinery.
//!
//! The kasirmu-core shim suites drive full restores against the
//! real registry; these cases pin the arms a happy restore never
//! reaches — the rollback that only runs after a failed swap, the
//! collection bounds on an untrusted candidate, and the degraded
//! snapshot of a live file SQLite cannot read — because those are
//! exactly the paths an operator depends on when a restore has
//! already gone wrong.

use super::*;

const REGISTRY: &[Migration] = &[Migration {
    id: "20260101_baseline",
    sql: "",
}];
const REQUIRED: &[(&str, &[&str])] = &[("store", &["id"])];

fn policy() -> CandidatePolicy<'static> {
    CandidatePolicy {
        registry: REGISTRY,
        allowed_triggers: &[],
        required_tables: REQUIRED,
    }
}

/// A candidate file carrying the required table plus whatever
/// extra schema `extra` creates.
fn candidate(dir: &Path, extra: &str) -> PathBuf {
    let path = dir.join("candidate.db");
    let conn = Connection::open(&path).expect("create candidate");
    conn.execute_batch(&format!(
        "CREATE TABLE store (id INTEGER PRIMARY KEY); {extra}"
    ))
    .expect("candidate schema");
    drop(conn);
    path
}

#[test]
fn a_candidate_with_more_migration_rows_than_the_bound_is_corrupt() {
    // The schema_migrations collection is read from an untrusted
    // file, so it is bounded: a candidate claiming thousands of
    // applied migrations is not a backup this build can judge.
    let dir = kasirmu_test_support::tempdir();
    let mut extra = String::from("CREATE TABLE schema_migrations (id TEXT);");
    for i in 0..=MAX_CANDIDATE_MIGRATION_ROWS {
        extra.push_str(&format!("INSERT INTO schema_migrations VALUES ('m{i}');"));
    }
    let path = candidate(dir.path(), &extra);

    let report = validate_candidate(&path, &policy());
    assert_eq!(report.verdict, CandidateVerdict::Corrupt);
    assert!(
        report.reason.contains("schema_migrations"),
        "the refusal must name the bound it hit: {}",
        report.reason
    );
}

#[test]
fn a_candidate_with_more_schema_objects_than_the_bound_is_corrupt() {
    // Same bound, schema side: genuine backups carry at most the
    // allowlisted triggers and no views, so a candidate carrying
    // over a thousand trigger/view rows is planted schema, refused
    // before the audit collects it whole.
    let dir = kasirmu_test_support::tempdir();
    let mut extra = String::default();
    for i in 0..=MAX_CANDIDATE_SCHEMA_OBJECTS {
        extra.push_str(&format!("CREATE VIEW v{i} AS SELECT id FROM store;"));
    }
    let path = candidate(dir.path(), &extra);

    let report = validate_candidate(&path, &policy());
    assert_eq!(report.verdict, CandidateVerdict::Corrupt);
    assert!(
        report.reason.contains("triggers/views"),
        "the refusal must name the bound it hit: {}",
        report.reason
    );
}

#[test]
fn a_registry_without_dated_ids_cannot_call_a_candidate_newer() {
    // With no date-shaped id in this build's registry there is
    // nothing to compare against, so a dated candidate is
    // acceptable rather than refused on a comparison that cannot
    // be made.
    let dir = kasirmu_test_support::tempdir();
    let path = candidate(
        dir.path(),
        "CREATE TABLE schema_migrations (id TEXT); \
         INSERT INTO schema_migrations VALUES ('20260101_baseline');",
    );
    let undated: &[Migration] = &[Migration {
        id: "baseline",
        sql: "",
    }];
    let policy = CandidatePolicy {
        registry: undated,
        allowed_triggers: &[],
        required_tables: REQUIRED,
    };

    let report = validate_candidate(&path, &policy);
    assert_eq!(report.verdict, CandidateVerdict::Acceptable);
    assert!(
        report.reason.contains("no date-shaped"),
        "the reason must say why no comparison was made: {}",
        report.reason
    );
}

#[test]
fn hashing_a_directory_is_a_typed_error_not_a_panic() {
    // The prepare/boot TOCTOU pin hashes whatever path it is
    // handed; a directory must refuse as a typed error naming the
    // candidate, never hash as empty or panic.
    let dir = kasirmu_test_support::tempdir();
    let err = candidate_sha256(dir.path()).expect_err("a directory cannot be hashed");
    assert!(
        err.to_string().contains("candidate"),
        "the error must name the candidate: {err}"
    );
}

#[test]
fn a_live_file_sqlite_cannot_read_is_snapshotted_byte_for_byte() {
    // The corrupt database is usually WHY someone is restoring:
    // refusing to snapshot it would strand them, so the snapshot
    // degrades to preserving its exact bytes as the rollback
    // source.
    let dir = kasirmu_test_support::tempdir();
    let live = dir.path().join("live.db");
    let snapshot = dir.path().join("live.db.pre-restore.db");
    std::fs::write(&live, b"this is not a sqlite database").expect("write live");

    snapshot_live_database(&live, &snapshot).expect("degraded snapshot must succeed");
    assert_eq!(
        std::fs::read(&snapshot).expect("read snapshot"),
        b"this is not a sqlite database",
        "the snapshot must preserve the unreadable bytes exactly"
    );
}

#[test]
fn copying_a_missing_live_file_byte_for_byte_names_the_failure() {
    let dir = kasirmu_test_support::tempdir();
    let err = copy_bytes(&dir.path().join("absent.db"), &dir.path().join("out.db"))
        .expect_err("a missing source cannot be copied");
    assert!(
        err.to_string().contains("byte for byte"),
        "the error must say which copy failed: {err}"
    );
}

#[test]
fn rollback_without_a_live_database_restores_absence() {
    // The swap failed and there was no live database before it:
    // rollback removes the partially-written file and its
    // sidecars, and a second rollback over the now-absent path is
    // still a success, not an error.
    let dir = kasirmu_test_support::tempdir();
    let db = dir.path().join("live.db");
    std::fs::write(&db, b"partial").expect("write partial");
    std::fs::write(sidecar_path(&db, "-wal"), b"wal").expect("write wal");

    rollback_restore(&dir.path().join("snapshot.db"), &db, false)
        .expect("rollback to absence must succeed");
    assert!(!db.exists(), "the partial database must be removed");
    assert!(
        !sidecar_path(&db, "-wal").exists(),
        "its sidecars must go with it"
    );
    rollback_restore(&dir.path().join("snapshot.db"), &db, false)
        .expect("rollback over an absent path must stay a success");
}

#[test]
fn rollback_puts_the_snapshot_back_over_the_live_path() {
    let dir = kasirmu_test_support::tempdir();
    let db = dir.path().join("live.db");
    let snapshot = dir.path().join("live.db.pre-restore.db");
    std::fs::write(&db, b"failed candidate").expect("write live");
    std::fs::write(&snapshot, b"original store").expect("write snapshot");
    std::fs::write(sidecar_path(&db, "-shm"), b"shm").expect("write shm");

    rollback_restore(&snapshot, &db, true).expect("rollback must succeed");
    assert_eq!(
        std::fs::read(&db).expect("read restored"),
        b"original store",
        "the snapshot bytes must be back at the live path"
    );
    assert!(
        !sidecar_path(&db, "-shm").exists(),
        "the failed candidate's sidecars must not pair with the restored file"
    );
}

#[test]
fn rollback_with_a_missing_snapshot_says_it_could_not_put_it_back() {
    // MSL-25: a failed rollback must be loud and name the snapshot,
    // because restoring it by hand is the operator's next step.
    let dir = kasirmu_test_support::tempdir();
    let db = dir.path().join("live.db");
    std::fs::write(&db, b"failed candidate").expect("write live");

    let err = rollback_restore(&dir.path().join("absent.db"), &db, true)
        .expect_err("a missing snapshot cannot be put back");
    assert!(
        err.contains("could NOT be put back"),
        "the failure must be explicit: {err}"
    );
    assert_eq!(
        std::fs::read(&db).expect("read live"),
        b"failed candidate",
        "a failed rollback must not truncate the live path"
    );
}

#[test]
fn rollback_rename_failure_is_reported_not_swallowed() {
    // The live path is a non-empty directory, so the staged
    // snapshot cannot be renamed over it; that failure is the
    // rollback's verdict, not a success.
    let dir = kasirmu_test_support::tempdir();
    let db = dir.path().join("live.db");
    std::fs::create_dir(&db).expect("create live dir");
    std::fs::write(db.join("occupant"), b"x").expect("occupy live dir");
    let snapshot = dir.path().join("snapshot.db");
    std::fs::write(&snapshot, b"original store").expect("write snapshot");

    let err =
        rollback_restore(&snapshot, &db, true).expect_err("renaming over a directory must fail");
    assert!(
        err.contains("could NOT be put back"),
        "the failure must be explicit: {err}"
    );
}

#[test]
fn a_sidecar_that_cannot_be_removed_aborts_the_restore_before_the_swap() {
    // A sidecar path that is a directory cannot be removed; the
    // restore must abort with the live database untouched rather
    // than swap the candidate in beside a hot sidecar that would
    // resurrect pre-restore data on the next open.
    let dir = kasirmu_test_support::tempdir();
    let candidate = candidate(
        dir.path(),
        "CREATE TABLE schema_migrations (id TEXT); \
         INSERT INTO schema_migrations VALUES ('20260101_baseline');",
    );
    let live = dir.path().join("live.db");
    {
        let conn = Connection::open(&live).expect("create live");
        conn.execute_batch(
            "CREATE TABLE store (id INTEGER PRIMARY KEY); INSERT INTO store VALUES (7);",
        )
        .expect("live schema");
    }
    let live_before = std::fs::read(&live).expect("read live");
    std::fs::create_dir(sidecar_path(&live, "-shm")).expect("plant shm directory");

    let err = restore_from(&candidate, &live, &policy())
        .expect_err("an unremovable sidecar must abort the restore");
    assert!(
        err.to_string().contains("sidecar"),
        "the error must name the sidecar: {err}"
    );
    assert_eq!(
        std::fs::read(&live).expect("read live after"),
        live_before,
        "the live database must be untouched when the restore aborts"
    );
}
