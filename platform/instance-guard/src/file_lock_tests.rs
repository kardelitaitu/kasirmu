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

    drop(first); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let second = try_lock_exclusive(&path).expect("lock after release");
    drop(second); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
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
    drop(lock); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// Taking the lock creates the file when it does not exist yet and never
/// truncates an existing one.
#[test]
fn creates_the_lock_file_and_preserves_existing_contents() {
    let dir = scratch();
    let path = dir.path().join("kasir.db.restore-boot.lock");
    assert!(!path.exists());

    let first = try_lock_exclusive(&path).expect("create and lock");
    drop(first); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(path.exists(), "the lock file stays after release");
    let original = std::fs::read(&path).expect("read empty lock file");
    assert_eq!(original, [] as [u8; 0]);

    std::fs::write(&path, b"keep me").expect("write marker");
    let second = try_lock_exclusive(&path).expect("re-lock existing file");
    drop(second); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert_eq!(std::fs::read(&path).expect("read lock file"), b"keep me");
}

/// Assert that locking `path` is refused as Unusable — with the path and the
/// open failure named in the reason — and never as Held. The distinction is
/// the caller's whole decision: Held means another process owns the claim
/// and this one must stand down, while Unusable means the claim could not
/// even be attempted and the failure must surface. Reporting an unopenable
/// path as Held would silently masquerade a broken lock location as a
/// competing process.
fn assert_unusable(path: &Path) {
    match try_lock_exclusive(path) {
        Err(FileLockError::Unusable(reason)) => {
            assert!(
                reason.contains("cannot open lock file"),
                "the reason must name the open failure, got: {reason}"
            );
            assert!(
                reason.contains(&path.display().to_string()),
                "the reason must name the lock path {}, got: {reason}",
                path.display()
            );
        }
        Err(FileLockError::Held) => {
            panic!(
                "an unopenable lock path must not report Held: {}",
                path.display()
            )
        }
        Ok(_lock) => panic!(
            "an unopenable lock path must not be acquired: {}",
            path.display()
        ),
    }
}

/// A lock path that cannot be opened at all — the path is a directory, its
/// parent directory does not exist, or a regular file sits where a parent
/// directory would have to be — is Unusable, not Held.
#[test]
fn unopenable_lock_paths_report_unusable_not_held() {
    let dir = scratch();

    // The lock path itself is a directory: it cannot be opened read-write.
    assert_unusable(dir.path());

    // The parent directory does not exist, so the lock file cannot be
    // created inside it.
    assert_unusable(&dir.path().join("no-such-dir").join("kasir.lock"));

    // A regular file where a parent directory would have to be.
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").expect("write blocker file");
    assert_unusable(&blocker.join("kasir.lock"));
}

/// A lock path that opens but is not a regular file — a FIFO is the
/// reachable shape: it opens read-write without blocking. Whether `flock`
/// then refuses is platform-dependent (macOS: ENOTSUP; Linux: the lock
/// SUCCEEDS, which is how this test failed on Linux CI while passing on
/// macOS — an OS difference, not a privilege one), so production refuses
/// non-regular files explicitly and this verdict is the same everywhere.
/// That is Unusable, never Held: Held tells the caller another process
/// owns the claim and it must stand down quietly, while a lock location
/// that is not a lock file at all is a broken installation whose failure
/// must surface. It must also never be acquired — reporting success on a
/// FIFO would let a broken installation masquerade as a held claim.
#[cfg(unix)]
#[test]
fn unflockable_lock_path_reports_unusable_not_held() {
    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .expect("scratch path has no NUL byte");
    // SAFETY: c_path is a live NUL-terminated string for the call, and
    // mkfifo only reads it. The mode is the usual 0o644 subject to umask.
    let made = unsafe { libc::mkfifo(c_path.as_ptr(), 0o644) };
    assert_eq!(
        made,
        0,
        "create FIFO lock path: {}",
        std::io::Error::last_os_error()
    );

    match try_lock_exclusive(&path) {
        Err(FileLockError::Unusable(reason)) => {
            assert!(
                reason.contains("cannot lock"),
                "the reason must name the lock failure, got: {reason}"
            );
            assert!(
                reason.contains(&path.display().to_string()),
                "the reason must name the lock path {}, got: {reason}",
                path.display()
            );
        }
        Err(FileLockError::Held) => {
            panic!("an unflockable lock path must not report Held")
        }
        Ok(_lock) => panic!("an unflockable lock path must not be acquired"),
    }
}

/// The three lock-attempt outcomes map to three different caller verdicts,
/// and the error outcome is the one no filesystem shape reaches any more:
/// the regular-file check refuses a FIFO before `flock` is consulted, so
/// only a genuine OS failure (`ENOLCK`, `EIO`, ...) on a regular file lands
/// here. It must be Unusable -- naming the path and the underlying error --
/// never Held, which would tell the caller another process owns the claim
/// and it should stand down quietly over what is really a broken lock.
#[test]
fn lock_attempt_outcomes_map_to_distinct_verdicts() {
    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    let open = || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .expect("open lock file")
    };

    let acquired = finish_lock(&path, open(), Ok(true)).expect("a won attempt acquires");
    drop(acquired); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    assert!(
        matches!(
            finish_lock(&path, open(), Ok(false)),
            Err(FileLockError::Held)
        ),
        "a lost attempt is Held, the stand-down verdict"
    );

    let failure = std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "locking refused by the filesystem",
    );
    match finish_lock(&path, open(), Err(failure)) {
        Err(FileLockError::Unusable(reason)) => {
            assert!(
                reason.contains("cannot lock"),
                "the reason must name the lock failure, got: {reason}"
            );
            assert!(
                reason.contains(&path.display().to_string()),
                "the reason must name the lock path {}, got: {reason}",
                path.display()
            );
            assert!(
                reason.contains("locking refused by the filesystem"),
                "the reason must carry the underlying OS error, got: {reason}"
            );
        }
        Err(FileLockError::Held) => {
            panic!("an OS lock failure must not report Held")
        }
        Ok(_lock) => panic!("an OS lock failure must not be acquired"),
    }
}

/// `flock` classification: only `EWOULDBLOCK` means another handle holds
/// the lock. Every other errno is an error the caller must see -- reading
/// one as Held would stand this process down over a broken lock location,
/// and reading it as success would claim a lock nobody took. A stale errno
/// left over from an earlier call must not turn a successful `flock` into
/// either verdict.
#[cfg(unix)]
#[test]
fn flock_outcome_classifies_would_block_apart_from_real_errors() {
    assert!(
        flock_outcome(0, std::io::Error::from_raw_os_error(libc::EWOULDBLOCK))
            .expect("a successful flock acquires whatever errno was left over"),
        "a successful flock owns the lock"
    );
    assert!(
        !flock_outcome(-1, std::io::Error::from_raw_os_error(libc::EWOULDBLOCK))
            .expect("EWOULDBLOCK is a held lock, not a failure"),
        "EWOULDBLOCK means another handle holds the lock"
    );

    let error = flock_outcome(-1, std::io::Error::from_raw_os_error(libc::EIO))
        .expect_err("EIO is a lock failure, not a held lock");
    assert_eq!(
        error.raw_os_error(),
        Some(libc::EIO),
        "the original errno must reach the caller unaltered"
    );
}
