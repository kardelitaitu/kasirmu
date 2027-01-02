//! Consume a pending restore request at boot, before anything opens the database (C8, slice S4b).
//!
//! The bridge's `restore_prepare` writes `<db>.restore-request.json` naming a validated
//! backup, but performs no swap: the live connection is an `Arc<Mutex<Connection>>` cloned
//! into daemons that spawn detached, so an in-process swap would fight every one of them.
//! This module is the consumer. [`consume_pending_restore`](crate::recovery::consume_pending_restore) runs from the tablet setup
//! closure BEFORE `AppState::new` opens (and migrates) the database, when no connection and
//! no daemon exists yet — the only moment the swap is safe.
//!
//! A failed recovery must never become a failure to start. Every outcome is a value the
//! caller logs; the live database is left untouched on any refusal, and the request file
//! stays in place so an operator can read why. The request is moved aside BEFORE the
//! swap, never after: a swap whose request could not be archived would leave the
//! request pending, and the next boot would replay the restore over whatever the
//! restored database had written since, clobbering the pre-restore snapshot with the
//! replayed state. A request that cannot be moved aside therefore refuses before
//! anything is swapped. Success leaves `kasirmu-core`'s pre-restore snapshot beside the
//! database.
//!
//! Invariants: the request is claimed exactly once through an OS advisory lock on the
//! lock file, held for the duration of the boot and released by the kernel when the handle
//! closes (so a lock file left by a crashed boot is inert, not a wedge); a candidate that
//! no longer validates is never promoted;
//! the request path is derived in one place (`request_path_for`) and must stay
//! byte-identical to the writer's in `kasirmu-bridge`.
//!
//! This is the tablet twin of `apps/desktop-tauri/src/recovery.rs` (slice S4a). The two
//! shells must not drift into two different recovery semantics, so the structure, the
//! invariants and the on-disk contract here are deliberately identical; only this header
//! and the call site differ.

use std::path::{Component, Path, PathBuf};

use kasirmu_core::db::{
    candidate_sha256, pre_restore_snapshot_path, restore_from, validate_candidate,
};
use platform_instance_guard::{FileLockError, try_lock_exclusive};
use serde::Deserialize;

/// Filename infix and suffix of the restore request file.
///
/// Must stay byte-identical to the writer's constant in `kasirmu-bridge` (`data.rs`):
/// writer and reader agreeing on the name is the whole contract. Kept as a literal here
/// rather than shared, because the bridge's copy is private.
const RESTORE_REQUEST_SUFFIX: &str = ".restore-request.json";

/// Largest restore-request JSON the boot path will read (64 KiB). The
/// writer emits a few hundred bytes; anything past this is padding an
/// attacker planted beside the database, refused before parsing.
const MAX_RESTORE_REQUEST_BYTES: u64 = 64 * 1024;

/// Filename infix and suffix of the single-consumer boot lock.
const RESTORE_BOOT_LOCK_SUFFIX: &str = ".restore-boot.lock";

/// What the boot path did with a pending request.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No request file was present — the ordinary boot.
    NothingPending,
    /// Another boot already claimed the request; this one leaves it alone.
    AlreadyClaimed,
    /// The request was consumed and the live database replaced.
    Restored {
        /// The backup that was promoted.
        candidate: PathBuf,
        /// `kasirmu-core`'s snapshot of the database it replaced. Written only when a
        /// live database existed to snapshot.
        snapshot: PathBuf,
    },
    /// The request exists but was not consumed. The app boots on the existing database.
    Refused {
        /// Operator-readable explanation.
        reason: String,
    },
}

/// The fields of the on-disk request the boot path acts on.
///
/// The writer also records `requested_at`, `verdict` and `candidate_schema`;
/// serde ignores them here on purpose. The boot path re-validates the
/// candidate itself rather than trusting a verdict written by an earlier
/// process, and a field added to the writer must never break a boot. The
/// hash and confirmed store name ARE acted on: they pin the exact database
/// the operator confirmed, so a file swapped in between prepare and boot
/// refuses instead of promoting (prepare/boot TOCTOU).
#[derive(Debug, Deserialize)]
struct RestoreRequest {
    candidate_path: String,
    #[serde(default)]
    candidate_sha256: Option<String>,
    #[serde(default)]
    confirmed_store_name: Option<String>,
}

/// Path of the restore request file for a live database.
fn request_path_for(db_path: &Path) -> PathBuf {
    with_suffix(db_path, RESTORE_REQUEST_SUFFIX)
}

/// Path of the boot lock for a live database.
fn lock_path_for(db_path: &Path) -> PathBuf {
    with_suffix(db_path, RESTORE_BOOT_LOCK_SUFFIX)
}

/// `path` with `suffix` appended to its file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    path.with_file_name(format!("{name}{suffix}"))
}

/// Consume `<db_path>.restore-request.json` if one is pending.
///
/// Call this before anything opens the database. It never panics and never returns an
/// error: every failure is an [`Outcome::Refused`] the caller logs, and the app boots on
/// the existing database either way.
///
/// The request is claimed exactly once through an OS advisory lock on the lock file, so
/// two boots racing on the same request cannot both swap. The lock lives only as long as
/// this boot does: the open handle is dropped on every return path, and the kernel releases
/// the lock even if the process dies. The lock file itself stays on disk; its mere
/// existence never blocks a later boot.
pub fn consume_pending_restore(db_path: &Path) -> Outcome {
    let request_path = request_path_for(db_path);
    if !request_path.is_file() {
        return Outcome::NothingPending;
    }

    let _claim = match BootLock::acquire(db_path) {
        Ok(lock) => lock,
        Err(ClaimError::Held) => return Outcome::AlreadyClaimed,
        Err(ClaimError::Unusable(reason)) => return Outcome::Refused { reason },
    };

    // Re-check under the claim: another process may have consumed the request between
    // the check above and the lock.
    if !request_path.is_file() {
        return Outcome::NothingPending;
    }

    let (candidate, request) = match read_request(&request_path) {
        Ok(pair) => pair,
        Err(reason) => return Outcome::Refused { reason },
    };

    // Pin check, before validation: the file at the candidate path must be
    // byte-identical to the one confirmed at prepare time, and still carry
    // the confirmed store name. A request with no hash pin (written by an
    // older build) refuses — the operator re-prepares under this build.
    if let Err(reason) = verify_candidate_pin(&candidate, &request) {
        return Outcome::Refused { reason };
    }

    // Re-validate. The verdict in the request was written by an earlier process, against a
    // file that may have been replaced, truncated or removed since; a candidate that no
    // longer validates must never be promoted. `restore_from` validates again — this is the
    // check whose refusal is reported while leaving the request on disk.
    let report = validate_candidate(&candidate);
    if !report.verdict.is_restorable() {
        return Outcome::Refused {
            reason: format!(
                "candidate '{}' is {:?}: {}",
                candidate.display(),
                report.verdict,
                report.reason
            ),
        };
    }

    // A non-regular sidecar beside the LIVE database refuses here,
    // before the request is archived: the swap snapshots the live
    // database through its wal with a read-only open, and that open
    // blocks forever on a FIFO `-wal`/`-journal`.
    if let Err(reason) = refuse_non_regular_live_sidecars(db_path) {
        return Outcome::Refused { reason };
    }

    // Move the request aside before the swap (see the module doc):
    // consumption is recorded first, so a completed restore can
    // never be replayed by a later boot, and a request that cannot
    // be archived refuses while the live database is still intact.
    let archived = match archive_request(&request_path) {
        Ok(archived) => archived,
        Err(reason) => return Outcome::Refused { reason },
    };

    match restore_from(&candidate, db_path) {
        Ok(_) => Outcome::Restored {
            candidate,
            snapshot: pre_restore_snapshot_path(db_path),
        },
        Err(error) => {
            // Nothing was consumed, so the request goes back where
            // the operator (and a retry) expects it. If it cannot
            // move back -- or a fresh request already sits there,
            // which must never be clobbered -- the refusal names
            // where the request remains instead of losing it.
            if !request_path.exists() && std::fs::rename(&archived, &request_path).is_ok() {
                Outcome::Refused {
                    reason: error.to_string(),
                }
            } else {
                Outcome::Refused {
                    reason: format!(
                        "{error}; the request could not be moved back and remains archived at '{}'",
                        archived.display()
                    ),
                }
            }
        }
    }
}

/// Read and vet the candidate path a request names.
///
/// The request file is untrusted input: anything that can write a file beside the database
/// can name a candidate. A relative path would resolve against the working directory and a
/// `..` segment would escape the database directory, so both are refused before the path
/// reaches the validator.
fn read_request(request_path: &Path) -> Result<(PathBuf, RestoreRequest), String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(request_path)
        .and_then(|file| {
            file.take(MAX_RESTORE_REQUEST_BYTES + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|e| {
            format!(
                "reading the restore request '{}': {e}",
                request_path.display()
            )
        })?;
    if bytes.len() as u64 > MAX_RESTORE_REQUEST_BYTES {
        return Err(format!(
            "the restore request '{}' exceeds the maximum restore-request size \
             ({MAX_RESTORE_REQUEST_BYTES} bytes); refusing to parse it",
            request_path.display()
        ));
    }
    let request: RestoreRequest = serde_json::from_slice(&bytes).map_err(|e| {
        format!(
            "parsing the restore request '{}': {e}",
            request_path.display()
        )
    })?;

    let candidate = PathBuf::from(request.candidate_path.trim());
    if !candidate.is_absolute() {
        return Err(format!(
            "the restore request names the relative path '{}'; refusing to resolve it against the working directory",
            candidate.display()
        ));
    }
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(format!(
            "the restore request names a path containing '..' ('{}'); refusing to leave the database directory",
            candidate.display()
        ));
    }
    Ok((candidate, request))
}

/// Verify the candidate is the exact database the request pinned.
fn verify_candidate_pin(candidate: &Path, request: &RestoreRequest) -> Result<(), String> {
    // Regular file first, before anything opens the candidate: the
    // hash below opens the path, and validation's own regular-file
    // check runs only after this pin check. A request naming a FIFO
    // blocks that open until a writer appears, and a device such as
    // /dev/zero never reaches EOF -- either wedges the boot forever
    // instead of refusing. Metadata follows symlinks, so a link to a
    // regular backup still passes; a missing candidate keeps the
    // hash path's error below.
    if let Ok(meta) = std::fs::metadata(candidate) {
        if !meta.is_file() {
            return Err(format!(
                "candidate {} is not a regular file; refusing to open it",
                candidate.display()
            ));
        }
    }
    // The pin hashes only the main file, but validation, the name check
    // below and the staged copy all read through a `-wal` sidecar, so a
    // wal added or changed after prepare would promote a database nobody
    // confirmed while the pin still passes. A non-empty `-journal`
    // rollback journal is the same gap in the other journal mode: the
    // candidate is mid-transaction or crash-torn, its pre-transaction
    // pages live only in the journal, and a writer committing between
    // this check and the staged copy would promote an unconfirmed
    // database. Refuse until the candidate is a single self-contained
    // file again and the restore is re-prepared. (An empty journal and
    // a stray `-shm` without a wal hold no pages, so they do not
    // refuse.) A non-regular sidecar refuses regardless of length:
    // a FIFO or device reports length zero, yet the read-only opens
    // below block on it forever instead of refusing. Canonicalize
    // first: SQLite puts the sidecars beside the real file behind a
    // symlinked candidate, not beside the link name.
    let resolved = std::fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_owned());
    for (sidecar, description, remedy) in [
        (
            "-wal",
            "an uncheckpointed '-wal' sidecar",
            "checkpoint the candidate, then re-prepare the restore",
        ),
        (
            "-journal",
            "a '-journal' rollback-journal sidecar",
            "let the candidate finish or roll back its transaction, then re-prepare the restore",
        ),
    ] {
        let path = with_suffix(&resolved, sidecar);
        if let Ok(meta) = std::fs::metadata(&path) {
            if !meta.is_file() {
                return Err(format!(
                    "candidate {} carries {description} that is not a regular file; \
                     refusing to open it ({remedy})",
                    candidate.display()
                ));
            }
            if meta.len() > 0 {
                return Err(format!(
                    "candidate {} carries {description} the hash pin does not cover; \
                     refusing to promote it ({remedy})",
                    candidate.display()
                ));
            }
        }
    }
    let pinned = request
        .candidate_sha256
        .as_deref()
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .ok_or_else(|| {
            "the restore request carries no candidate hash pin; refusing to promote an unpinned candidate (re-prepare the restore)".to_string()
        })?;
    let actual = candidate_sha256(candidate).map_err(|e| e.to_string())?;
    if !actual.eq_ignore_ascii_case(pinned) {
        return Err(format!(
            "candidate {} changed since the restore was prepared (hash mismatch); refusing to promote a database nobody confirmed",
            candidate.display()
        ));
    }
    // Compare the confirmed name exactly as written, never trimmed: a store
    // name may carry surrounding whitespace (only an all-whitespace name is
    // rejected when set), and the queue writer copies it into the request
    // verbatim, so trimming only this side would make a legitimate request
    // disagree with the name the candidate carries and refuse at every boot.
    // A blank confirmed name still means the writer recorded none, so it
    // skips the check rather than demanding a blank carried name.
    if let Some(confirmed) = request
        .confirmed_store_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
    {
        let conn = rusqlite::Connection::open_with_flags(
            candidate,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| {
            format!(
                "cannot open candidate {} read-only: {e}",
                candidate.display()
            )
        })?;
        let _ = conn.execute_batch("PRAGMA trusted_schema = OFF;");
        let carried = kasirmu_core::Store::new(&conn)
            .get_store_name()
            .map_err(|e| e.to_string())?;
        if carried.as_deref() != Some(confirmed) {
            return Err(format!(
                "candidate {} no longer carries the confirmed store name; refusing to promote it",
                candidate.display()
            ));
        }
    }
    Ok(())
}

/// Refuse a non-regular `-wal`/`-journal` beside the live database.
///
/// `restore_from` snapshots the live database through its wal with a
/// read-only open before deleting those sidecars, and a read-only
/// open blocks forever on a FIFO sidecar -- after the request has
/// been archived, so the boot wedges with the restore half-consumed.
/// A regular sidecar of any size is the ordinary hot wal/journal the
/// snapshot exists to capture, and metadata follows symlinks, so a
/// link to a regular sidecar passes. Both the lexical path (whose
/// sidecars the swap deletes) and the resolved path (whose sidecars
/// SQLite opens behind a symlinked database) are checked.
fn refuse_non_regular_live_sidecars(db_path: &Path) -> Result<(), String> {
    let resolved = std::fs::canonicalize(db_path).unwrap_or_else(|_| db_path.to_owned());
    for base in [db_path, resolved.as_path()] {
        for suffix in ["-wal", "-journal"] {
            let sidecar = with_suffix(base, suffix);
            if std::fs::metadata(&sidecar).is_ok_and(|meta| !meta.is_file()) {
                return Err(format!(
                    "the live database carries a '{suffix}' sidecar that is not a regular file; \
                     refusing to open it for the pre-restore snapshot"
                ));
            }
        }
    }
    Ok(())
}

/// Move the request aside so no later boot consumes it again,
/// returning where it landed.
///
/// Called BEFORE the swap, so a failure here refuses the restore
/// while the live database is intact: archiving after the swap and
/// failing there would leave the request pending for the next boot
/// to replay over whatever the restored database wrote since. The
/// plain `.done` name is used only when free -- a second restore
/// must not clobber the first restore's archived record, and a
/// directory squatting on the name must not turn the archive into
/// a delete -- so a taken name archives under a unique sibling.
/// The request is never deleted: it is the operator's record of
/// what was consumed.
fn archive_request(request_path: &Path) -> Result<PathBuf, String> {
    let primary = with_suffix(request_path, ".done");
    let archived = if primary.exists() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        with_suffix(
            request_path,
            &format!(".done-{}-{nanos}", std::process::id()),
        )
    } else {
        primary
    };
    std::fs::rename(request_path, &archived).map(|()| archived.clone()).map_err(|error| {
        format!(
            "could not archive the restore request '{}' to '{}': {error}; refusing to restore while the request cannot be retired",
            request_path.display(),
            archived.display()
        )
    })
}

/// Why a boot could not claim the request.
enum ClaimError {
    /// Another boot holds the lock.
    Held,
    /// The lock file cannot be created at all.
    Unusable(String),
}

/// Exclusive claim on the pending request, released when the boot finishes with it.
///
/// The claim covers one boot's consumption and nothing longer, and it is held by an OS
/// advisory lock on an open handle rather than by the existence of the lock file. A crash
/// therefore cannot leave a lock that blocks the next boot: the kernel releases the lock
/// when the process dies, and the leftover file is inert.
struct BootLock {
    _lock: platform_instance_guard::ExclusiveFileLock,
}

impl BootLock {
    /// Open the lock file and try to take its exclusive advisory lock without blocking.
    fn acquire(db_path: &Path) -> Result<Self, ClaimError> {
        let path = lock_path_for(db_path);
        match try_lock_exclusive(&path) {
            Ok(lock) => Ok(Self { _lock: lock }),
            Err(FileLockError::Held) => Err(ClaimError::Held),
            Err(FileLockError::Unusable(reason)) => Err(ClaimError::Unusable(reason)),
        }
    }
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
