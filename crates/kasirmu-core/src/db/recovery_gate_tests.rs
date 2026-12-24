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

/// The documented behavior survives: a file with NO `schema_migrations` table
/// is the oldest possible state (a pre-migration snapshot) and stays
/// restorable. Absence must not be turned into a refusal.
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
        CandidateVerdict::OlderButAcceptable,
        "a table-less candidate must stay the documented oldest state: {}",
        report.reason
    );
    assert!(report.verdict.is_restorable());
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
            "CREATE TABLE schema_migrations (id TEXT NOT NULL);
             INSERT INTO schema_migrations (id) VALUES ('20200101_seed');",
        )
        .unwrap();
    }

    let report = validate_candidate(&candidate);

    assert_eq!(report.verdict, CandidateVerdict::OlderButAcceptable);
    assert_eq!(report.candidate_schema.as_deref(), Some("20200101_seed"));
}
