//! Tests for the exclusive advisory file lock.
//!
//! Wired from `file_lock.rs` as `#[cfg(test)] #[path = "file_lock_tests.rs"] mod tests;`.

use super::*;

/// A scratch directory removed when the guard drops.
fn scratch() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("kasirmu_file_lock_")
        .tempdir()
        .expect("create scratch dir")
}

/// A held lock makes a second non-blocking attempt report Held, and dropping
/// the guard frees it again.
#[test]
fn second_handle_reports_held_until_the_first_drops() {
    let dir = scratch();
    let path = dir.path().join("kasir.db.restore-boot.lock");

    let first = try_lock_exclusive(&path).expect("first lock");
    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "a second handle must not take a lock another handle holds"
    );

    drop(first);

    let second = try_lock_exclusive(&path).expect("lock after release");
    drop(second);
}

/// A lock file left behind with no live holder is inert: the next caller takes
/// the lock. This is the property that replaces the old create_new marker,
/// where a crash left a permanent wedge.
#[test]
fn leftover_lock_file_without_a_holder_does_not_block() {
    let dir = scratch();
    let path = dir.path().join("kasir.db.restore-boot.lock");
    std::fs::write(&path, b"stale marker from a crashed boot").expect("write stale lock file");

    let lock = try_lock_exclusive(&path).expect("a stale file must not hold the lock");
    drop(lock);
}

/// Taking the lock creates the file when it does not exist yet and never
/// truncates an existing one.
#[test]
fn creates_the_lock_file_and_preserves_existing_contents() {
    let dir = scratch();
    let path = dir.path().join("kasir.db.restore-boot.lock");
    assert!(!path.exists());

    let first = try_lock_exclusive(&path).expect("create and lock");
    drop(first);
    assert!(path.exists(), "the lock file stays after release");
    let original = std::fs::read(&path).expect("read empty lock file");
    assert!(original.is_empty());

    std::fs::write(&path, b"keep me").expect("write marker");
    let second = try_lock_exclusive(&path).expect("re-lock existing file");
    drop(second);
    assert_eq!(std::fs::read(&path).expect("read lock file"), b"keep me");
}
