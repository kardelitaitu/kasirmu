//! Stripping named API keys out of database copies (ADR-87 D5).
//!
//! The `api_keys` table exists in every database file (the shared
//! migration registry creates it) but is authoritative only in the
//! global DB. A stored hash is a credential: any copy of a database
//! that can leave the install — a backup snapshot, an exported file,
//! a staged restore candidate — must not carry the rows, because a
//! restored hash authenticates on whatever install restores it.
//! [`wipe_api_keys`] is the one implementation every such arm calls,
//! so the arms cannot drift: `Store::backup` in kasirmu-core (the
//! bridge/CLI/desktop backup doors and the sync pre-pull snapshot),
//! the restore staging in kasirmu-core recovery, the pre-migration
//! snapshot in this crate, and the tablet updater snapshot.
//!
//! Invariants: a database without the table (a backup from before
//! the api_keys migration) wipes to zero and is not an error — old
//! backups must keep restoring; the delete runs in one transaction
//! with `secure_delete` on, so the hash bytes are overwritten rather
//! than left recoverable in freelist pages; and a WAL checkpoint
//! truncates the sidecar the delete wrote, so no copy of the row
//! survives beside the stripped file.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::error::PlatformError;

/// Delete every `api_keys` row from `conn`, returning how many were
/// removed. Zero when the table is absent (pre-api_keys backup) or
/// already empty. See the module doc for why copies are stripped
/// rather than revoked: a copy that travels must carry nothing,
/// while revocation is the live install's own act (rotation).
pub fn wipe_api_keys(conn: &mut Connection) -> Result<usize, PlatformError> {
    let table_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master \
         WHERE type = 'table' AND name = 'api_keys')",
        [],
        |row| row.get(0),
    )?;
    if !table_exists {
        return Ok(0);
    }
    // Before the delete, on this connection: secure_delete zeroes
    // the freed pages instead of leaving the hash bytes in the
    // freelist of a file that is about to travel.
    conn.pragma_update(None, "secure_delete", "ON")?;
    let removed = {
        let tx = conn.transaction()?;
        let removed = tx.execute("DELETE FROM api_keys", [])?;
        tx.commit()?;
        removed
    };
    // Fold the delete into the main file and truncate the WAL, so
    // the sidecar cannot carry the row beside the stripped copy.
    // A non-WAL database answers the checkpoint as a no-op row.
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        row.get::<_, i64>(0)
    });
    Ok(removed)
}

/// [`wipe_api_keys`] on the database file at `path`, opened for the
/// wipe and closed before returning — the form snapshot arms that
/// hold a path rather than a connection use. For database COPIES
/// (snapshots, staged candidates), never a live database other
/// connections hold open: empty WAL sidecars the wipe's checkpoint
/// leaves beside the copy are removed so the stripped file travels
/// alone.
pub fn wipe_api_keys_in_file(path: &Path) -> Result<usize, PlatformError> {
    let removed = {
        let mut conn = Connection::open(path)?;
        wipe_api_keys(&mut conn)?
    };
    let wal = sidecar(path, "-wal");
    if std::fs::metadata(&wal).is_ok_and(|m| m.len() == 0) {
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(sidecar(path, "-shm"));
    }
    Ok(removed)
}

/// `path`'s file name with `suffix` appended, in the same directory.
fn sidecar(path: &Path, suffix: &str) -> std::path::PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}{suffix}"))
}

/// Copy `source` into `destination` through the SQLite online
/// backup API (WAL frames included, source stays usable), then
/// strip the copy. This is the snapshot operation itself: a copy
/// made any other way and stripped afterwards has a window where
/// the unstripped file exists at its final name.
pub fn backup_stripped(
    source: &Connection,
    destination: &mut Connection,
) -> Result<(), PlatformError> {
    {
        let backup = rusqlite::backup::Backup::new(source, destination)?;
        // 512 pages (~2 MB) per chunk with a 10 ms pause yields to
        // concurrent writers between chunks (the online-backup
        // contract) without the ~250 ms x chunks sleep that made
        // small backups take ~18 s.
        backup.run_to_completion(512, std::time::Duration::from_millis(10), None)?;
    }
    wipe_api_keys(destination)?;
    Ok(())
}

/// [`backup_stripped`] between files: `source` opened read-only
/// (staging a candidate must not checkpoint or modify it),
/// `destination` created as the stripped copy.
pub fn copy_stripped(source: &Path, destination: &Path) -> Result<(), PlatformError> {
    let source = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut destination = Connection::open(destination)?;
    backup_stripped(&source, &mut destination)
}

#[cfg(test)]
#[path = "credential_strip_tests.rs"]
mod tests;
