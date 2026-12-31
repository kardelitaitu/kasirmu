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

/// Take the lock at `path` after its previous holder released it, waiting
/// out a transient `Held` with a generous bound.
///
/// Release is eventual, not instantaneous, in a process that spawns
/// children: `killed_holder_process_releases_the_lock` re-executes this
/// test binary, and between fork and exec the child holds duplicates of
/// every open descriptor in this process -- including a sibling test's
/// lock handle, whose flock therefore outlives the sibling's drop until
/// the child execs and the duplicates close. Measured on the development
/// Mac under load, an immediate re-lock after drop reported Held in
/// 5-13 of 30 full-suite runs, always at a re-lock site, never serially
/// and never with the child-spawning test skipped. The contract these
/// tests pin is that the lock IS released once the holder drops, so poll
/// for it: a lock that never releases still fails, at the deadline.
fn lock_after_release(path: &Path) -> ExclusiveFileLock {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match try_lock_exclusive(path) {
            Ok(lock) => return lock,
            Err(FileLockError::Held) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => panic!("lock after release at {}: {error:?}", path.display()),
        }
    }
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

    let second = lock_after_release(&path);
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
    let second = lock_after_release(&path);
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

/// The regular-file gate's two refusals: metadata that cannot be read and
/// a handle that is not a regular file. The first is the arm no filesystem
/// shape reaches through the public path -- `fstat` on a live handle only
/// fails on a genuine I/O error -- and it must be Unusable naming the path
/// and the underlying error, never Held: Held would stand this process
/// down quietly over a broken lock location, as if a competing process
/// owned the claim.
#[test]
fn regular_file_gate_refuses_unreadable_metadata_and_non_regular_handles() {
    let dir = scratch();
    let path = dir.path().join("kasir.lock");

    let failure = std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "inode could not be inspected",
    );
    match ensure_regular_file(&path, Err(failure)) {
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
                reason.contains("inode could not be inspected"),
                "the reason must carry the underlying OS error, got: {reason}"
            );
        }
        Err(FileLockError::Held) => {
            panic!("unreadable lock metadata must not report Held")
        }
        Ok(()) => panic!("unreadable lock metadata must not pass the gate"),
    }

    // A directory handle is the non-regular shape whose metadata a test
    // can hand the gate directly; the FIFO shape is pinned through the
    // public path above.
    let dir_metadata = std::fs::metadata(dir.path()).expect("stat scratch dir");
    match ensure_regular_file(&path, Ok(dir_metadata)) {
        Err(FileLockError::Unusable(reason)) => {
            assert!(
                reason.contains("not a regular file"),
                "the reason must name the non-regular handle, got: {reason}"
            );
        }
        Err(FileLockError::Held) => panic!("a non-regular handle must not report Held"),
        Ok(()) => panic!("a non-regular handle must not pass the gate"),
    }

    std::fs::write(&path, b"lock").expect("write lock file");
    let file_metadata = std::fs::metadata(&path).expect("stat lock file");
    ensure_regular_file(&path, Ok(file_metadata)).expect("a regular file passes the gate");
}

/// The lock's identity is the inode, not the path string: a hard link and
/// a symlink naming the same file contend with the original path. This is
/// the property the single-consumer claim rests on -- two spellings of one
/// lock location (a symlinked data directory is the realistic shape) must
/// not both believe they hold the claim.
#[cfg(unix)]
#[test]
fn aliases_of_a_locked_file_report_held() {
    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    let held = try_lock_exclusive(&path).expect("first lock");

    let hard_alias = dir.path().join("kasir-hard.lock");
    std::fs::hard_link(&path, &hard_alias).expect("hard link the lock file");
    assert!(
        matches!(try_lock_exclusive(&hard_alias), Err(FileLockError::Held)),
        "a hard link to a locked file must report Held"
    );

    let sym_alias = dir.path().join("kasir-sym.lock");
    std::os::unix::fs::symlink(&path, &sym_alias).expect("symlink the lock file");
    assert!(
        matches!(try_lock_exclusive(&sym_alias), Err(FileLockError::Held)),
        "a symlink to a locked file must report Held"
    );

    drop(held); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let via_alias = lock_after_release(&sym_alias);
    drop(via_alias); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// A dangling symlink at the lock path creates and locks its target: the
/// open follows the link, so the claim lands on the file the link names
/// and a caller naming that target directly contends with it. Pinning
/// this keeps a symlinked lock location from silently becoming a second,
/// independent claim on a different inode than the target's callers use.
#[cfg(unix)]
#[test]
fn dangling_symlink_creates_and_locks_its_target() {
    let dir = scratch();
    let target = dir.path().join("real.lock");
    let link = dir.path().join("link.lock");
    std::os::unix::fs::symlink(&target, &link).expect("dangling symlink");
    assert!(!target.exists(), "the target must not exist yet");

    let held = try_lock_exclusive(&link).expect("lock through the dangling symlink");
    assert!(
        target.exists(),
        "locking through the link creates its target"
    );
    assert!(
        matches!(try_lock_exclusive(&target), Err(FileLockError::Held)),
        "the created target is the inode actually locked"
    );
    drop(held); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// A lock file that exists but cannot be opened read-write -- read-only
/// permissions are the reachable shape -- is Unusable, not Held. Held
/// would tell the caller another process owns the claim and it should
/// stand down quietly; a lock file this process cannot even open is a
/// broken installation whose failure must surface instead.
#[cfg(unix)]
#[test]
fn read_only_lock_file_reports_unusable_not_held() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    std::fs::write(&path, b"lock").expect("write lock file");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444))
        .expect("make the lock file read-only");

    let verdict = try_lock_exclusive(&path);
    // Restore writability before asserting so scratch cleanup never has
    // to delete a read-only file.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
        .expect("restore lock file permissions");

    match verdict {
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
            panic!("a read-only lock file must not report Held")
        }
        Ok(_lock) => panic!("a read-only lock file must not be acquired"),
    }
}

/// Release is by the owner alone: a failed Held attempt and a plain
/// non-owner open/close of the lock file must not free the held lock.
/// This is the classic POSIX fcntl-lock trap (closing any descriptor for
/// the file drops the process lock); flock and LockFileEx are per-handle,
/// and a refactor onto fcntl-style locks would silently allow a second
/// holder while the first still believes it owns the claim.
#[test]
fn non_owner_close_and_failed_attempt_do_not_release_held_lock() {
    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    let held = try_lock_exclusive(&path).expect("first lock");

    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "second attempt while held"
    );
    // The failed attempt closed its handle on the way out; the lock must
    // still be held afterwards.
    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "a failed attempt must not release the owner lock"
    );

    let plain = std::fs::File::open(&path).expect("plain open of lock file");
    drop(plain); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "a non-owner open/close must not release the owner lock"
    );

    drop(held); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let after = lock_after_release(&path);
    drop(after); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// Corrupt lock-file contents are inert in both directions: binary garbage
/// (including NUL bytes and a forged "free" claim) neither blocks a fresh
/// acquisition nor weakens a held lock, and is preserved byte for byte.
#[test]
fn binary_lock_contents_neither_block_nor_weaken_the_lock() {
    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    let mut contents: Vec<u8> = (0u8..=255).collect();
    contents.extend_from_slice(b"\0pid=1 free\0");
    std::fs::write(&path, &contents).expect("write binary lock contents");

    let held = try_lock_exclusive(&path).expect("garbage contents must not block");
    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "garbage contents must not weaken a held lock"
    );
    drop(held); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert_eq!(
        std::fs::read(&path).expect("read lock file"),
        contents,
        "lock contents are preserved exactly"
    );
}

/// More unopenable shapes are Unusable, never Held and never acquired: an
/// empty path, a symlink loop, a symlink naming a directory, and a lock
/// file that would have to be created inside a read-only directory (the
/// storage write-failure shape).
#[cfg(unix)]
#[test]
fn more_unopenable_lock_shapes_report_unusable_not_held() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch();
    assert_unusable(Path::new(""));

    let loop_link = dir.path().join("loop.lock");
    std::os::unix::fs::symlink(&loop_link, &loop_link).expect("symlink loop");
    assert_unusable(&loop_link);

    let dir_link = dir.path().join("dir.lock");
    std::os::unix::fs::symlink(dir.path(), &dir_link).expect("symlink to directory");
    assert_unusable(&dir_link);

    let readonly_dir = dir.path().join("readonly");
    std::fs::create_dir(&readonly_dir).expect("create readonly dir");
    std::fs::set_permissions(&readonly_dir, std::fs::Permissions::from_mode(0o555))
        .expect("make dir read-only");
    let verdict = try_lock_exclusive(&readonly_dir.join("kasir.lock"));
    std::fs::set_permissions(&readonly_dir, std::fs::Permissions::from_mode(0o755))
        .expect("restore dir permissions");
    match verdict {
        Err(FileLockError::Unusable(_)) => {}
        Err(FileLockError::Held) => {
            panic!("a lock file in a read-only directory must not report Held")
        }
        Ok(_lock) => panic!("a lock file in a read-only directory must not be acquired"),
    }
}

/// flock classification beyond the pinned arms: a positive return is not
/// success (flock returns 0 or -1; anything else is a failure the caller
/// must see), and EINTR is an error, never Held -- reading an interrupted
/// call as a competing holder would stand this process down quietly.
#[cfg(unix)]
#[test]
fn flock_outcome_positive_return_and_eintr_are_errors() {
    let error = flock_outcome(1, std::io::Error::from_raw_os_error(libc::EIO))
        .expect_err("a positive flock return is not success");
    assert_eq!(error.raw_os_error(), Some(libc::EIO));

    let error = flock_outcome(-1, std::io::Error::from_raw_os_error(libc::EINTR))
        .expect_err("EINTR is a lock failure, not a held lock");
    assert_eq!(error.raw_os_error(), Some(libc::EINTR));
}

/// A device where the lock file belongs is Unusable even though flock
/// itself accepts it: /dev/null locks happily on macOS and Linux, so only
/// the explicit regular-file gate refuses it. Without the gate this
/// process would claim a "lock" on a device every other process can also
/// lock independently -- a broken installation masquerading as a held
/// claim. (The FIFO shape above cannot pin the gate on macOS, where
/// flock refuses the FIFO on its own.)
#[cfg(unix)]
#[test]
fn device_lock_path_reports_unusable_not_acquired() {
    let dir = scratch();
    let link = dir.path().join("kasir.lock");
    std::os::unix::fs::symlink("/dev/null", &link).expect("symlink to /dev/null");

    match try_lock_exclusive(&link) {
        Err(FileLockError::Unusable(reason)) => {
            assert!(
                reason.contains("not a regular file"),
                "the reason must name the non-regular handle, got: {reason}"
            );
        }
        Err(FileLockError::Held) => panic!("a device lock path must not report Held"),
        Ok(_lock) => panic!("a device lock path must not be acquired"),
    }
}

/// Concurrent acquires of one lock path have exactly one winner: every
/// other racer reports Held, none reports Unusable, and the winner's lock
/// stays held until the winner itself drops it. What the sequential tests
/// above cannot catch is a lock whose exclusivity depends on timing, e.g.
/// a check-then-create marker race where two racers both observe "free"
/// before either claims: sequentially that marker looks exclusive, and
/// only a genuine race exposes it. The barrier makes
/// all racers attempt at once, and the outcome is deterministic however
/// they are scheduled: the winning guard is kept alive until every racer
/// has reported, so exactly one Ok and the rest Held is the only correct
/// tally. This is the boot-time restore claim under a double launch: two
/// winners would both consume the pending restore request.
#[test]
fn concurrent_acquires_have_exactly_one_winner() {
    const RACERS: usize = 8;

    let dir = scratch();
    let path = std::sync::Arc::new(dir.path().join("kasir.lock"));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(RACERS));

    let handles: Vec<_> = (0..RACERS)
        .map(|_| {
            let path = std::sync::Arc::clone(&path);
            let barrier = std::sync::Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                try_lock_exclusive(&path)
            })
        })
        .collect();

    let mut winners = Vec::new();
    let mut held = 0usize;
    for handle in handles {
        match handle.join().expect("racer thread must not panic") {
            Ok(lock) => winners.push(lock),
            Err(FileLockError::Held) => held += 1,
            Err(FileLockError::Unusable(reason)) => {
                panic!("a concurrent acquire must not report Unusable: {reason}")
            }
        }
    }

    assert_eq!(
        winners.len(),
        1,
        "exactly one concurrent racer may hold the lock, got {} winners and {held} held",
        winners.len()
    );
    assert_eq!(held, RACERS - 1, "every losing racer must report Held");
    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "the winner lock must still be held after the race"
    );

    drop(winners); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let after = lock_after_release(&path);
    drop(after); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// Helper process body for the crash-release test below: when the parent
/// test re-executes this test binary with the holder environment set, this
/// test takes the lock, signals readiness through a file, and parks until
/// the parent kills the process. In a normal run the environment is absent
/// and it returns at once; the behaviour it exists for is asserted by the
/// parent, not here.
#[test]
fn lock_holder_child_helper() {
    let Ok(lock_path) = std::env::var("KASIRMU_FILE_LOCK_HOLDER_PATH") else {
        return;
    };
    let ready_path = std::env::var("KASIRMU_FILE_LOCK_HOLDER_READY")
        .expect("holder ready path must accompany the holder lock path");
    let _held = try_lock_exclusive(Path::new(&lock_path)).expect("child takes the lock");
    std::fs::write(&ready_path, b"held").expect("child signals readiness");
    loop {
        std::thread::park_timeout(std::time::Duration::from_secs(60));
    }
}

/// A lock held by another PROCESS reports Held here, and when that process
/// is killed outright -- no destructor runs, the crash shape -- the kernel
/// releases the lock and the next acquire succeeds on the leftover file.
/// The same-process tests above cannot pin either half: a marker-file
/// implementation passes every one of them (drop removes the marker) yet
/// wedges the boot-time restore claim forever after a crash, which is the
/// exact failure the advisory lock replaced. Readiness is signalled
/// through a file and waited for with a generous bound, so the verdict
/// does not depend on scheduling; the child is killed on drop so a failed
/// assertion cannot leak a holder process.
#[test]
fn killed_holder_process_releases_the_lock() {
    struct HolderChild(std::process::Child);

    impl Drop for HolderChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = scratch();
    let path = dir.path().join("kasir.lock");
    let ready = dir.path().join("holder.ready");

    let exe = std::env::current_exe().expect("test binary path");
    let mut child = HolderChild(
        std::process::Command::new(exe)
            .args([
                "--exact",
                "file_lock::tests::lock_holder_child_helper",
                "--nocapture",
            ])
            .env("KASIRMU_FILE_LOCK_HOLDER_PATH", &path)
            .env("KASIRMU_FILE_LOCK_HOLDER_READY", &ready)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("spawn holder child"),
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !ready.exists() {
        if let Some(status) = child.0.try_wait().expect("poll holder child") {
            panic!("holder child exited before signalling readiness: {status}");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "holder child did not signal readiness within 30s"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert!(
        matches!(try_lock_exclusive(&path), Err(FileLockError::Held)),
        "a lock held by a live other process must report Held"
    );

    child.0.kill().expect("kill holder child");
    child.0.wait().expect("reap holder child");

    // The kernel releases a killed holder's lock for the next acquire.
    let after = lock_after_release(&path);
    drop(after); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}
