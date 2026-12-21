use super::*;
use std::path::PathBuf;

#[test]
fn test_get_disk_space_current_dir() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let res = get_disk_space(&cwd);
    assert!(
        res.is_ok(),
        "failed to read disk space on current dir: {:?}",
        res.err()
    );
    let space = res.unwrap();
    assert!(space.total_bytes > 0, "total bytes must be > 0");
    assert!(space.available_bytes > 0, "available bytes must be > 0");
    assert!(
        space.available_bytes <= space.total_bytes,
        "available cannot exceed total"
    );
}

#[test]
fn test_threshold_constant() {
    assert_eq!(LOW_STORAGE_THRESHOLD_BYTES, 500 * 1024 * 1024);
    assert_eq!(LOW_STORAGE_THRESHOLD_BYTES, 524_288_000);
}

// `volume_dir` used to be `path.parent().unwrap_or(path)`, which hands `statvfs`
// the path itself. Three shapes break that, and all three are shapes the
// callers actually pass:
//
// 1. A bare relative name with no directory component — `create_backup_to`
//    takes the operator's destination as a `&str`, and `validate_contained_path`
//    (crates/kasirmu-bridge/src/data/helpers.rs:40) only rejects `..`; it does
//    not absolutise.
// 2. A destination that does not exist yet, which is every backup target: the
//    point of `create_backup_direct`'s preflight (crates/kasirmu-bridge/src/
//    data.rs:142) is to measure the disk BEFORE the file appears.
// 3. A directory in the path that does not exist either, e.g. a first export
//    into a fresh per-tenant folder.
//
// All three failed with ENOENT. Every caller that writes `if let Ok(space) =
// get_disk_space(target)` reads that as "skip the check" — so the backup
// preflight ran only when the destination already existed, which is the one
// case where measuring it is pointless.

#[test]
fn test_get_disk_space_bare_relative_filename() {
    let res = get_disk_space(Path::new("kasir.db"));
    assert!(
        res.is_ok(),
        "a bare relative db filename must resolve to the volume holding it, got {res:?}"
    );
    // It must be the volume of the working directory, not some other one.
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(
        res.unwrap().total_bytes,
        get_disk_space(&cwd).unwrap().total_bytes
    );
}

#[test]
fn test_get_disk_space_not_yet_created_destination() {
    let cwd = std::env::current_dir().unwrap();
    let fresh = cwd.join("definitely-not-created-yet-kasirmu-probe.backup.db");
    assert!(!fresh.exists(), "the probe destination must not exist yet");

    let res = get_disk_space(&fresh);
    assert!(
        res.is_ok(),
        "a backup destination may not exist yet, so its volume must still be readable, got {res:?}"
    );
    assert_eq!(
        res.unwrap().total_bytes,
        get_disk_space(&cwd).unwrap().total_bytes,
        "the destination's volume is the working directory's volume"
    );
}

#[test]
fn test_get_disk_space_under_a_missing_directory() {
    let cwd = std::env::current_dir().unwrap();
    let nested = cwd
        .join("no-such-dir-kasirmu-probe")
        .join("export")
        .join("data.db");
    let res = get_disk_space(&nested);
    assert!(
        res.is_ok(),
        "a path under a directory that does not exist yet must fall back to the nearest existing ancestor, got {res:?}"
    );
    assert_eq!(
        res.unwrap().total_bytes,
        get_disk_space(&cwd).unwrap().total_bytes
    );
}

// The existing live test used to pass because it probes the working directory
// itself, which always exists. That is the one shape the old code did handle.
#[test]
fn test_get_disk_space_an_existing_directory_still_works() {
    let cwd = std::env::current_dir().unwrap();
    let res = get_disk_space(&cwd);
    assert!(res.is_ok(), "an existing directory must still resolve");
    assert!(res.unwrap().total_bytes > 0);
}

#[test]
fn test_is_storage_low_live() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    // Under normal circumstances in development, disk space is >= 500 MB.
    let is_low = is_storage_low(&cwd);
    let space = get_disk_space(&cwd).unwrap();
    assert_eq!(is_low, space.available_bytes < LOW_STORAGE_THRESHOLD_BYTES);
}
