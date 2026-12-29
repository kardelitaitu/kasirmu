//! The restore gate's schema-level read: an ABSENT `schema_migrations` table
//! and an UNREADABLE one must not collapse into the same verdict.
//!
//! `applied_migration_ids` reads the candidate's applied migration ids, and
//! the whole point of `validate_candidate` is to refuse a candidate this build
//! cannot run. If a row's `id` cannot decode as TEXT, the gate must refuse the
//! candidate — not read it as "no migrations applied", the oldest state, which
//! is restorable and would put an unjudged file over the live database.
use super::*;

/// A scratch directory removed when the guard drops.
struct Scratch(kasirmu_test_support::ScratchDir);

impl Scratch {
    fn new(label: &str) -> Self {
        // The GUARD is stored, not just its path. Holding only the path while
        // the guard lived in this function meant the guard dropped on return,
        // deleted the directory, and left every later `Connection::open` inside
        // it failing with "unable to open database file" (SQLite CannotOpen,
        // extended code 14). Storing the guard keeps the directory alive for the
        // test and removes it on drop, so this struct needs no `Drop` of its own.
        Self(kasirmu_test_support::ScratchDir::new(&format!(
            "oz_restore_gate_{label}"
        )))
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
}

/// A valid SQLite file whose `schema_migrations.id` holds a BLOB, so
/// `row.get::<_, String>(0)` fails on every row.
///
/// The file passes `PRAGMA integrity_check` — this is not a corrupt page
/// structure, it is a value the gate cannot judge.
fn candidate_with_unreadable_migration(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (id BLOB NOT NULL);
         INSERT INTO schema_migrations (id) VALUES (x'deadbeef');",
    )
    .unwrap();
}

/// A candidate the gate cannot read must be refused, never treated as the
/// oldest restorable state.
///
/// `applied_migration_ids` read the ids with `rows.filter_map(Result::ok)`, so
/// an undecodable row was dropped. With every row dropped the set was empty,
/// `newest_dated_id` returned `None`, and the verdict fell into the
/// `(None, _)` arm — `OlderButAcceptable`, i.e. RESTORABLE. A newer candidate
/// whose ids cannot be read could therefore be written over the live database,
/// which is exactly the boot-brick path the gate exists to close.
#[test]
fn validate_candidate_refuses_a_candidate_whose_migration_rows_cannot_be_read() {
    let s = Scratch::new("unreadable_migrations");
    let candidate = s.join("candidate.db");
    candidate_with_unreadable_migration(&candidate);

    let report = validate_candidate(&candidate);

    // RED before the fix: OlderButAcceptable, so `is_restorable()` was true.
    // GREEN after: the read failure refuses the candidate.
    assert!(
        !report.verdict.is_restorable(),
        "an unreadable schema_migrations must not be restorable, got {:?}: {}",
        report.verdict,
        report.reason
    );
    assert_eq!(report.verdict, CandidateVerdict::Corrupt);
}

/// Wave 2 supersedes the old pin: a file with only an unrelated table and
/// no core store tables is not a store snapshot, whatever its migration
/// state, and is refused. (A genuine oldest-state backup still carries
/// `settings`/`users` from the init migration.)
#[test]
fn validate_candidate_treats_a_missing_migration_table_as_the_oldest_state() {
    let s = Scratch::new("no_migrations_table");
    let candidate = s.join("candidate.db");
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch("CREATE TABLE unrelated (id INTEGER);")
            .unwrap();
    }

    let report = validate_candidate(&candidate);

    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "a candidate without core store tables must be refused: {}",
        report.reason
    );
    assert!(!report.verdict.is_restorable());
}

/// RESTORE-EMPTY-CANDIDATE-01: a zero-byte file opens as an empty SQLite
/// database and passes `PRAGMA integrity_check`, so it used to fall into the
/// "no applied migrations — the oldest state" arm and replace the live store,
/// which the forward runner then rebuilt as an empty, freshly migrated
/// database (measured: a seeded store lost every sale and exited 0). An empty
/// file is not a snapshot of any store.
#[test]
fn validate_candidate_refuses_a_zero_byte_candidate() {
    let s = Scratch::new("zero_byte");
    let candidate = s.join("empty.db");
    std::fs::write(&candidate, b"").unwrap();

    let report = validate_candidate(&candidate);

    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(!report.verdict.is_restorable());
    assert!(
        report.reason.contains("no tables"),
        "the reason must name the real defect: {}",
        report.reason
    );
}

/// A SQLite file whose only tables are SQLite's own (e.g. an empty database
/// created by `Connection::open` and closed without a schema) is the same
/// zero-user-table shape and must be refused too — `sqlite_master`'s
/// `sqlite_sequence` or `sqlite_stat1` must not make an empty file look like
/// a store snapshot.
#[test]
fn validate_candidate_refuses_a_candidate_with_only_sqlite_internal_tables() {
    let s = Scratch::new("internal_only");
    let candidate = s.join("internal.db");
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY AUTOINCREMENT); DROP TABLE t;")
            .unwrap();
    }

    let report = validate_candidate(&candidate);

    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(!report.verdict.is_restorable());
}

/// A well-formed candidate still resolves to its newest date-shaped id, so the
/// hardening does not break the ordinary read.
#[test]
fn validate_candidate_still_reads_a_well_formed_migration_table() {
    let s = Scratch::new("well_formed");
    let candidate = s.join("candidate.db");
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT '');
             CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT NOT NULL, pin_hash TEXT NOT NULL, role_id TEXT NOT NULL);
             CREATE TABLE schema_migrations (id TEXT NOT NULL);
             INSERT INTO schema_migrations (id) VALUES ('20200101_seed');",
        )
        .unwrap();
    }

    let report = validate_candidate(&candidate);

    assert_eq!(report.verdict, CandidateVerdict::OlderButAcceptable);
    assert_eq!(report.candidate_schema.as_deref(), Some("20200101_seed"));
}

/// A migrated candidate carrying the core tables a real backup has.
fn candidate_with_core_tables(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT \"\");
         CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT NOT NULL, pin_hash TEXT NOT NULL, role_id TEXT NOT NULL);
         CREATE TABLE schema_migrations (id TEXT NOT NULL);
         INSERT INTO schema_migrations (id) VALUES ('20200101_seed');",
    )
    .unwrap();
}

/// Wave 2 restore integrity: a planted trigger in a candidate must refuse it.
/// Triggers run on the live database after promotion with no operator action,
/// so an unexpected one is code execution smuggled in a backup file.
#[test]
fn validate_candidate_refuses_a_candidate_with_an_unexpected_trigger() {
    let s = Scratch::new("planted_trigger");
    let candidate = s.join("candidate.db");
    candidate_with_core_tables(&candidate);
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER planted AFTER INSERT ON users BEGIN
               UPDATE settings SET value = 'pwned' WHERE key = 'store.name';
             END;",
        )
        .unwrap();
    }
    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(report.reason.contains("planted"), "{}", report.reason);
}

/// Wave 2: an unexpected view likewise refuses (no migration creates views).
#[test]
fn validate_candidate_refuses_a_candidate_with_an_unexpected_view() {
    let s = Scratch::new("planted_view");
    let candidate = s.join("candidate.db");
    candidate_with_core_tables(&candidate);
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch("CREATE VIEW planted_view AS SELECT id FROM users;")
            .unwrap();
    }
    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(report.reason.contains("planted_view"), "{}", report.reason);
}

/// Wave 2: a SQLite file without the store core tables is not a store backup,
/// however clean its integrity and however old its schema claim.
#[test]
fn validate_candidate_refuses_a_candidate_missing_core_tables() {
    let s = Scratch::new("missing_core");
    let candidate = s.join("candidate.db");
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch("CREATE TABLE unrelated (id INTEGER);")
            .unwrap();
    }
    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(report.reason.contains("settings"), "{}", report.reason);
}

/// The audit admits the shape a real backup has, allowlisted trigger included.
#[test]
fn validate_candidate_admits_core_tables_with_an_allowlisted_trigger() {
    let s = Scratch::new("core_ok");
    let candidate = s.join("candidate.db");
    candidate_with_core_tables(&candidate);
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch(
            "CREATE TABLE audit_log (id INTEGER);
             CREATE TRIGGER audit_log_immutable_delete BEFORE DELETE ON audit_log
             BEGIN SELECT RAISE(ABORT, 'immutable'); END;",
        )
        .unwrap();
    }
    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::OlderButAcceptable,
        "{}",
        report.reason
    );
}

/// The trigger allowlist must judge the trigger, not just its name: reusing
/// an allowlisted name on a different table with a writing body is the same
/// planted-schema smuggle as an unexpected name, and every genuine trigger
/// is a single `SELECT RAISE(ABORT, ...)` guard on its own table.
#[test]
fn validate_candidate_refuses_allowlisted_name_with_planted_body() {
    for (label, ddl) in [
        (
            "allowlisted_name_wrong_table",
            "CREATE TRIGGER audit_log_immutable_delete AFTER INSERT ON users BEGIN
               UPDATE users SET pin_hash = 'planted' WHERE id = NEW.id;
             END;",
        ),
        (
            "allowlisted_name_writing_body",
            "CREATE TABLE audit_log (id INTEGER);
             CREATE TRIGGER audit_log_immutable_delete AFTER INSERT ON audit_log BEGIN
               UPDATE users SET pin_hash = 'planted';
             END;",
        ),
        (
            "allowlisted_name_raise_plus_write",
            "CREATE TABLE audit_log (id INTEGER);
             CREATE TRIGGER audit_log_immutable_delete BEFORE DELETE ON audit_log BEGIN
               SELECT RAISE(ABORT, 'immutable');
               UPDATE users SET pin_hash = 'planted';
             END;",
        ),
    ] {
        let s = Scratch::new(label);
        let candidate = s.join("candidate.db");
        candidate_with_core_tables(&candidate);
        Connection::open(&candidate)
            .unwrap()
            .execute_batch(ddl)
            .unwrap();
        let report = validate_candidate(&candidate);
        assert_eq!(
            report.verdict,
            CandidateVerdict::Corrupt,
            "{label}: {}",
            report.reason
        );
        assert!(
            report.reason.contains("audit_log_immutable_delete"),
            "{label}: {}",
            report.reason
        );
    }
}

// ── Candidate shapes the gate must refuse before touching anything ──

/// A core-tables candidate whose migration ids cannot decode. The older
/// unreadable-migration case above carries NO core tables, so the schema
/// audit refuses it before `applied_migration_ids` runs; this shape reaches
/// the id read itself and must still refuse rather than read as oldest.
fn candidate_core_tables_plus(path: &Path, extra: &str) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT, pin_hash TEXT, role_id TEXT);",
    )
    .unwrap();
    conn.execute_batch(extra).unwrap();
}

#[test]
fn validate_candidate_refuses_undecodable_migration_ids_behind_core_tables() {
    let s = Scratch::new("blob_ids_core");
    let candidate = s.join("candidate.db");
    candidate_core_tables_plus(
        &candidate,
        "CREATE TABLE schema_migrations (id BLOB NOT NULL);
         INSERT INTO schema_migrations (id) VALUES (x'deadbeef');",
    );

    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(
        report.reason.contains("schema_migrations"),
        "the reason must name what could not be read: {}",
        report.reason
    );
    assert!(!report.verdict.is_restorable());
}

#[test]
fn validate_candidate_refuses_a_missing_core_column() {
    let s = Scratch::new("missing_column");
    let candidate = s.join("candidate.db");
    let conn = Connection::open(&candidate).unwrap();
    conn.execute_batch(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT, role_id TEXT);",
    )
    .unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(
        report.reason.contains("pin_hash"),
        "the reason must name the missing column: {}",
        report.reason
    );
}

#[test]
fn validate_candidate_refuses_a_missing_path_and_a_directory() {
    let s = Scratch::new("not_a_file");
    for path in [s.join("absent.db"), s.join(".")] {
        let report = validate_candidate(&path);
        assert_eq!(
            report.verdict,
            CandidateVerdict::Corrupt,
            "{}: {}",
            path.display(),
            report.reason
        );
        assert_eq!(report.candidate_schema, None);
        // The refusal converts to a field-named validation error, not Ok.
        let err = report.into_result(&path).unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "restore candidate",
                    ..
                }
            ),
            "expected a restore-candidate validation error, got {err:?}"
        );
    }
}

#[test]
fn validate_candidate_treats_only_non_date_migration_ids_as_oldest() {
    let s = Scratch::new("non_date_ids");
    let candidate = s.join("candidate.db");
    candidate_core_tables_plus(
        &candidate,
        "CREATE TABLE schema_migrations (id TEXT NOT NULL);
         INSERT INTO schema_migrations (id) VALUES ('init'), ('seed-roles');",
    );

    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::OlderButAcceptable,
        "{}",
        report.reason
    );
    assert_eq!(report.candidate_schema, None);
    assert!(report.build_schema.is_some());
}

#[test]
fn candidate_sha256_pins_content_and_refuses_a_missing_file() {
    let s = Scratch::new("sha256");
    let candidate = s.join("candidate.db");
    std::fs::write(&candidate, b"abc").unwrap();
    // The well-known SHA-256 of "abc": the pin must be of the file's bytes,
    // not of its path or metadata.
    assert_eq!(
        candidate_sha256(&candidate).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert!(candidate_sha256(&s.join("absent.db")).is_err());
}

/// The genuine oldest state: core store tables present, but no
/// `schema_migrations` table at all (a pre-migration snapshot). That is
/// restorable — the forward runner brings it up to date — and must not
/// be confused with the no-core-tables refusal above.
#[test]
fn validate_candidate_admits_core_tables_without_a_migration_table() {
    let s = Scratch::new("core_no_migrations");
    let candidate = s.join("candidate.db");
    {
        let conn = Connection::open(&candidate).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT '');
             CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT NOT NULL, pin_hash TEXT NOT NULL, role_id TEXT NOT NULL);",
        )
        .unwrap();
    }

    let report = validate_candidate(&candidate);

    assert_eq!(
        report.verdict,
        CandidateVerdict::OlderButAcceptable,
        "{}",
        report.reason
    );
    assert!(report.verdict.is_restorable());
    assert_eq!(
        report.candidate_schema, None,
        "no migration table means no candidate schema to report"
    );
}

/// Parser bound: a sparse candidate past the size cap is refused from its
/// metadata alone, before SQLite opens or integrity-checks gigabytes.
#[test]
fn validate_candidate_refuses_a_sparse_oversize_candidate_from_metadata() {
    let s = Scratch::new("oversize_sparse");
    let candidate = s.join("huge.db");
    let file = std::fs::File::create(&candidate).unwrap();
    file.set_len(2 * 1024 * 1024 * 1024 + 1).unwrap();
    drop(file);
    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(
        report.reason.contains("exceeds the maximum candidate size"),
        "refusal must name the size cap, got: {}",
        report.reason
    );
}

/// Parser bound: an unbounded schema_migrations table must not be collected
/// whole into memory; past the row cap the candidate is refused.
#[test]
fn validate_candidate_refuses_too_many_migration_rows() {
    let s = Scratch::new("many_migrations");
    let candidate = s.join("candidate.db");
    {
        let mut conn = Connection::open(&candidate).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT, value TEXT);
             CREATE TABLE users (id TEXT, username TEXT, pin_hash TEXT, role_id TEXT);
             CREATE TABLE schema_migrations (id TEXT);",
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare("INSERT INTO schema_migrations (id) VALUES (?1)")
                .unwrap();
            for i in 0..5000 {
                stmt.execute([format!("20200101_m{i}")]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let report = validate_candidate(&candidate);
    assert_eq!(
        report.verdict,
        CandidateVerdict::Corrupt,
        "{}",
        report.reason
    );
    assert!(
        report.reason.contains("migration"),
        "refusal must name the migration rows: {}",
        report.reason
    );
}
