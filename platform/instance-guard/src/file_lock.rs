//! Cross-platform exclusive advisory file locks.
//!
//! A process that needs a claim that must survive crashes without leaving a
//! permanent wedge uses an OS advisory lock on an open file handle rather than
//! a marker file created with `create_new`. The kernel owns the lock: it is
//! released when the handle closes, including when the process dies abruptly,
//! so a leftover lock file from a crashed process is inert and never blocks the
//! next process.
//!
//! Key items:
//! - [`ExclusiveFileLock`] — RAII guard holding the open handle and its lock.
//! - [`FileLockError`] — why a lock was not acquired.
//! - [`try_lock_exclusive`] — open (creating if needed) and take the lock
//!   without blocking.
//!
//! Platform mechanism: `flock(LOCK_EX | LOCK_NB)` on Unix and
//! `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` on
//! Windows. Both are advisory: they coordinate callers that also take the lock,
//! they do not stop a plain read or write of the file.
//!
//! Invariants: the lock is held for exactly as long as the guard is alive; the
//! lock file is never deleted by this module, because unlinking a locked file
//! lets the next caller create and lock a different inode while a previous
//! waiter still holds the old one.

use std::fs::{File, Metadata, OpenOptions};
use std::path::Path;

/// An exclusive advisory lock on an open file.
///
/// Dropping the value closes the file handle, which releases the lock (and on
/// an abrupt process exit the kernel does the same). The file itself is left
/// in place on purpose.
#[derive(Debug)]
pub struct ExclusiveFileLock {
    _file: File,
}

/// Why an exclusive file lock was not acquired.
#[derive(Debug)]
pub enum FileLockError {
    /// Another open handle already holds the lock.
    Held,
    /// The lock file could not be opened or the lock call failed.
    Unusable(String),
}

/// Open `path` (creating it when absent), keeping it open, and try to take an
/// exclusive advisory lock without blocking.
///
/// Returns [`FileLockError::Held`] when another handle holds the lock and
/// [`FileLockError::Unusable`] for any other failure. The path is opened
/// read-write because Windows refuses a lock on a file opened only for append.
///
/// The opened handle must be a REGULAR file, checked explicitly rather than
/// left to the lock call: whether `flock` accepts a non-regular file is
/// platform-dependent — macOS refuses a FIFO with `ENOTSUP`, Linux happily
/// locks one — so without this check the same broken lock location would be
/// `Unusable` on one platform and silently acquired on another. A FIFO (or
/// device, or socket) where the lock file belongs is a broken installation,
/// never a lock this process may claim.
pub fn try_lock_exclusive(path: &Path) -> Result<ExclusiveFileLock, FileLockError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| {
            FileLockError::Unusable(format!(
                "cannot open lock file '{}': {error}",
                path.display()
            ))
        })?;

    // `metadata` on the OPEN handle (fstat), not the path, so the check
    // describes the inode actually opened and cannot be raced by swapping
    // the path between a stat and the open.
    ensure_regular_file(path, file.metadata())?;

    let attempt = try_lock_handle(&file);
    finish_lock(path, file, attempt)
}

/// Refuse an opened handle that is not a regular file, or whose metadata
/// cannot be read at all.
///
/// Split from [`try_lock_exclusive`] so both refusal arms are testable: no
/// filesystem shape a test can create makes `fstat` on a live handle fail,
/// yet the arm is real (an I/O error reading the inode), and its verdict
/// matters exactly as much as the non-regular one. Both are `Unusable`,
/// never `Held`: `Held` tells the caller another process owns the claim
/// and it must stand down quietly, while a lock location that cannot even
/// be inspected is a broken installation whose failure must surface.
fn ensure_regular_file(
    path: &Path,
    metadata: std::io::Result<Metadata>,
) -> Result<(), FileLockError> {
    let metadata = metadata.map_err(|error| {
        FileLockError::Unusable(format!("cannot lock '{}': {error}", path.display()))
    })?;
    if !metadata.is_file() {
        return Err(FileLockError::Unusable(format!(
            "cannot lock '{}': not a regular file",
            path.display()
        )));
    }
    Ok(())
}

/// Map a finished lock attempt onto the caller's verdict.
///
/// Split from [`try_lock_exclusive`] so the error arm is testable: since the
/// regular-file check above, no path a test can create reaches it
/// deterministically (a FIFO, the one shape `flock` refused on macOS, is now
/// refused earlier and on every platform), yet the arm is real -- `flock` can
/// still fail with `ENOLCK` or `EIO` on a regular file. The distinction it
/// pins is the caller's whole decision: `Held` means another process owns
/// the claim and this one must stand down, while an OS failure is `Unusable`
/// and must surface, never masquerade as a competing process.
fn finish_lock(
    path: &Path,
    file: File,
    attempt: std::io::Result<bool>,
) -> Result<ExclusiveFileLock, FileLockError> {
    match attempt {
        Ok(true) => Ok(ExclusiveFileLock { _file: file }),
        Ok(false) => Err(FileLockError::Held),
        Err(error) => Err(FileLockError::Unusable(format!(
            "cannot lock '{}': {error}",
            path.display()
        ))),
    }
}

/// Try to take the OS lock on an already-open handle.
///
/// `Ok(true)` means this handle now owns the lock, `Ok(false)` means another
/// handle holds it, and `Err` is any other operating-system failure.
#[cfg(unix)]
fn try_lock_handle(file: &File) -> std::io::Result<bool> {
    use std::os::unix::io::AsRawFd;

    // SAFETY: the descriptor comes from a live `File` that outlives this call,
    // and `flock` takes only the descriptor, the flag bits and no pointers.
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    flock_outcome(result, std::io::Error::last_os_error())
}

/// Classify a `flock` return value: success owns the lock, `EWOULDBLOCK`
/// means another handle holds it, and every other error is a failure the
/// caller must see. Split from the call so the classification is testable
/// without a descriptor `flock` refuses -- the regular-file check in
/// [`try_lock_exclusive`] means a test can no longer produce one through
/// the public path. `error` is read by the caller immediately after the
/// `flock` call and ignored when `result` is success, when it may be stale.
#[cfg(unix)]
fn flock_outcome(result: libc::c_int, error: std::io::Error) -> std::io::Result<bool> {
    if result == 0 {
        Ok(true)
    } else if error.kind() == std::io::ErrorKind::WouldBlock {
        Ok(false)
    } else {
        Err(error)
    }
}

/// Try to take the Windows byte-range lock on an already-open handle.
#[cfg(windows)]
fn try_lock_handle(file: &File) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::{
        LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    // OVERLAPPED is all-zeroed: offset 0 and length 1 byte are the region this
    // lock covers, and a null event handle is documented as legal here.
    // SAFETY: OVERLAPPED is a plain C struct whose zero value is valid, and
    // `std::mem::zeroed` is sound for it.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    // SAFETY: the handle comes from a live `File` that outlives this call;
    // `overlapped` is a live stack value for the duration of the call, and the
    // flags request a non-blocking exclusive lock.
    let result = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if result != 0 {
        return Ok(true);
    }
    // SAFETY: GetLastError reads the calling thread's error slot immediately
    // after the failed LockFileEx call, the only interval in which it applies.
    let code = unsafe { GetLastError() };
    if code == ERROR_LOCK_VIOLATION {
        Ok(false)
    } else {
        Err(std::io::Error::from_raw_os_error(code as i32))
    }
}

/// Fallback for targets with neither Unix advisory locks nor LockFileEx.
#[cfg(not(any(unix, windows)))]
fn try_lock_handle(_file: &File) -> std::io::Result<bool> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "exclusive advisory file locks are not supported on this target",
    ))
}

#[cfg(test)]
#[path = "file_lock_tests.rs"]
mod tests;
