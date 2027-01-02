//! Tests for the boot-time restore consumer (`recovery.rs`).
//!
//! Wired from `recovery.rs` as `#[cfg(test)] #[path = "recovery_tests.rs"] mod tests;`.
//!
//! Everything here drives [`consume_pending_restore`](crate::recovery::consume_pending_restore) through its two parameters — a live
//! database path and (derived from it) the request path — so no Tauri app, window or
//! `AppState` is involved. The candidate databases are real migrated files built by
//! `kasirmu_core::migrations::fresh_db`'s sibling, `migrations::run`.

use super::*;
use kasirmu_core::{Store, migrations};
use rusqlite::Connection;
use tempfile::TempDir;

/// A scratch directory removed when the guard drops.
fn scratch(label: &str) -> TempDir {
    tempfile::Builder::new()
        .prefix(&format!("kasirmu_restore_{label}_"))
        .tempdir()
        .expect("create scratch dir")
}

/// A migrated, on-disk database carrying `store_name`.
fn migrated_db(path: &Path, store_name: &str) {
    let mut conn = Connection::open(path).expect("open database");
    migrations::run(&mut conn).expect("run migrations");
    Store::new(&conn)
        .set_store_name(store_name)
        .expect("set store name");
}

/// The store name a database carries.
fn store_name(path: &Path) -> Option<String> {
    let conn = Connection::open(path).expect("open database");
    Store::new(&conn).get_store_name().expect("read store name")
}

/// Store name for the request pin; empty when the candidate cannot carry
/// one (corrupt/missing fixtures), mirroring a writer that read no name.
fn candidate_store_name_for_request(candidate: &Path) -> String {
    rusqlite::Connection::open_with_flags(candidate, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()
        .and_then(|conn| Store::new(&conn).get_store_name().ok().flatten())
        .unwrap_or_default()
}

/// Write the request file the bridge's `restore_prepare` writes.
fn write_request(db_path: &Path, candidate: &Path) {
    let request = serde_json::json!({
        "candidate_path": candidate.display().to_string(),
        "requested_at": "2026-01-01T00:00:00.000Z",
        "verdict": "Acceptable",
        "candidate_schema": null,
        "confirmed_store_name": candidate_store_name_for_request(candidate),
        "candidate_sha256": kasirmu_core::db::candidate_sha256(candidate).unwrap_or_default(),
    });
    std::fs::write(
        request_path_for(db_path),
        serde_json::to_vec_pretty(&request).expect("encode request"),
    )
    .expect("write request");
}

/// C8 / S6: the request the BRIDGE writes is the request the SHELL consumes.
///
/// This is the connection the review actually asked for. The bridge side has its
/// own test that a request file appears and names the backup; the shell side has
/// tests that a HAND-WRITTEN request is consumed. Neither proves the two halves
/// fit, and a suffix or field-name drift between them would leave both green while
/// the updater's safety net stayed decorative.
///
/// So this drives the real writer and then the real boot consumer over its output.
#[tokio::test]
async fn a_bridge_written_request_is_consumed_by_the_boot_path() {
    let dir = scratch("bridge_request");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    // The pre-update backup, at the path `create_backup` actually writes:
    // `default_backup_path` swaps the EXTENSION, so `kasir.db` -> `kasir.backup.db`
    // (not `kasir.db.backup.db`, which is the naming the generations elsewhere use).
    let candidate = db.with_extension("backup.db");
    migrated_db(&candidate, "Backup Store");

    kasirmu_bridge::data::queue_pre_update_restore_candidate(&db)
        .await
        .expect("the bridge must queue the backup it just validated");

    // The boot path now finds and promotes it, with no hand-written file involved.
    let outcome = consume_pending_restore(&db);
    match outcome {
        Outcome::Restored {
            candidate: restored,
            ..
        } => assert_eq!(restored, candidate),
        other => panic!("the bridge-written request must be consumable, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Backup Store"),
        "the pre-update backup is now the live database"
    );
}

/// A boot with no request file is the ordinary boot.
#[test]
fn nothing_pending_when_no_request_file_exists() {
    let dir = scratch("nothing");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");

    assert_eq!(consume_pending_restore(&db), Outcome::NothingPending);
    assert_eq!(store_name(&db).as_deref(), Some("Live Store"));
}

/// The happy path: a valid request is consumed, the candidate is promoted, the request is
/// archived and the pre-restore snapshot is left beside the database.
#[test]
fn consumes_a_request_and_restores_the_candidate() {
    let dir = scratch("consume");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);

    let outcome = consume_pending_restore(&db);

    match outcome {
        Outcome::Restored {
            candidate: restored,
            snapshot,
        } => {
            assert_eq!(restored, candidate);
            assert_eq!(snapshot, pre_restore_snapshot_path(&db));
        }
        other => panic!("expected Restored, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
    assert_eq!(
        store_name(&pre_restore_snapshot_path(&db)).as_deref(),
        Some("Live Store"),
        "the pre-restore snapshot must hold the database that was replaced"
    );
    assert!(
        !request_path_for(&db).is_file(),
        "the consumed request must not be left in place for the next boot"
    );
    assert!(
        BootLock::acquire(&db).is_ok(),
        "a completed restore releases the boot lock"
    );
    assert!(
        lock_path_for(&db).exists(),
        "the lock file stays on disk; only the OS lock is released"
    );
}

/// A candidate that no longer validates is never promoted, and the request stays put so an
/// operator can see why.
#[test]
fn refuses_a_corrupt_candidate_and_leaves_the_request() {
    let dir = scratch("corrupt");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    std::fs::write(&candidate, b"this is not a sqlite database at all").expect("write candidate");
    write_request(&db, &candidate);

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("Corrupt"),
            "the refusal must name the verdict, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Live Store"),
        "a refused restore must not touch the live database"
    );
    assert!(
        request_path_for(&db).is_file(),
        "a refusal leaves the request in place for the operator"
    );
    assert!(
        BootLock::acquire(&db).is_ok(),
        "a refused claim is released so the next boot retries"
    );
}

/// A request naming a missing candidate is refused, not a panic.
#[test]
fn refuses_a_candidate_that_is_gone() {
    let dir = scratch("gone");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    write_request(&db, &dir.path().join("never-existed.db"));

    assert!(matches!(
        consume_pending_restore(&db),
        Outcome::Refused { .. }
    ));
    assert_eq!(store_name(&db).as_deref(), Some("Live Store"));
}

/// An unparseable request is refused and left alone.
#[test]
fn refuses_an_unreadable_request() {
    let dir = scratch("unreadable");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    std::fs::write(request_path_for(&db), b"{ not json").expect("write request");

    assert!(matches!(
        consume_pending_restore(&db),
        Outcome::Refused { .. }
    ));
    assert!(request_path_for(&db).is_file());
}

/// A relative candidate path is refused: the request file is untrusted input, and a
/// relative path would resolve against whatever working directory the app was started in.
#[test]
fn refuses_a_relative_candidate_path() {
    let dir = scratch("relative");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    let request = serde_json::json!({ "candidate_path": "kasir.db.backup.db" });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec(&request).expect("encode request"),
    )
    .expect("write request");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("relative"),
            "the refusal must say why, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Live Store"));
}

/// A second boot cannot claim a request the first already holds.
#[test]
fn refuses_a_double_boot_holding_the_lock() {
    let dir = scratch("double");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);
    // Hold a real OS lock: a leftover lock FILE with no live holder is not a
    // claim any more (see the stale-file test below).
    let holder = try_lock_exclusive(&lock_path_for(&db)).expect("first boot holds the lock");

    assert_eq!(consume_pending_restore(&db), Outcome::AlreadyClaimed);
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Live Store"),
        "the losing boot must not swap the database"
    );
    assert!(request_path_for(&db).is_file());

    drop(holder); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(
        matches!(consume_pending_restore(&db), Outcome::Restored { .. }),
        "once the holder releases, the pending request is consumed"
    );
}

/// A lock file left behind by a crashed boot holds no lock, so it cannot wedge
/// the pending request forever.
#[test]
fn a_leftover_lock_file_from_a_crashed_boot_does_not_block() {
    let dir = scratch("stale_lock");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);
    std::fs::write(lock_path_for(&db), b"left by a crashed boot").expect("write stale lock");

    assert!(
        matches!(consume_pending_restore(&db), Outcome::Restored { .. }),
        "a leftover lock file must not be read as a held lock"
    );
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
}

/// Consuming the same request twice is not a second restore.
#[test]
fn a_consumed_request_is_not_consumed_again() {
    let dir = scratch("twice");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);

    assert!(matches!(
        consume_pending_restore(&db),
        Outcome::Restored { .. }
    ));
    assert_eq!(consume_pending_restore(&db), Outcome::NothingPending);
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
}

/// Wave 2 TOCTOU: swapping the candidate file between prepare and boot must
/// refuse promotion — the operator confirmed a specific database, not
/// whatever later lands at its path.
#[test]
fn a_candidate_swapped_after_prepare_is_refused_at_boot() {
    let dir = scratch("swapped_candidate");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);

    // The swap: a different, perfectly valid store database at the same path.
    let replacement = dir.path().join("replacement.db");
    migrated_db(&replacement, "Attacker Store");
    std::fs::copy(&replacement, &candidate).expect("swap candidate bytes");

    let outcome = consume_pending_restore(&db);
    assert!(
        matches!(outcome, Outcome::Refused { .. }),
        "a swapped candidate must be refused, got {outcome:?}"
    );
    assert_eq!(store_name(&db).as_deref(), Some("Live Store"));
}

/// Parser bound: the restore-request JSON is read with a 64 KiB cap, so a
/// padded request file cannot make the boot path buffer it whole.
#[test]
fn an_oversize_restore_request_is_refused_before_parsing() {
    let dir = scratch("oversize_request");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("candidate.db");
    let request = serde_json::json!({
        "candidate_path": candidate.display().to_string(),
        "pad": "x".repeat(128 * 1024),
    });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec(&request).expect("encode request"),
    )
    .expect("write request");
    let err = read_request(&request_path_for(&db)).expect_err("an oversize request must refuse");
    assert!(
        err.contains("exceeds the maximum restore-request size"),
        "got: {err}"
    );
}

/// An unpinned request must never promote even a perfectly valid candidate:
/// without the prepare-time hash there is no proof this file is the database
/// the operator confirmed, so an older-build request refuses and the live
/// database (and the request, for the operator to read) stay untouched.
#[test]
fn refuses_a_valid_candidate_when_the_request_carries_no_hash_pin() {
    let dir = scratch("unpinned");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    // Everything the writer emits except the pin itself: the store name even
    // matches, so only the missing hash can refuse this restore.
    let request = serde_json::json!({
        "candidate_path": candidate.display().to_string(),
        "confirmed_store_name": "Backup Store",
    });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec(&request).expect("encode request"),
    )
    .expect("write request");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("no candidate hash pin"),
            "the refusal must name the missing pin, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Live Store"),
        "an unpinned candidate must not replace the live database"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays for the operator to read"
    );
}

/// The hash pin proves the candidate is byte-identical to the file prepared,
/// but the confirmed store name is the operator-facing identity check: a
/// request whose confirmed name names a different store than the candidate
/// carries must refuse, even when the hash matches exactly, so another
/// store's backup is never promoted over the live database.
#[test]
fn refuses_a_candidate_whose_store_name_differs_from_the_confirmed_name() {
    let dir = scratch("name_mismatch");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    // Hash pin is correct for this exact candidate; only the confirmed
    // store name disagrees with the name the candidate carries.
    let request = serde_json::json!({
        "candidate_path": candidate.display().to_string(),
        "confirmed_store_name": "Other Store",
        "candidate_sha256": kasirmu_core::db::candidate_sha256(&candidate)
            .expect("hash candidate"),
    });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec(&request).expect("encode request"),
    )
    .expect("write request");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("no longer carries the confirmed store name"),
            "the refusal must name the store-name mismatch, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Live Store"),
        "a name-mismatched candidate must not replace the live database"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays for the operator to read"
    );
}

/// A candidate path containing `..` is refused even when it resolves to a
/// perfectly valid backup whose hash pin and confirmed store name both
/// match: the request file is untrusted input, and a traversing path must
/// never be followed out of the database directory to promote whatever
/// file it lands on. The traversal here resolves back to the real
/// candidate, so only the `..` guard can refuse this restore.
#[test]
fn refuses_a_candidate_path_containing_parent_dir() {
    let dir = scratch("parent_dir");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    // The intermediate directory must exist so the traversing path would
    // genuinely resolve to the candidate if the guard were removed.
    std::fs::create_dir(dir.path().join("sub")).expect("create intermediate dir");
    let traversing = dir.path().join("sub").join("..").join("kasir.backup.db");
    let request = serde_json::json!({
        "candidate_path": traversing.display().to_string(),
        "confirmed_store_name": "Backup Store",
        "candidate_sha256": kasirmu_core::db::candidate_sha256(&candidate)
            .expect("hash candidate"),
    });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec(&request).expect("encode request"),
    )
    .expect("write request");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains(".."),
            "the refusal must name the traversal, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Live Store"),
        "a traversing candidate path must not replace the live database"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays for the operator to read"
    );
}

/// The single-consumer lock lives beside the database with the
/// .restore-boot.lock suffix. When that path cannot be locked at all (here: a
/// directory occupies it), the boot path must REFUSE and leave the request for
/// the operator - promoting a database while another boot might be mid-restore
/// is exactly what the lock prevents.
#[test]
fn an_unusable_boot_lock_refuses_the_restore_instead_of_promoting() {
    let dir = scratch("unusable_lock");
    let live = dir.path().join("kasir.db");
    let candidate = dir.path().join("candidate.db");
    migrated_db(&live, "Live Store");
    migrated_db(&candidate, "Restored Store");
    write_request(&live, &candidate);

    // A directory where the lock file belongs makes the exclusive lock fail
    // with Unusable rather than Held.
    std::fs::create_dir_all(lock_path_for(&live)).expect("occupy the lock path");

    match consume_pending_restore(&live) {
        Outcome::Refused { reason } => {
            assert!(
                reason.to_lowercase().contains("lock"),
                "the refusal names the lock: {reason}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }

    // Neither side moved: the live database keeps its name and the request is
    // still on disk for a later boot.
    assert_eq!(store_name(&live).as_deref(), Some("Live Store"));
    assert!(
        request_path_for(&live).exists(),
        "the request is not consumed"
    );
}
/// A request larger than the parser's budget is refused before it is parsed: the file is
/// untrusted input, so an oversized one must never be read into memory at all.
#[test]
fn refuses_an_oversized_request() {
    let dir = scratch("oversized");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    // Valid JSON naming a scratch-dir candidate, then padding past
    // MAX_RESTORE_REQUEST_BYTES (64 KiB): refused on size before parsing.
    let request = serde_json::json!({
        "candidate_path": dir.path().join("x.db").display().to_string(),
    });
    let mut body = serde_json::to_vec(&request).expect("encode request");
    body.resize(64 * 1024 + 1, b' ');
    std::fs::write(request_path_for(&db), &body).expect("write request");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("exceeds the maximum restore-request size"),
            "the refusal must name the size budget, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Live Store"));
    assert!(
        request_path_for(&db).is_file(),
        "the request is left for inspection"
    );
}

/// An absolute path carrying a parent-dir segment is refused: it would leave the database
/// directory even though it starts with '/'.
#[test]
fn refuses_a_parent_dir_candidate_path() {
    let dir = scratch("parentdir");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    let escaping = dir.path().join("..").join("elsewhere.db");
    let request = serde_json::json!({ "candidate_path": escaping.display().to_string() });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec(&request).expect("encode request"),
    )
    .expect("write request");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("'..'"),
            "the refusal must name the parent-dir segment, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Live Store"));
}

/// The suffix helpers append to the file NAME, and a path with no file name (the root)
/// still yields a usable path instead of panicking on unwrap.
#[test]
fn with_suffix_appends_to_the_file_name_and_survives_a_parentless_path() {
    assert_eq!(
        with_suffix(Path::new("kasir.db"), ".restore-request.json"),
        PathBuf::from("kasir.db.restore-request.json")
    );
    assert_eq!(
        with_suffix(Path::new("/data/kasir.db"), ".restore-boot.lock"),
        PathBuf::from("/data/kasir.db.restore-boot.lock")
    );
    // '/' has no file name; the fallback is the empty name, never a panic.
    assert_eq!(
        with_suffix(Path::new("/"), ".lock"),
        PathBuf::from("/.lock")
    );
}

/// Every archived request beside `db`: the `.done` file and any
/// uniquely-named siblings a later consumption archived beside it.
fn archived_requests(db: &Path) -> Vec<PathBuf> {
    let mut archived: Vec<PathBuf> = std::fs::read_dir(db.parent().expect("db has a parent"))
        .expect("list the database directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name().is_some_and(|name| {
                name.to_string_lossy()
                    .contains(".restore-request.json.done")
            })
        })
        .collect();
    archived.sort();
    archived
}

/// When the plain `.done` path cannot take the request (a directory
/// sits there), the request is archived under a unique sibling name
/// instead of being deleted: the operator's record of what was
/// consumed survives, and no later boot can replay it.
#[test]
fn a_blocked_archive_path_archives_under_a_unique_name_instead_of_deleting() {
    let dir = scratch("archive_fallback");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);

    let request = request_path_for(&db);
    let archive_target = with_suffix(&request, ".done");
    std::fs::create_dir(&archive_target).expect("occupy the archive path with a directory");

    match consume_pending_restore(&db) {
        Outcome::Restored {
            candidate: restored,
            ..
        } => assert_eq!(restored, candidate),
        other => panic!("expected Restored, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
    assert!(
        !request.exists(),
        "the consumed request must not be left for the next boot to replay"
    );
    assert!(
        archive_target.is_dir(),
        "the directory that blocked the rename is untouched"
    );
    let archived = archived_requests(&db);
    assert_eq!(
        archived.len(),
        2,
        "the blocking directory plus one archived request file: {archived:?}"
    );
    assert!(
        archived.iter().any(|path| path.is_file()),
        "the request is preserved as an archived file, never deleted: {archived:?}"
    );
}

/// A second restore in the install's lifetime must not clobber the
/// first restore's archived request: the plain `.done` name is taken,
/// so the second consumption archives beside it. Overwriting would
/// destroy the only record of the first restore.
#[test]
fn a_second_restore_preserves_the_first_archived_request() {
    let dir = scratch("archive_second");
    let db = dir.path().join("kasir.db");
    let first = dir.path().join("first.backup.db");
    let second = dir.path().join("second.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&first, "First Backup");
    migrated_db(&second, "Second Backup");

    write_request(&db, &first);
    match consume_pending_restore(&db) {
        Outcome::Restored { .. } => {}
        other => panic!("expected the first restore, got {other:?}"),
    }
    let after_first = archived_requests(&db);
    assert_eq!(
        after_first.len(),
        1,
        "one archived request: {after_first:?}"
    );
    let first_record = std::fs::read(&after_first[0]).expect("read the first archived request");

    write_request(&db, &second);
    match consume_pending_restore(&db) {
        Outcome::Restored { .. } => {}
        other => panic!("expected the second restore, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Second Backup"));
    let after_second = archived_requests(&db);
    assert_eq!(
        after_second.len(),
        2,
        "both archived requests survive: {after_second:?}"
    );
    assert!(
        after_second
            .iter()
            .any(|path| std::fs::read(path).is_ok_and(|bytes| bytes == first_record)),
        "the first archived request is byte-identical, never overwritten"
    );
}

/// If the request cannot be moved aside at all, the restore must
/// refuse BEFORE the swap. Archiving after the swap and failing
/// there leaves the request pending, and the next boot replays the
/// same restore over whatever the store wrote since -- the replay
/// is not idempotent once the restored database has been opened,
/// and it clobbers the pre-restore snapshot with the replayed
/// state. Refusing first keeps the live database byte-identical
/// and the request retryable once the directory is writable again.
#[cfg(unix)]
#[test]
fn an_unarchivable_request_refuses_before_the_swap_and_stays_retryable() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("blocked_move");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);
    // The boot lock file must already exist and stay writable, so
    // the claim succeeds and only the archive rename is impossible.
    std::fs::write(lock_path_for(&db), b"").expect("pre-create the boot lock file");
    let live_before = std::fs::read(&db).expect("read live database");

    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555))
        .expect("make the database directory read-only");
    let outcome = consume_pending_restore(&db);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
        .expect("restore directory permissions");

    match outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("could not archive"),
            "the refusal must name the failed archive, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(
        std::fs::read(&db).expect("read live database"),
        live_before,
        "no swap may happen when the request cannot be archived"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays in place for the operator"
    );

    // Retryable: once the directory is writable the same request
    // restores normally, exactly once.
    match consume_pending_restore(&db) {
        Outcome::Restored { .. } => {}
        other => panic!("expected the retried restore, got {other:?}"),
    }
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
    assert_eq!(consume_pending_restore(&db), Outcome::NothingPending);
}

/// A store name may legitimately carry surrounding whitespace: setting one
/// rejects only an all-whitespace name and stores the rest verbatim, and the
/// pre-update queue writer copies the candidate name into
/// `confirmed_store_name` exactly as stored. The boot path must therefore
/// compare the confirmed name exactly as written; trimming only the
/// confirmed side makes it disagree with the name the candidate carries, so
/// a valid queued restore refuses at every boot and never promotes.
#[test]
fn restores_a_candidate_whose_store_name_has_surrounding_whitespace() {
    let dir = scratch("padded_store_name");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.db.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, " Backup Store ");
    write_request(&db, &candidate);

    match consume_pending_restore(&db) {
        Outcome::Restored {
            candidate: restored,
            ..
        } => assert_eq!(restored, candidate),
        other => panic!("expected Restored, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some(" Backup Store "),
        "the promoted database keeps its store name exactly as stored"
    );
}

/// A request naming the live database itself as the candidate passes the
/// hash pin and validation (it IS a valid database), so only
/// `restore_from`'s same-file refusal stops the boot path from
/// snapshotting the live database, deleting its WAL sidecars and renaming
/// a copy of itself over itself. That refusal must surface as `Refused`
/// with the request left in place — never archived as consumed, which
/// would report a restore that never happened and destroy the operator's
/// record of why.
#[test]
fn refuses_a_request_naming_the_live_database_as_its_own_candidate() {
    let dir = scratch("self_restore");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    write_request(&db, &db);

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("same file"),
            "the refusal must name the same-file candidate, got: {reason}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(
        store_name(&db).as_deref(),
        Some("Live Store"),
        "the live database is untouched"
    );
    assert!(
        request_path_for(&db).is_file(),
        "a refused request stays for the operator to read, never archived"
    );
    assert!(
        !with_suffix(&request_path_for(&db), ".done").exists(),
        "nothing was consumed, so nothing may be archived as done"
    );
}

/// The hash pin binds only the candidate's main file, but validation,
/// the store-name check and the staged copy all read through a `-wal`
/// sidecar. A wal that appears (or changes) after prepare therefore
/// changes the database that gets promoted while the pin still passes:
/// the operator confirmed one database and boot promotes another. A
/// candidate carrying an uncheckpointed wal must refuse until it is
/// checkpointed into the pinned file and the restore re-prepared.
#[test]
fn refuses_a_candidate_carrying_an_unpinned_wal_sidecar() {
    let dir = scratch("wal_sidecar");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);
    let live_before = std::fs::read(&db).expect("read live database");

    // Post-prepare change that lives only in the wal: the main file the
    // pin hashes is untouched, and the store name still matches.
    let wal_conn = Connection::open(&candidate).expect("open candidate");
    wal_conn
        .execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; \
             INSERT INTO settings (key, value) VALUES ('restore.wal_probe', 'unconfirmed');",
        )
        .expect("write uncheckpointed wal frame");
    let wal = with_suffix(&candidate, "-wal");
    assert!(
        std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0) > 0,
        "fixture must carry a non-empty wal sidecar"
    );

    let outcome = consume_pending_restore(&db);
    drop(wal_conn); // skipcq: RS-E1011 -- Connection is not Copy; early drop closes the wal writer

    match outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("-wal"),
            "refusal must name the wal sidecar, got: {reason}"
        ),
        other => panic!("expected Refused for an unpinned wal, got {other:?}"),
    }
    assert_eq!(
        std::fs::read(&db).expect("read live database"),
        live_before,
        "the live database must be byte-identical after the refusal"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays in place for the operator"
    );
}

/// A request that exists but cannot be opened is refused with the read error,
/// not parsed: the file is untrusted input and a permission failure must not be
/// mistaken for "nothing pending".
#[test]
fn refuses_a_request_it_cannot_open() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("request-unopenable");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    let candidate = dir.path().join("candidate.db");
    migrated_db(&candidate, "Live Store");
    write_request(&db, &candidate);

    let path = request_path_for(&db);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
        .expect("make the request unreadable");
    let outcome = consume_pending_restore(&db);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
        .expect("restore permissions");
    match outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("reading the restore request"),
            "the read failure must be named: {reason}"
        ),
        other => panic!("an unopenable request must be refused: {other:?}"),
    }
    assert!(path.is_file(), "the request is left for the operator");
}

/// A candidate the validator cannot open read-only is refused with that reason,
/// so a locked-away file is not silently promoted or silently ignored.
#[test]
fn refuses_a_candidate_it_cannot_open_read_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("candidate-unopenable");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    let candidate = dir.path().join("candidate.db");
    migrated_db(&candidate, "Live Store");
    write_request(&db, &candidate);

    std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o000))
        .expect("make the candidate unreadable");
    let outcome = consume_pending_restore(&db);
    std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o644))
        .expect("restore permissions");
    match outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("cannot open candidate"),
            "the open failure must be named: {reason}"
        ),
        other => panic!("an unopenable candidate must be refused: {other:?}"),
    }
}

/// The wal pin check must follow a symlinked candidate to the real
/// file: SQLite puts `-wal` beside the real database, so deriving the
/// sidecar lexically from the link name looks in the wrong directory
/// and a post-prepare wal beside the target promotes unconfirmed
/// content while the main-file hash pin still passes.
#[cfg(unix)]
#[test]
fn refuses_a_symlinked_candidate_carrying_an_unpinned_wal_sidecar() {
    let dir = scratch("wal_symlink");
    let db = dir.path().join("kasir.db");
    let real_dir = dir.path().join("real");
    std::fs::create_dir_all(&real_dir).unwrap();
    let candidate = real_dir.join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    let link = dir.path().join("candidate-link.db");
    std::os::unix::fs::symlink(&candidate, &link).unwrap();
    write_request(&db, &link);
    let live_before = std::fs::read(&db).expect("read live database");

    let wal_conn = Connection::open(&candidate).expect("open candidate");
    wal_conn
        .execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; \
             INSERT INTO settings (key, value) VALUES ('restore.wal_probe', 'unconfirmed');",
        )
        .expect("write uncheckpointed wal frame");
    assert!(
        std::fs::metadata(with_suffix(&candidate, "-wal"))
            .map(|m| m.len())
            .unwrap_or(0)
            > 0,
        "fixture must carry a non-empty wal beside the real candidate"
    );
    assert!(
        !with_suffix(&link, "-wal").exists(),
        "fixture must have no wal beside the link itself"
    );

    let outcome = consume_pending_restore(&db);
    drop(wal_conn);

    match outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("-wal"),
            "refusal must name the wal sidecar, got: {reason}"
        ),
        other => panic!("expected Refused for an unpinned wal, got {other:?}"),
    }
    assert_eq!(
        std::fs::read(&db).expect("read live database"),
        live_before,
        "the live database must be byte-identical after the refusal"
    );
}

/// The pin check hashes the candidate before `validate_candidate` ever
/// sees it, and hashing opens the path: a request naming a FIFO (or a
/// device such as `/dev/zero`) would block that open/read forever and
/// wedge the boot, breaking this module's invariant that a failed
/// recovery never becomes a failure to start. A candidate that is not
/// a regular file must refuse before anything opens it.
#[cfg(unix)]
#[test]
fn refuses_a_candidate_that_is_not_a_regular_file() {
    let dir = scratch("fifo_candidate");
    let db = dir.path().join("kasir.db");
    migrated_db(&db, "Live Store");
    let candidate = dir.path().join("candidate.db");
    let status = std::process::Command::new("mkfifo")
        .arg(&candidate)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "fixture must create a FIFO candidate");
    // Hand-written request: the usual helper hashes the candidate,
    // which is exactly the open that must never happen here.
    let request = serde_json::json!({
        "candidate_path": candidate.display().to_string(),
        "confirmed_store_name": "",
        "candidate_sha256": "0".repeat(64),
    });
    std::fs::write(
        request_path_for(&db),
        serde_json::to_vec_pretty(&request).expect("encode request"),
    )
    .expect("write request");
    let live_before = std::fs::read(&db).expect("read live database");

    match consume_pending_restore(&db) {
        Outcome::Refused { reason } => assert!(
            reason.contains("not a regular file"),
            "refusal must name the non-regular candidate, got: {reason}"
        ),
        other => panic!("expected Refused for a FIFO candidate, got {other:?}"),
    }
    assert_eq!(
        std::fs::read(&db).expect("read live database"),
        live_before,
        "the live database must be byte-identical after the refusal"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays in place for the operator"
    );
}

/// The hash pin binds only the candidate's main file, but a `-journal`
/// rollback-journal sidecar means the candidate is not a single
/// self-contained file: a writer is mid-transaction on it, or a crash
/// left it torn with the pre-transaction pages only in the journal.
/// Read-only opens then either ignore the journal, fail with a bare
/// "attempt to write a readonly database" that reads as corruption, or
/// read the rolled-back view the pin never covered — and a writer that
/// commits between the pin check and the staged copy promotes a
/// database nobody confirmed. Like the `-wal` twin, a candidate
/// carrying a non-empty journal must refuse until the transaction
/// finishes or rolls back and the restore is re-prepared.
#[test]
fn refuses_a_candidate_carrying_an_unpinned_journal_sidecar() {
    let dir = scratch("journal_sidecar");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);
    let live_before = std::fs::read(&db).expect("read live database");

    // Post-prepare writer mid-transaction in rollback-journal mode: the
    // journal beside the candidate is the only record of the pages the
    // transaction is replacing.
    let journal_conn = Connection::open(&candidate).expect("open candidate");
    journal_conn
        .execute_batch(
            "PRAGMA journal_mode = DELETE; BEGIN IMMEDIATE; \
             INSERT INTO settings (key, value) VALUES ('restore.journal_probe', 'unconfirmed');",
        )
        .expect("open uncommitted transaction on candidate");
    let journal = with_suffix(&candidate, "-journal");
    assert!(
        std::fs::metadata(&journal).map(|m| m.len()).unwrap_or(0) > 0,
        "fixture must carry a non-empty journal sidecar"
    );

    let outcome = consume_pending_restore(&db);
    drop(journal_conn); // skipcq: RS-E1011 -- rusqlite Connection is not Copy; early drop closes the mid-transaction writer

    match outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("-journal"),
            "refusal must name the journal sidecar, got: {reason}"
        ),
        other => panic!("expected Refused for an unpinned journal, got {other:?}"),
    }
    assert_eq!(
        std::fs::read(&db).expect("read live database"),
        live_before,
        "the live database must be byte-identical after the refusal"
    );
    assert!(
        request_path_for(&db).is_file(),
        "the refused request stays in place for the operator"
    );
}

/// The journal refusal is about content the pin does not cover, not
/// about sidecar filenames: an empty `-journal` holds no pages to roll
/// back, and a stray `-shm` without a `-wal` is only a wal index
/// SQLite rebuilds, so neither changes the database the pin proves.
/// Refusing either would wedge a valid restore on inert debris.
#[test]
fn an_empty_journal_and_stray_shm_do_not_refuse_a_pinned_candidate() {
    let dir = scratch("empty_journal_shm");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    std::fs::write(with_suffix(&candidate, "-journal"), b"").expect("write empty journal");
    std::fs::write(with_suffix(&candidate, "-shm"), vec![0u8; 32 * 1024]).expect("write stray shm");
    write_request(&db, &candidate);

    assert!(
        matches!(consume_pending_restore(&db), Outcome::Restored { .. }),
        "inert sidecar debris must not refuse a hash-pinned candidate"
    );
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
}

/// A FIFO (or a device, or a symlink to one) planted as a `-wal` or
/// `-journal` sidecar reports length zero, so the pin check's
/// non-empty test waved it through -- and the next read-only SQLite
/// open of that database blocks on the FIFO forever: the store-name
/// check and validation for the candidate, the through-WAL snapshot
/// for the live database (after the request was already archived).
/// That wedges the boot the non-regular-candidate refusal exists to
/// protect, so a non-regular sidecar on either database must refuse
/// before anything opens it and before the request is archived.
/// Each case runs on a thread with a deadline so a regression fails
/// this test instead of hanging the suite on the FIFO open.
#[cfg(unix)]
#[test]
fn refuses_a_non_regular_wal_or_journal_sidecar() {
    fn mkfifo(path: &Path) {
        let status = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("run mkfifo");
        assert!(
            status.success(),
            "fixture must create a FIFO at {}",
            path.display()
        );
    }
    // (label, sidecar suffix, beside the candidate?, via a symlink?)
    for (label, suffix, beside_candidate, via_symlink) in [
        ("candidate_journal_fifo", "-journal", true, false),
        ("live_journal_fifo", "-journal", false, true),
        ("candidate_wal_fifo", "-wal", true, true),
        ("live_wal_fifo", "-wal", false, false),
    ] {
        let dir = scratch(label);
        let db = dir.path().join("kasir.db");
        let candidate = dir.path().join("kasir.backup.db");
        migrated_db(&db, "Live Store");
        migrated_db(&candidate, "Backup Store");
        write_request(&db, &candidate);
        let live_before = std::fs::read(&db).expect("read live database");
        // Planted after prepare, like the wal/journal cases above:
        // the request helper itself opens the candidate.
        let owner = if beside_candidate { &candidate } else { &db };
        let sidecar = with_suffix(owner, suffix);
        // Migrations leave checkpointed sidecars behind; clear them
        // so the FIFO takes the sidecar's place, as on a backup
        // copied without its wal index.
        let _ = std::fs::remove_file(&sidecar);
        let _ = std::fs::remove_file(with_suffix(owner, "-shm"));
        if via_symlink {
            let fifo = dir.path().join("planted.fifo");
            mkfifo(&fifo);
            std::os::unix::fs::symlink(&fifo, &sidecar).expect("symlink sidecar to FIFO");
        } else {
            mkfifo(&sidecar);
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let boot_db = db.clone();
        std::thread::spawn(move || {
            let _ = tx.send(consume_pending_restore(&boot_db));
        });
        let outcome = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_else(|_| {
            panic!("{label}: a non-regular {suffix} sidecar must refuse promptly, not wedge the boot")
        });

        match outcome {
            Outcome::Refused { reason } => {
                assert!(
                    reason.contains(suffix),
                    "{label}: refusal must name the {suffix} sidecar, got: {reason}"
                );
                assert!(
                    reason.contains("not a regular file"),
                    "{label}: refusal must name the non-regular sidecar, got: {reason}"
                );
            }
            other => panic!("{label}: expected Refused, got {other:?}"),
        }
        assert_eq!(
            std::fs::read(&db).expect("read live database"),
            live_before,
            "{label}: the live database must be byte-identical after the refusal"
        );
        assert!(
            request_path_for(&db).is_file(),
            "{label}: the refused request stays in place for the operator"
        );
    }
}

/// The sidecar refusal judges what the sidecar IS, following links
/// like the candidate check: a sidecar symlinked to an empty regular
/// file holds no pages and opens cleanly, so it must not refuse a
/// hash-pinned candidate.
#[cfg(unix)]
#[test]
fn a_sidecar_symlinked_to_a_regular_file_does_not_refuse() {
    let dir = scratch("sidecar_symlink_regular");
    let db = dir.path().join("kasir.db");
    let candidate = dir.path().join("kasir.backup.db");
    migrated_db(&db, "Live Store");
    migrated_db(&candidate, "Backup Store");
    write_request(&db, &candidate);
    let empty = dir.path().join("empty-sidecar");
    std::fs::write(&empty, b"").expect("write empty regular file");
    let _ = std::fs::remove_file(with_suffix(&candidate, "-journal"));
    let _ = std::fs::remove_file(with_suffix(&db, "-journal"));
    std::os::unix::fs::symlink(&empty, with_suffix(&candidate, "-journal"))
        .expect("symlink candidate journal to empty regular file");
    std::os::unix::fs::symlink(&empty, with_suffix(&db, "-journal"))
        .expect("symlink live journal to empty regular file");

    let outcome = consume_pending_restore(&db);
    assert!(
        matches!(outcome, Outcome::Restored { .. }),
        "a sidecar symlinked to a regular file must not refuse the restore, got {outcome:?}"
    );
    assert_eq!(store_name(&db).as_deref(), Some("Backup Store"));
}
