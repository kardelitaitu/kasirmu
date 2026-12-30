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

// Direct `volume_dir` asserts. The live `get_disk_space` tests above are all
// relative to the working directory, so a `volume_dir` that always answered
// "." would measure the same volume and pass every one of them; pinning the
// resolved path itself, against a scratch directory elsewhere, is what
// separates "nearest existing ancestor" from "wherever the process happens
// to be standing".
#[test]
fn volume_dir_resolves_to_nearest_existing_ancestor() {
    let dir = tempfile::Builder::new()
        .prefix("kasirmu_storage_")
        .tempdir()
        .expect("create scratch dir");
    let root = dir.path();

    // An existing directory resolves to itself.
    assert_eq!(volume_dir(root), root);

    // An existing file resolves to itself: the platform query measures the
    // volume holding the file, so no parent step is needed or wanted.
    let file = root.join("kasir.db");
    std::fs::write(&file, b"x").expect("write existing file");
    assert_eq!(volume_dir(&file), file.as_path());

    // A missing leaf — the not-yet-created backup destination — resolves to
    // its existing parent.
    assert_eq!(volume_dir(&root.join("not-created-yet.db")), root);

    // Several missing components resolve to the nearest existing ancestor,
    // however deep the missing tail is.
    assert_eq!(
        volume_dir(&root.join("fresh").join("tenant").join("export.db")),
        root
    );

    // The empty path and a bare missing relative name both mean the current
    // directory's volume; neither may reach the platform query as "".
    assert_eq!(volume_dir(Path::new("")), Path::new("."));
    assert_eq!(
        volume_dir(Path::new("definitely-not-created-kasirmu-probe.db")),
        Path::new(".")
    );

    // The filesystem root is its own volume directory.
    assert_eq!(volume_dir(Path::new("/")), Path::new("/"));
}

#[test]
fn test_get_disk_space_empty_path_uses_current_volume() {
    let cwd = std::env::current_dir().unwrap();
    let res = get_disk_space(Path::new(""));
    assert!(
        res.is_ok(),
        "an empty path must resolve to the current volume, got {res:?}"
    );
    assert_eq!(
        res.unwrap().total_bytes,
        get_disk_space(&cwd).unwrap().total_bytes
    );
}

// The threshold decision, pinned at its boundary: strictly below 500 MiB is
// low, exactly at the threshold is not. The error arm pins the current
// fail-open behaviour (an unmeasurable volume reads as not low) as a
// characterization of what the code does today, not as an endorsement:
// `is_storage_low` currently has no caller outside this crate, and whoever
// wires it up should decide deliberately whether unmeasurable should warn.
#[test]
fn storage_low_decision_pins_threshold_boundary_and_fail_open() {
    let measured = |available_bytes| {
        storage_is_low(Ok(DiskSpace {
            available_bytes,
            total_bytes: LOW_STORAGE_THRESHOLD_BYTES * 4,
        }))
    };

    assert!(measured(0), "an empty volume is low");
    assert!(
        measured(LOW_STORAGE_THRESHOLD_BYTES - 1),
        "one byte below the threshold is low"
    );
    assert!(
        !measured(LOW_STORAGE_THRESHOLD_BYTES),
        "exactly at the threshold is not low"
    );
    assert!(
        !measured(LOW_STORAGE_THRESHOLD_BYTES + 1),
        "one byte above the threshold is not low"
    );

    assert!(
        !storage_is_low(Err("statvfs failed".to_string())),
        "current fail-open behaviour: an unmeasurable volume reads as not low"
    );
}

// A NUL-byte path cannot exist, so without an explicit refusal the
// nearest-existing-ancestor resolution silently measures a different
// directory than the caller named — a backup preflight would green-light
// a volume the write can never reach. The query must refuse, and the
// refusal is an `Err`, never an `Ok` of zero bytes: zero available reads
// as a full disk, zero total poisons any ratio a caller computes, and
// `is_storage_low` fail-open rests on failure arriving as `Err`.
#[cfg(unix)]
#[test]
fn nul_byte_path_is_refused_not_measured_at_an_ancestor() {
    use std::os::unix::ffi::OsStringExt;

    let path = PathBuf::from(std::ffi::OsString::from_vec(
        b"/fixtures/kasir\0db".to_vec(),
    ));

    match get_disk_space(&path) {
        Err(reason) => assert!(
            reason.contains("NUL byte"),
            "the reason must name the NUL byte, got: {reason}"
        ),
        Ok(space) => panic!("a NUL-byte path must not report a measurement, got {space:?}"),
    }
}

// The `statvfs` outcome decision: success multiplies blocks by fragment
// size, failure is an `Err` naming the OS error -- never a fabricated
// zero-byte measurement, which would read as a full disk and refuse the
// backup preflight this query feeds. The multiplication saturates: on an
// enormous volume a wrapping product would report near-zero available
// bytes and trip the low-storage refusal on a disk that is anything but
// full. A stale errno left over from an earlier call must not turn a
// successful query into a failure.
#[cfg(unix)]
#[test]
fn statvfs_outcome_saturates_and_refuses_failure() {
    let space = space_from_statvfs(
        0,
        250,
        1_000,
        4096,
        std::io::Error::from_raw_os_error(libc::EIO),
    )
    .expect("a successful statvfs measures whatever errno was left over");
    assert_eq!(space.available_bytes, 250 * 4096);
    assert_eq!(space.total_bytes, 1_000 * 4096);

    let huge = space_from_statvfs(
        0,
        u64::MAX,
        u64::MAX,
        4096,
        std::io::Error::from_raw_os_error(0),
    )
    .expect("an enormous volume still measures");
    assert_eq!(
        huge.available_bytes,
        u64::MAX,
        "available bytes saturate instead of wrapping to near zero"
    );
    assert_eq!(huge.total_bytes, u64::MAX, "total bytes saturate too");

    // Saturation is per-field: a merely large total must not poison a
    // small available count, or vice versa.
    let mixed = space_from_statvfs(0, 3, u64::MAX, 4096, std::io::Error::from_raw_os_error(0))
        .expect("mixed magnitudes measure");
    assert_eq!(mixed.available_bytes, 3 * 4096);
    assert_eq!(mixed.total_bytes, u64::MAX);

    match space_from_statvfs(
        -1,
        0,
        0,
        4096,
        std::io::Error::new(std::io::ErrorKind::NotFound, "volume vanished mid-query"),
    ) {
        Err(reason) => {
            assert!(
                reason.contains("statvfs failed"),
                "the reason must name the failed query, got: {reason}"
            );
            assert!(
                reason.contains("volume vanished mid-query"),
                "the reason must carry the underlying OS error, got: {reason}"
            );
        }
        Ok(space) => panic!("a failed statvfs must not fabricate a measurement, got {space:?}"),
    }
}

// Callers hand `get_disk_space` an existing FILE as often as a directory:
// the diagnostics and health paths pass the database path itself. The
// volume holding that file must measure, and it must be the same volume
// its directory reports. The filesystem root is the other boundary
// shape: it is its own volume directory and must measure directly.
#[test]
fn existing_file_and_root_measure_their_volumes() {
    let dir = tempfile::Builder::new()
        .prefix("kasirmu_storage_")
        .tempdir()
        .expect("create scratch dir");
    let file = dir.path().join("kasir.db");
    std::fs::write(&file, b"db").expect("write existing file");

    let from_file = get_disk_space(&file).expect("an existing file measures its volume");
    let from_dir = get_disk_space(dir.path()).expect("its directory measures");
    assert_eq!(
        from_file.total_bytes, from_dir.total_bytes,
        "a file and its directory live on the same volume"
    );
    assert!(from_file.available_bytes <= from_file.total_bytes);

    let root = get_disk_space(Path::new("/")).expect("the root measures its volume");
    assert!(root.total_bytes > 0, "the root volume has a size");
    assert!(root.available_bytes <= root.total_bytes);
}

// Dot-component shapes of `volume_dir`: "." and ".." exist, so they are
// their own volume directories, and a missing leaf under either resolves
// back to the dot component itself -- never to "" (which the platform
// query would refuse) and never past it to some other ancestor. A missing
// absolute path resolves to the root, the last existing ancestor.
#[test]
fn volume_dir_dot_components_and_missing_absolute_path() {
    assert_eq!(volume_dir(Path::new(".")), Path::new("."));
    assert_eq!(
        volume_dir(Path::new("./definitely-not-created-kasirmu-probe.db")),
        Path::new(".")
    );
    assert_eq!(volume_dir(Path::new("..")), Path::new(".."));
    assert_eq!(
        volume_dir(Path::new("../definitely-not-created-kasirmu-probe.db")),
        Path::new("..")
    );
    assert_eq!(
        volume_dir(Path::new("/definitely-not-created-kasirmu-probe/export.db")),
        Path::new("/")
    );
}

// The public fail-open pin: `is_storage_low` on a path that cannot be
// measured at all (a NUL byte is refused by `get_disk_space`) reads as
// not low. This characterizes the current behaviour through the public
// API, matching the decision-level pin above; it is not an endorsement,
// and whoever wires `is_storage_low` up should decide deliberately
// whether unmeasurable should warn instead.
#[cfg(unix)]
#[test]
fn is_storage_low_on_unmeasurable_path_reads_not_low() {
    use std::os::unix::ffi::OsStringExt;

    let path = PathBuf::from(std::ffi::OsString::from_vec(
        b"/fixtures/kasir\0db".to_vec(),
    ));
    assert!(
        !is_storage_low(&path),
        "current fail-open behaviour: an unmeasurable volume reads as not low"
    );
}

// A symlink-loop ancestor can never be written through, so measuring the
// nearest existing ancestor above it answers for a different directory
// than the caller named -- the same wrong-volume green-light the NUL-byte
// refusal exists to prevent. The resolution must stop at the unusable
// candidate so the platform query fails and the caller sees an Err.
#[cfg(unix)]
#[test]
fn volume_dir_stops_at_symlink_loop_ancestor() {
    let dir = tempfile::Builder::new()
        .prefix("kasirmu_storage_")
        .tempdir()
        .expect("create scratch dir");
    let link = dir.path().join("loop");
    std::os::unix::fs::symlink(&link, &link).expect("symlink loop");
    let dest = link.join("export.db");

    assert_eq!(
        volume_dir(&dest),
        dest.as_path(),
        "resolution must stop at the unusable candidate, not walk past it"
    );
    assert!(
        get_disk_space(&dest).is_err(),
        "a destination under a symlink loop must not report a measurement"
    );
}

// The walk-up is only for components that do not exist yet. A missing leaf
// under an existing FILE still resolves to that file (its volume is the
// answer, and the write itself will fail on its own terms), so the
// unusable-ancestor stop must not swallow the not-yet-created shapes.
#[test]
fn volume_dir_missing_leaf_under_existing_file_resolves_to_file() {
    let dir = tempfile::Builder::new()
        .prefix("kasirmu_storage_")
        .tempdir()
        .expect("create scratch dir");
    let file = dir.path().join("kasir.db");
    std::fs::write(&file, b"db").expect("write existing file");
    assert_eq!(volume_dir(&file.join("export.db")), file.as_path());
}

// A positive statvfs return is not success: the call returns 0 or -1, and
// reading any other value as a measurement would fabricate disk space from
// an uninitialised buffer.
#[cfg(unix)]
#[test]
fn statvfs_positive_return_is_an_error_not_a_measurement() {
    let verdict = space_from_statvfs(
        1,
        250,
        1_000,
        4096,
        std::io::Error::from_raw_os_error(libc::EIO),
    );
    assert!(
        verdict.is_err(),
        "a positive statvfs return must not fabricate a measurement, got {verdict:?}"
    );
}

// The platform query must read the statvfs fields it claims to: total is
// f_blocks and available is f_bavail (blocks available to an unprivileged
// caller), both scaled by f_frsize. The neighbouring fields are plausible
// wrong answers no live assertion above can tell apart -- f_bfree counts
// reserved blocks the caller cannot use, so a backup preflight reading it
// green-lights a write the volume will refuse, and f_bsize is the
// preferred I/O size, not the block unit (on the development Mac it is
// 256x f_frsize, which would report a total 256 times the real volume
// while still satisfying available <= total). Comparing against a direct
// statvfs of the same directory pins the wiring: total is exact, and
// available is bracketed by samples taken either side of the call, with
// slack for concurrent writers, far below any reserved-block margin.
#[cfg(unix)]
#[test]
fn get_disk_space_reports_statvfs_fields_not_neighbouring_ones() {
    let dir = tempfile::Builder::new()
        .prefix("kasirmu_storage_")
        .tempdir()
        .expect("create scratch dir");

    let raw = || {
        let c_path = std::ffi::CString::new(dir.path().as_os_str().as_encoded_bytes())
            .expect("scratch path has no NUL byte");
        // SAFETY: stat is an all-zeroed buffer passed to statvfs; c_path
        // is a live NUL-terminated string for the duration of the call.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let ret = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        assert_eq!(ret, 0, "statvfs on the scratch dir must succeed");
        (
            (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64),
            (stat.f_blocks as u64).saturating_mul(stat.f_frsize as u64),
        )
    };

    let (available_before, total_before) = raw();
    let space = get_disk_space(dir.path()).expect("the scratch volume measures");
    let (available_after, total_after) = raw();

    assert_eq!(
        space.total_bytes, total_before,
        "total must be f_blocks scaled by f_frsize"
    );
    assert_eq!(space.total_bytes, total_after);

    let slack = 256 * 1024 * 1024;
    let low = available_before.min(available_after).saturating_sub(slack);
    let high = available_before.max(available_after).saturating_add(slack);
    assert!(
        (low..=high).contains(&space.available_bytes),
        "available {} must be f_bavail scaled by f_frsize, bracketed by \
         {available_before} and {available_after}",
        space.available_bytes
    );
}

// A dangling symlink is a destination that does not exist YET, but the
// volume it will be created on is its TARGET's volume, not the volume
// holding the link. `metadata` follows the link and reports NotFound, so
// a plain walk-up measures the link's parent directory: a backup
// destination symlinked onto an external drive would be preflighted
// against the internal disk -- green-lit when the external volume is
// full, refused when the internal one is. That is the same wrong-volume
// answer the NUL-byte refusal and the symlink-loop stop exist to
// prevent, reached through a shape an operator can plausibly configure.
// Resolution must follow the link (leaf or intermediate, absolute or
// relative, chained) and then walk up from the target.
#[cfg(unix)]
#[test]
fn volume_dir_follows_dangling_symlink_to_target_volume() {
    let dir = tempfile::Builder::new()
        .prefix("kasirmu_storage_")
        .tempdir()
        .expect("create scratch dir");
    let root = dir.path();
    let target_dir = root.join("target-volume");
    std::fs::create_dir(&target_dir).expect("create target dir");

    // Leaf: the destination itself is a dangling symlink.
    let leaf_link = root.join("export.db");
    std::os::unix::fs::symlink(target_dir.join("not-created.db"), &leaf_link)
        .expect("dangling leaf symlink");
    assert_eq!(
        volume_dir(&leaf_link),
        target_dir.as_path(),
        "a dangling leaf symlink resolves to its target's directory"
    );
    assert_eq!(
        get_disk_space(&leaf_link)
            .expect("the target volume measures")
            .total_bytes,
        get_disk_space(&target_dir).unwrap().total_bytes
    );

    // Intermediate: a path component is a symlink to a directory that
    // does not exist yet on the target volume.
    let dir_link = root.join("linkdir");
    std::os::unix::fs::symlink(target_dir.join("missing-dir"), &dir_link)
        .expect("dangling dir symlink");
    assert_eq!(
        volume_dir(&dir_link.join("export.db")),
        target_dir.as_path(),
        "a dangling intermediate symlink resolves through to the target"
    );

    // Relative target: resolved against the directory holding the link,
    // not against the process working directory.
    let rel_link = root.join("rel.db");
    std::os::unix::fs::symlink("target-volume/not-created2.db", &rel_link)
        .expect("relative dangling symlink");
    assert_eq!(
        volume_dir(&rel_link),
        target_dir.as_path(),
        "a relative symlink target resolves beside the link"
    );

    // Chained: a link to a dangling link still lands on the final target.
    let chain_link = root.join("chain.db");
    std::os::unix::fs::symlink(&leaf_link, &chain_link).expect("chained symlink");
    assert_eq!(
        volume_dir(&chain_link),
        target_dir.as_path(),
        "a chain of dangling symlinks resolves to the final target"
    );
}
