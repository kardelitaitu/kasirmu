//! Sibling tests for the store-database opener.
//!
//! The opener is the one seam of AppState::new that touches no state: it opens
//! one path, retries past a stale -shm mapping, and turns the failing step into
//! the message an operator reads off the console when the till will not boot.

use super::*;

use std::os::unix::ffi::OsStrExt;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kasirmu-db-open-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

#[test]
fn the_shm_sidecar_path_is_the_full_file_name_plus_shm() {
    let p = shm_path_for(std::path::Path::new("/tmp/store-a.db"));
    assert_eq!(p, std::path::PathBuf::from("/tmp/store-a.db-shm"));

    // A name SQLite would otherwise read as a suffix must not collapse: the
    // sidecar is built on OsString so ".db" and "store.db.db" both survive.
    assert_eq!(
        shm_path_for(std::path::Path::new("/tmp/x.db.db")),
        std::path::PathBuf::from("/tmp/x.db.db-shm")
    );

    // Non-UTF-8 names are legal on Linux, and a to_str() collapse used to
    // delete an unrelated "-shm" in the directory.
    let raw = std::ffi::OsStr::from_bytes(b"/tmp/store-\xff.db");
    let p = shm_path_for(std::path::Path::new(raw));
    assert_eq!(p.as_os_str().as_bytes(), b"/tmp/store-\xff.db-shm");
}

#[test]
fn the_shm_sidecar_path_follows_a_symlinked_database_file() {
    // SQLite canonicalizes the database file it opens, so for a symlinked
    // store.db the -wal/-shm sidecars live beside the REAL file, not beside
    // the link. Deriving the cleanup path lexically deleted a nonexistent
    // (or unrelated) link-side "-shm" and never the stale sidecar, so the
    // CANTOPEN recovery could not recover a symlinked database at all.
    let dir = scratch("symlink");
    let real_dir = dir.join("real");
    let link_dir = dir.join("link");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::fs::create_dir_all(&link_dir).unwrap();
    let real = real_dir.join("store.db");
    std::fs::write(&real, b"").unwrap();
    let link = link_dir.join("store.db");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    assert_eq!(
        shm_path_for(&link),
        std::fs::canonicalize(&real_dir)
            .unwrap()
            .join("store.db-shm"),
        "cleanup must target the sidecar SQLite actually creates"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_healthy_database_opens_and_reopens_in_wal() {
    let dir = scratch("healthy");
    let path = dir.join("store.db");

    let conn = open_store_connection(&path).expect("a fresh path opens");
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .expect("journal_mode reads back");
    assert_eq!(mode.to_lowercase(), "wal");
    let fk: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1, "foreign keys are enabled on every open");
    drop(conn);

    // The second open sees a WAL header and must SKIP the journal-mode
    // transition rather than repeat it.
    let again = open_store_connection(&path).expect("an existing WAL database reopens");
    let mode: String = again
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    drop(again);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_path_that_is_a_directory_fails_after_the_whole_retry_budget() {
    let dir = scratch("dirpath");
    // Opening a DIRECTORY is SQLITE_CANTOPEN, the one recoverable code, so the
    // opener spends all 8 attempts deleting a sidecar that cannot exist and
    // then reports the step it failed at.
    let err = open_store_connection(&dir).expect_err("a directory is not a database");
    let text = format!("{err:?}");
    assert!(text.contains("after 8 attempts"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_blocked_wal_sidecar_is_reported_as_not_writable_by_this_process() {
    let dir = scratch("unwritable");
    let path = dir.join("store.db");
    // Create a WAL database first, so the journal-mode transition is skipped on
    // the next open and the write-lock probe is the first statement that needs
    // to create the -wal sidecar - the one that fails when the directory is
    // read-only. That failure keeps SQLite's CANTOPEN code, which is why the
    // opener spends its full retry budget and then reports the WRITABILITY step
    // with the operator-facing wording.
    drop(open_store_connection(&path).expect("create the database first"));
    // Block the -wal sidecar by occupying its path with a DIRECTORY: SQLite
    // cannot map it and reports CANTOPEN from the write-lock probe, which is
    // the recoverable code the retry loop exists for.
    std::fs::create_dir_all(dir.join("store.db-wal")).unwrap();

    let err = open_store_connection(&path).expect_err("no sidecar can be created here");
    let text = format!("{err:?}");
    let _ = std::fs::remove_dir_all(dir.join("store.db-wal"));
    let _ = std::fs::remove_file(dir.join("store.db-shm"));

    assert!(
        text.contains("not writable by this process"),
        "the operator-facing wording names both causes: {text}"
    );
    assert!(text.contains("another kasir.mu instance"), "{text}");
    assert!(text.contains("8 attempts"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_corrupt_file_fails_immediately_without_spending_the_retry_budget() {
    let dir = scratch("corrupt");
    let path = dir.join("store.db");
    std::fs::write(&path, b"this is not a sqlite database").unwrap();

    let err = open_store_connection(&path).expect_err("a corrupt file is not recoverable");
    let text = format!("{err:?}");
    // NOTADATABASE is not CANTOPEN, so the opener must return on the first
    // attempt: retrying a corrupt file eight times would only slow the boot.
    assert!(
        !text.contains("8 attempts"),
        "no retry budget for a corrupt file: {text}"
    );
    assert!(
        text.contains("enabling WAL") || text.contains("taking the write lock"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
