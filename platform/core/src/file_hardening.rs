//! Local file hardening for plaintext-at-rest data files.
//!
//! The local SQLite database is plaintext (SQLCipher is retired), so the
//! filesystem is the confidentiality boundary against other local users:
//! the app data directory is owner-only (0700 on Unix) and database,
//! sidecar, snapshot and backup files are owner read/write only (0600).
//! On Windows these are no-ops: the per-user profile ACL is the boundary
//! and there is no mode-bit seam to set without unsafe FFI (this crate
//! denies unsafe code); a future ACL slice belongs behind this module.

use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Restrict a directory to the owner (0700 on Unix; no-op elsewhere).
/// Missing directories are not an error.
pub fn harden_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing symlink",
            ));
        }
        match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Restrict a file to owner read/write (0600 on Unix; no-op elsewhere).
/// Missing files are not an error: sidecars may not exist yet.
pub fn harden_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing symlink",
            ));
        }
        match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn sidecar(db_path: &Path, suffix: &str) -> PathBuf {
    let mut name = db_path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Harden a database file, its journal sidecars, and its parent directory.
/// Best-effort per path; returns the first error after trying all.
pub fn harden_db_family(db_path: &Path) -> std::io::Result<()> {
    let mut first_err: Option<std::io::Error> = None;
    let mut record = |r: std::io::Result<()>| {
        if let Err(e) = r
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    };
    if let Some(parent) = db_path.parent()
        && !parent.as_os_str().is_empty()
    {
        record(harden_dir(parent));
    }
    record(harden_file(db_path));
    for suffix in ["-wal", "-shm", "-journal"] {
        record(harden_file(&sidecar(db_path, suffix)));
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Overwrite a regular file with zeros, sync, then unlink it. Refuses
/// symlinks and non-regular files so a planted link cannot redirect the
/// overwrite. Missing file is Ok (already gone).
///
/// Honest limit: on copy-on-write / wear-levelling storage the overwrite
/// is best-effort, not a forensic guarantee; it removes the plaintext
/// copy from the filesystem namespace and ordinary recovery.
pub fn secure_delete_file(path: &Path) -> std::io::Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "refusing to secure-delete non-regular file {}",
                path.display()
            ),
        ));
    }
    let len = meta.len();
    let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.seek(SeekFrom::Start(0))?;
    let zeros = [0u8; 8192];
    let mut remaining = len;
    while remaining > 0 {
        let chunk = remaining.min(zeros.len() as u64) as usize;
        file.write_all(&zeros[..chunk])?;
        remaining -= chunk as u64;
    }
    file.sync_all()?;
    drop(file); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    std::fs::remove_file(path)
}

/// One-time legacy database migration: copy old_db to new_db when the new
/// location has no database yet, verify the copy (byte length), harden
/// it, then secure-delete the legacy file and its sidecars so no second
/// plaintext copy survives. Returns true when a migration happened. When
/// new_db already exists, nothing is touched (the legacy file may be the
/// only recovery copy of a different install) and false is returned. A
/// failed copy or verification removes the partial new file and leaves
/// the legacy file in place.
pub fn migrate_legacy_db(old_db: &Path, new_db: &Path) -> std::io::Result<bool> {
    // Refuse links at both ends before copying: fs::copy follows a
    // symlink, which could import an unrelated file or overwrite its target.
    let old_meta = match std::fs::symlink_metadata(old_db) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if old_meta.file_type().is_symlink() || !old_meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "refusing to migrate non-regular legacy database {}",
                old_db.display()
            ),
        ));
    }
    if let Ok(meta) = std::fs::symlink_metadata(new_db) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "refusing to migrate over symlink destination {}",
                    new_db.display()
                ),
            ));
        }
        return Ok(false);
    }
    if new_db.exists() {
        return Ok(false);
    }
    if let Some(parent) = new_db.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
        harden_dir(parent)?;
    }
    let copied = std::fs::copy(old_db, new_db)?;
    let old_len = std::fs::metadata(old_db)?.len();
    if copied != old_len {
        let _ = std::fs::remove_file(new_db);
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("legacy db migration copy truncated: {copied} of {old_len} bytes"),
        ));
    }
    harden_file(new_db)?;
    secure_delete_file(old_db)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        secure_delete_file(&sidecar(old_db, suffix))?;
    }
    Ok(true)
}

#[cfg(test)]
#[path = "file_hardening_tests.rs"]
mod tests;
