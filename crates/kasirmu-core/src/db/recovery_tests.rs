//! Backup durability tests for `db/mod.rs` (checklist C8, decision D5).
//!
//! The backup path is the only recovery artefact a merchant has, so the
//! invariants under test are the ones that decide whether a failed backup can
//! cost them their data:
//!
//! * a successful backup promotes an integrity-clean snapshot and keeps the
//!   previous one as generation 1 (`<db>.backup.1.db`);
//! * a copy that fails leaves the pre-existing destination BYTE-IDENTICAL and
//!   drops no temporary file;
//! * four backups leave exactly [`BACKUP_GENERATIONS`] generations, the newest
//!   at the destination;
//! * a destination that exists and is not a file is a typed error (the RUST-03
//!   semantics `tests/backup_restore_integration.rs` pins).
//!
//! Wired from `mod.rs` as `#[cfg(test)] #[path = "recovery_tests.rs"] mod recovery_tests;`
//! — not `mod tests`, which `mod_tests.rs` already occupies.

use super::*;
use crate::migrations;
use rusqlite::Connection;
use std::path::Path;

const MARKER: &str = "recovery.marker";

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

/// A scratch directory removed when the returned guard drops, so a failed
/// assertion cannot leave fixtures behind for the next run.
struct Scratch(kasirmu_test_support::ScratchDir);

impl Scratch {
    fn new(label: &str) -> Self {
        // The GUARD is stored, not just its path. Holding only the path while
        // the guard lived in this function meant the guard dropped on return,
        // deleted the directory, and left every later `Connection::open` inside
        // it failing with "unable to open database file" (SQLite CannotOpen,
        // extended code 14). The guard keeps the directory alive for the test
        // and removes it on drop, so this struct needs no `Drop` of its own.
        Self(kasirmu_test_support::ScratchDir::new(&format!(
            "oz_recovery_{label}"
        )))
    }

    fn join(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join(name)
    }

    fn entries(&self) -> Vec<String> {
        std::fs::read_dir(self.0.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }
}

/// Open a snapshot, assert it passes `PRAGMA integrity_check`, and return the
/// marker value it carries.
fn verified_marker(path: &Path) -> String {
    let conn = Connection::open(path).unwrap();
    let s = store(&conn);
    s.check_integrity()
        .unwrap_or_else(|e| panic!("snapshot {} is not integrity-clean: {e}", path.display()));
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [MARKER], |r| {
        r.get::<_, String>(0)
    })
    .unwrap_or_else(|e| {
        panic!(
            "snapshot {} ({} bytes) carries no marker: {e}",
            path.display(),
            std::fs::metadata(path).map_or(0, |m| m.len())
        )
    })
}

fn bytes(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

/* ── promotion + rotation ───────────────────────────────────────── */

#[test]
fn recovery_successful_backup_verifies_and_keeps_previous_generation() {
    let scratch = Scratch::new("promote");
    let destination = scratch.join("store.backup.db");
    let conn = migrations::fresh_db();
    let s = store(&conn);

    s.set_setting(MARKER, "first").unwrap();
    s.backup(&destination.to_string_lossy()).unwrap();
    assert_eq!(verified_marker(&destination), "first");
    assert!(
        !scratch.join("store.backup.1.db").exists(),
        "the first backup has no previous generation to rotate"
    );

    // Second backup over the same destination: the snapshot must be promoted
    // and the first one must survive as generation 1, still readable.
    s.set_setting(MARKER, "second").unwrap();
    s.backup(&destination.to_string_lossy()).unwrap();

    assert_eq!(verified_marker(&destination), "second");
    let previous = scratch.join("store.backup.1.db");
    assert!(previous.exists(), "the previous snapshot must be kept");
    assert_eq!(
        verified_marker(&previous),
        "first",
        "generation 1 must be the snapshot replaced by this backup"
    );

    // No temporary file survives a successful backup.
    let leftovers: Vec<String> = scratch
        .entries()
        .into_iter()
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );
}

#[test]
fn recovery_four_backups_keep_exactly_three_generations() {
    let scratch = Scratch::new("generations");
    let destination = scratch.join("store.backup.db");
    let conn = migrations::fresh_db();
    let s = store(&conn);

    for round in 0..4 {
        s.set_setting(MARKER, &format!("round-{round}")).unwrap();
        s.backup(&destination.to_string_lossy()).unwrap();
    }

    assert_eq!(verified_marker(&destination), "round-3");
    assert_eq!(
        verified_marker(&scratch.join("store.backup.1.db")),
        "round-2"
    );
    assert_eq!(
        verified_marker(&scratch.join("store.backup.2.db")),
        "round-1"
    );
    assert_eq!(
        BACKUP_GENERATIONS, 3,
        "three generations is the contract this test pins"
    );
    assert!(
        !scratch.join("store.backup.3.db").exists(),
        "the fourth backup must drop the oldest generation, not accumulate"
    );
}

/* ── failure never destroys the previous snapshot ───────────────── */

#[test]
fn recovery_failed_copy_leaves_destination_byte_identical() {
    let scratch = Scratch::new("copy-failure");
    let destination = scratch.join("store.backup.db");

    // A good first backup, plus one generation, so both are at risk if the
    // failing path rotates or truncates the destination.
    let conn = migrations::fresh_db();
    let s = store(&conn);
    s.set_setting(MARKER, "first").unwrap();
    s.backup(&destination.to_string_lossy()).unwrap();
    s.set_setting(MARKER, "second").unwrap();
    s.backup(&destination.to_string_lossy()).unwrap();

    let before = bytes(&destination);
    let before_gen1 = bytes(&scratch.join("store.backup.1.db"));

    // A source that is not a SQLite database fails inside the copy step —
    // the deterministic stand-in for a full disk or a crash mid-copy, and
    // platform-independent, unlike a read-only directory on Windows.
    let bogus = scratch.join("not-a-database.db");
    std::fs::write(&bogus, b"not a sqlite database, deliberately").unwrap();
    let bogus_conn = Connection::open(&bogus).unwrap();
    let result = store(&bogus_conn).backup(&destination.to_string_lossy());

    assert!(
        result.is_err(),
        "backing up a non-database source must fail"
    );
    assert_eq!(
        bytes(&destination),
        before,
        "a failed backup must leave the destination byte-identical"
    );
    assert_eq!(
        bytes(&scratch.join("store.backup.1.db")),
        before_gen1,
        "a failed backup must not rotate the older generation"
    );
    assert_eq!(verified_marker(&destination), "second");
    let leftovers: Vec<String> = scratch
        .entries()
        .into_iter()
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );
}

#[test]
fn recovery_directory_destination_is_a_typed_error() {
    // RUST-03, kept by the destination guard: a destination that exists and is
    // not a file must error rather than be silently replaced.
    let scratch = Scratch::new("dir-target");
    let destination = scratch.join("store.backup.db");
    std::fs::create_dir_all(&destination).unwrap();

    let conn = migrations::fresh_db();
    let err = store(&conn)
        .backup(&destination.to_string_lossy())
        .expect_err("a directory destination must fail");
    let msg = err.to_string();
    assert!(
        msg.contains("not a file"),
        "the error must name the real cause: {msg}"
    );
    assert!(destination.is_dir(), "the directory must be left alone");
}

/* ── backup onto its own source ─────────────────────────────────── */

/// A file-backed, fully migrated database that a test can open a Store on.
fn file_store_db(scratch: &Scratch, name: &str) -> (std::path::PathBuf, Connection) {
    let db_path = scratch.join(name);
    let mut conn = Connection::open(&db_path).unwrap();
    migrations::run(&mut conn).unwrap();
    (db_path, conn)
}

#[test]
fn recovery_backup_refuses_the_live_database_as_its_destination() {
    let scratch = Scratch::new("self-target");
    let (db_path, conn) = file_store_db(&scratch, "live.db");
    let s = store(&conn);
    s.set_setting(MARKER, "only-copy").unwrap();

    let err = s
        .backup(&db_path.to_string_lossy())
        .expect_err("a backup onto the live database must be refused");
    let msg = err.to_string();
    assert!(
        msg.contains("same") || msg.contains("live database"),
        "the refusal must name the real cause: {msg}"
    );
    assert_eq!(
        verified_marker(&db_path),
        "only-copy",
        "the live database must still hold its rows after the refusal"
    );
    assert!(
        !scratch.join("live.1.db").exists(),
        "a refused backup must not rotate the live database out from under its connection"
    );
    let leftovers: Vec<String> = scratch
        .entries()
        .into_iter()
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );
}

#[test]
fn recovery_backup_refuses_a_relative_alias_of_the_live_database() {
    let scratch = Scratch::new("self-target-alias");
    let (db_path, conn) = file_store_db(&scratch, "live.db");
    let s = store(&conn);
    s.set_setting(MARKER, "only-copy").unwrap();

    // The same file reached through a different spelling must be refused too:
    // a textual comparison of the two strings alone would let `./live.db`
    // through and rotate the live file anyway.
    let alias = db_path
        .parent()
        .unwrap()
        .join(".")
        .join(db_path.file_name().unwrap());
    let err = s
        .backup(&alias.to_string_lossy())
        .expect_err("an alias of the live database is the live database");
    let msg = err.to_string();
    assert!(
        msg.contains("same") || msg.contains("live database"),
        "the refusal must name the real cause: {msg}"
    );
    assert_eq!(verified_marker(&db_path), "only-copy");
    assert!(!scratch.join("live.1.db").exists());
}

/// A live store's `-wal` / `-shm` sidecars belong to the source too: `backup`
/// onto `live.db-wal` renamed its snapshot straight over the live WAL and
/// reported success (`backup complete`), replacing the sidecar with a full
/// SQLite file while the connection was still open on the store. The guard
/// must recognise the sidecar paths as the live database.
#[test]
fn recovery_backup_refuses_a_sidecar_of_the_live_database_as_its_destination() {
    let scratch = Scratch::new("self-sidecar");
    let (db_path, conn) = file_store_db(&scratch, "live.db");
    let s = store(&conn);
    s.set_setting(MARKER, "only-copy").unwrap();
    // Materialise the WAL sidecar so there is a live file at the refused path.
    conn.execute_batch("PRAGMA journal_mode = WAL;").unwrap();
    s.set_setting(MARKER, "only-copy").unwrap();
    let wal = scratch.join("live.db-wal");
    if !wal.exists() {
        std::fs::write(&wal, b"hot wal frames").unwrap();
    }
    let before = bytes(&wal);

    for sidecar in ["live.db-wal", "live.db-shm"] {
        let path = scratch.join(sidecar);
        let err = s
            .backup(&path.to_string_lossy())
            .expect_err("a backup onto the live database's sidecar must be refused");
        let msg = err.to_string();
        assert!(
            msg.contains("same") || msg.contains("live database"),
            "the refusal must name the real cause: {msg}"
        );
    }
    assert_eq!(
        bytes(&wal),
        before,
        "the live WAL sidecar must be untouched after the refusal"
    );
    assert_eq!(verified_marker(&db_path), "only-copy");
    assert!(
        !scratch.join("live.1.db-wal").exists(),
        "a refused backup must not rotate the live sidecar"
    );
}
