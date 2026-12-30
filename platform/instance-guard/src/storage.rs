//! Storage health and disk space detection across platforms.
//!
//! Provides available and total disk capacity measurement for the volume
//! containing a database or application directory, and checks against the
//! critical 500 MB threshold (docs/plans/_active/todo-beta-testing-january-2027.md §2.2).
//!
//! Key items:
//! - [`DiskSpace`] — available and total bytes on the checked volume.
//! - [`LOW_STORAGE_THRESHOLD_BYTES`] — 500 MiB floor (524,288,000 bytes).
//! - [`get_disk_space`] — platform FFI query (`GetDiskFreeSpaceExW` / `statvfs`).
//! - [`is_storage_low`] — boolean check against the 500 MiB floor.

use std::path::Path;

/// Available and total storage in bytes for a volume containing `path`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiskSpace {
    /// Available bytes to the caller on the filesystem volume.
    pub available_bytes: u64,
    /// Total bytes on the filesystem volume.
    pub total_bytes: u64,
}

/// Critical low storage threshold: 500 MiB (524,288,000 bytes).
pub const LOW_STORAGE_THRESHOLD_BYTES: u64 = 500 * 1024 * 1024;

/// Returns available and total disk space for the volume containing `path`.
///
/// A path carrying a NUL byte is refused rather than measured: no such path
/// can exist, so the nearest-existing-ancestor resolution below would
/// silently answer for a different directory than the caller named, and a
/// caller preflighting a backup destination would green-light a volume the
/// write can never reach.
pub fn get_disk_space(path: &Path) -> Result<DiskSpace, String> {
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err("invalid path for disk space query: contains a NUL byte".to_string());
    }
    imp::get_disk_space(path)
}

/// Checks whether storage on `path` is below the critical 500 MB threshold.
pub fn is_storage_low(path: &Path) -> bool {
    storage_is_low(get_disk_space(path))
}

/// The low-storage decision over an already-measured volume, split from the
/// platform query so the threshold boundary is testable without filling a
/// disk. A failed measurement reads as not low: that fail-open choice is
/// preserved exactly as it stood, not endorsed here. `is_storage_low` has no
/// caller outside this crate today, so whether an unmeasurable volume should
/// warn instead is a decision for whoever wires it up; the test pinning the
/// current behaviour says so explicitly.
fn storage_is_low(space: Result<DiskSpace, String>) -> bool {
    match space {
        Ok(space) => space.available_bytes < LOW_STORAGE_THRESHOLD_BYTES,
        Err(_) => false,
    }
}

/// Turn a finished `statvfs` call into the caller's measurement.
///
/// Split from the platform query so both arms are testable: the failure
/// arm is unreachable through the public path in a test, because
/// [`volume_dir`] hands `statvfs` an existing directory and measuring one
/// essentially never fails -- yet the arm is real (a volume unmounted or
/// erroring between the existence check and the query), and its verdict
/// is the caller's whole decision: an `Err` skips the low-storage
/// preflight, while a fabricated `Ok` of zero bytes would read as a full
/// disk and refuse the backup. The block arithmetic saturates for the
/// same reason: a wrapping multiply on an enormous volume would report
/// near-zero available bytes and trip the low-storage refusal on a disk
/// that is anything but full. `error` is read by the caller immediately
/// after the `statvfs` call and ignored on success, when it may be stale.
#[cfg(unix)]
fn space_from_statvfs(
    ret: libc::c_int,
    available_blocks: u64,
    total_blocks: u64,
    fragment_size: u64,
    error: std::io::Error,
) -> Result<DiskSpace, String> {
    if ret == 0 {
        Ok(DiskSpace {
            available_bytes: available_blocks.saturating_mul(fragment_size),
            total_bytes: total_blocks.saturating_mul(fragment_size),
        })
    } else {
        Err(format!("statvfs failed: {error}"))
    }
}

/// The directory whose volume `path` lives on — the argument both platform
/// backends below hand to their FFI call.
///
/// This used to be `path.parent().unwrap_or(path)`, which reads as "fall back to
/// the path itself when there is no parent". Both halves of it were wrong.
/// `Path::parent` answers `Some("")` for a bare relative filename, not `None`,
/// so the fallback could never fire and the empty string went to the FFI call
/// instead. And when the leaf does not exist yet — which is the normal case for
/// a backup or export destination — neither branch helps: `statvfs` fails with
/// ENOENT for a path whose last component is missing, so `get_disk_space`
/// measured nothing at all. `statvfs` needs an existing directory, so the
/// nearest existing ancestor is what the caller is actually asking for.
fn volume_dir(path: &Path) -> &Path {
    let mut candidate = path;
    loop {
        if candidate.as_os_str().is_empty() {
            return Path::new(".");
        }
        match candidate.metadata() {
            Ok(_) => return candidate,
            // Only a component that does not exist yet may be walked past:
            // its nearest existing ancestor is the volume the destination
            // will be created on. Any other metadata failure -- a symlink
            // loop, a permission-denied ancestor -- means the named path
            // can never be written through, and walking past it would
            // measure a different directory than the caller named (the
            // wrong-volume green-light the NUL-byte refusal in
            // `get_disk_space` exists to prevent). Stop at the unusable
            // candidate so the platform query fails and the caller sees
            // an `Err` instead of a fabricated measurement.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                match candidate.parent() {
                    Some(parent) => candidate = parent,
                    None => return Path::new("."),
                }
            }
            Err(_) => return candidate,
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::DiskSpace;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    // SAFETY: the declarations below only NAME four Win32 symbols from kernel32; a
    // declaration has no body and cannot execute, so there is nothing here to be unsound.
    // The two `unsafe` obligations that DO matter sit at the call site further down (the
    // null-terminated wide buffer and the four out-pointers), each carrying its own SAFETY
    // note. `#[link(name = "kernel32")]` is the required MSVC import directive and is
    // correct on every Windows target this crate builds for.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }

    pub fn get_disk_space(path: &Path) -> Result<DiskSpace, String> {
        let dir = super::volume_dir(path);
        let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
        wide.push(0);

        let mut available: u64 = 0;
        let mut total: u64 = 0;
        let mut total_free: u64 = 0;

        // SAFETY: wide is a null-terminated UTF-16 string; out pointers are valid stack references.
        let ret = unsafe {
            GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut total_free)
        };

        if ret != 0 {
            Ok(DiskSpace {
                available_bytes: available,
                total_bytes: total,
            })
        } else {
            let err = std::io::Error::last_os_error();
            Err(format!("GetDiskFreeSpaceExW failed: {err}"))
        }
    }
}

#[cfg(unix)]
mod imp {
    use super::DiskSpace;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn get_disk_space(path: &Path) -> Result<DiskSpace, String> {
        let dir = super::volume_dir(path);
        let c_path = CString::new(dir.as_os_str().as_bytes())
            .map_err(|e| format!("invalid path for statvfs: {e}"))?;

        // SAFETY: stat is an all-zeroed buffer passed to statvfs; c_path is a null-terminated C string.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let ret = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };

        super::space_from_statvfs(
            ret,
            stat.f_bavail as u64,
            stat.f_blocks as u64,
            stat.f_frsize as u64,
            std::io::Error::last_os_error(),
        )
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use super::DiskSpace;
    use std::path::Path;

    pub fn get_disk_space(_path: &Path) -> Result<DiskSpace, String> {
        Ok(DiskSpace {
            available_bytes: u64::MAX,
            total_bytes: u64::MAX,
        })
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
