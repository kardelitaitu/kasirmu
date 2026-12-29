//! Stripping credentials out of database copies (ADR-87 D5,
//! ADR-89 D4).
//!
//! Two credential families live in database files whose copies can
//! leave the install. The `api_keys` table exists in every database
//! file (the shared migration registry creates it) but is
//! authoritative only in the global DB; a stored hash is a
//! credential. The local webhook registry
//! (`webhook_endpoints_local`, ADR-89 D4) has the same placement
//! and a worse transplant: a restored endpoint is a planted
//! destination and its sealed secret a usable signing credential,
//! and the store-DB `webhook_events` / `webhook_deliveries` rows
//! would resurrect pending sends to it. Any copy that can leave
//! the install — a backup snapshot, an exported file, a staged
//! restore candidate — must therefore carry none of these rows,
//! because a restored hash authenticates and a restored endpoint
//! delivers on whatever install restores it.
//! [`wipe_credentials`] is the one implementation every such arm
//! calls, so the arms cannot drift: `Store::backup` in
//! kasirmu-core (the bridge/CLI/desktop backup doors and the sync
//! pre-pull snapshot), the restore staging in kasirmu-core
//! recovery, the pre-migration snapshot in this crate, and the
//! tablet updater snapshot.
//!
//! Invariants: a database without a table (a backup from before
//! its migration, a store DB without the registry rows) wipes that
//! table to zero and is not an error — old backups must keep
//! restoring; the deletes run in one transaction with
//! `secure_delete` on, so the credential bytes are overwritten
//! rather than left recoverable in freelist pages; and a WAL
//! checkpoint truncates the sidecar the deletes wrote, so no copy
//! of a row survives beside the stripped file.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::error::PlatformError;

/// How many rows [`wipe_credentials`] removed, per table. A table
/// absent from the database reports zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CredentialWipe {
    /// Named API-key rows removed (ADR-87 D5).
    pub api_keys: usize,
    /// Local webhook endpoint rows removed (ADR-89 D4).
    pub webhook_endpoints: usize,
    /// Captured webhook event rows removed (ADR-89 D4).
    pub webhook_events: usize,
    /// Webhook delivery rows removed (ADR-89 D4).
    pub webhook_deliveries: usize,
}

impl CredentialWipe {
    /// Every row removed across all credential tables.
    #[must_use]
    pub fn total(&self) -> usize {
        self.api_keys + self.webhook_endpoints + self.webhook_events + self.webhook_deliveries
    }
}

/// The credential tables, in delete order: deliveries and events
/// before the registry they reference, so a future foreign key
/// between them cannot refuse the wipe.
const CREDENTIAL_TABLES: [&str; 4] = [
    "webhook_deliveries",
    "webhook_events",
    "webhook_endpoints_local",
    "api_keys",
];

/// Delete every credential row from `conn` — `api_keys`, the local
/// webhook registry, and the webhook event/delivery tables —
/// returning the per-table counts. Zero for a table that is absent
/// (a pre-migration backup) or already empty. See the module doc
/// for why copies are stripped rather than revoked: a copy that
/// travels must carry nothing, while revocation is the live
/// install's own act (rotation).
pub fn wipe_credentials(conn: &mut Connection) -> Result<CredentialWipe, PlatformError> {
    let mut present: Vec<&str> = Vec::new();
    for table in CREDENTIAL_TABLES {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master \
             WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        )?;
        if exists {
            present.push(table);
        }
    }
    if present.is_empty() {
        return Ok(CredentialWipe::default());
    }
    // Before the deletes, on this connection: secure_delete zeroes
    // the freed pages instead of leaving credential bytes in the
    // freelist of a file that is about to travel.
    conn.pragma_update(None, "secure_delete", "ON")?;
    let wiped = {
        let tx = conn.transaction()?;
        let mut wiped = CredentialWipe::default();
        for table in present {
            // Table names are the fixed CREDENTIAL_TABLES literals,
            // never caller input.
            let removed = tx.execute(&format!("DELETE FROM {table}"), [])?;
            match table {
                "api_keys" => wiped.api_keys = removed,
                "webhook_endpoints_local" => wiped.webhook_endpoints = removed,
                "webhook_events" => wiped.webhook_events = removed,
                _ => wiped.webhook_deliveries = removed,
            }
        }
        tx.commit()?;
        wiped
    };
    // Fold the deletes into the main file and truncate the WAL, so
    // the sidecar cannot carry a row beside the stripped copy.
    // A non-WAL database answers the checkpoint as a no-op row.
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        row.get::<_, i64>(0)
    });
    Ok(wiped)
}

/// [`wipe_credentials`] returning the total row count — the
/// original ADR-87 name and shape, kept for the existing snapshot
/// arms. New callers should prefer [`wipe_credentials`] and its
/// per-table counts.
pub fn wipe_api_keys(conn: &mut Connection) -> Result<usize, PlatformError> {
    Ok(wipe_credentials(conn)?.total())
}

/// [`wipe_credentials`] on the database file at `path`, opened for
/// the wipe and closed before returning — the form snapshot arms
/// that hold a path rather than a connection use. For database
/// COPIES (snapshots, staged candidates), never a live database
/// other connections hold open: empty WAL sidecars the wipe's
/// checkpoint leaves beside the copy are removed so the stripped
/// file travels alone.
pub fn wipe_credentials_in_file(path: &Path) -> Result<CredentialWipe, PlatformError> {
    let wiped = {
        let mut conn = Connection::open(path)?;
        wipe_credentials(&mut conn)?
    };
    let wal = sidecar(path, "-wal");
    if std::fs::metadata(&wal).is_ok_and(|m| m.len() == 0) {
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(sidecar(path, "-shm"));
    }
    Ok(wiped)
}

/// [`wipe_credentials_in_file`] returning the total row count —
/// the original ADR-87 name and shape, kept for the existing
/// snapshot arms.
pub fn wipe_api_keys_in_file(path: &Path) -> Result<usize, PlatformError> {
    Ok(wipe_credentials_in_file(path)?.total())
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
    wipe_credentials(destination)?;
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
