//! The script-file read door: capped, regular-file-only reads for
//! [`LuaRuntime::load_file`](crate::LuaRuntime::load_file),
//! `load_file_in_env`, and `load_dir` (through `load_file`).

use std::path::Path;

use crate::{LuaError, MAX_SCRIPT_FILE_SIZE};

/// Read a script file with the [`MAX_SCRIPT_FILE_SIZE`] cap and a
/// regular-file refusal, before any of it executes.
///
/// Metadata is checked before opening, and the opened handle is
/// re-checked after a non-blocking open: opening a FIFO blocks
/// until a writer appears, so a FIFO swapped in between the
/// metadata check and a plain open would hang the load forever
/// before any budget guard runs. The bounded `take` read then
/// caps host allocation even if the file grows between the checks
/// and the read, and invalid UTF-8 refuses as a load error
/// instead of being lossy-decoded into something executable.
pub(crate) fn read_script_file(path: &Path) -> Result<String, LuaError> {
    let meta =
        std::fs::metadata(path).map_err(|e| LuaError::Load(format!("read {path:?}: {e}")))?;
    if !meta.is_file() {
        return Err(LuaError::Load(format!("read {path:?}: not a regular file")));
    }
    if meta.len() > MAX_SCRIPT_FILE_SIZE {
        return Err(LuaError::Load(format!(
            "read {path:?}: exceeds maximum script file size ({MAX_SCRIPT_FILE_SIZE} bytes)"
        )));
    }
    let file = open_script_file(path)?;
    read_opened_script_file(path, file)
}

/// Open a script file read-only without ever blocking in `open`.
///
/// On Unix a plain `File::open` of a FIFO waits for a writer, so a
/// FIFO swapped in after `read_script_file`'s metadata check would
/// hang the load before the opened-handle refusal in
/// `read_opened_script_file` could run. `O_NONBLOCK` makes the
/// open return immediately; for regular files the flag has no
/// effect on reads. The flag value is spelled per-OS because this
/// crate carries no `libc` dependency, mirroring the plugin
/// loader's `open_without_blocking`; unlisted Unixes fall back to
/// a plain open and rely on the pre-open metadata check.
pub(crate) fn open_script_file(path: &Path) -> Result<std::fs::File, LuaError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NONBLOCK: i32 = 0x0004;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NONBLOCK: i32 = 0o4000;
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly",
            target_os = "linux",
            target_os = "android"
        )))]
        const O_NONBLOCK: i32 = 0;
        options.custom_flags(O_NONBLOCK);
    }
    options
        .open(path)
        .map_err(|e| LuaError::Load(format!("read {path:?}: {e}")))
}

/// Read an opened script file with the [`MAX_SCRIPT_FILE_SIZE`] cap.
///
/// The regular-file and size rules are judged on the opened
/// handle, not the path: that is the file that will actually be
/// read, so a swap after the pre-open metadata check cannot
/// smuggle in a FIFO, device, or oversized file.
pub(crate) fn read_opened_script_file(
    path: &Path,
    file: std::fs::File,
) -> Result<String, LuaError> {
    use std::io::Read as _;

    let meta = file
        .metadata()
        .map_err(|e| LuaError::Load(format!("read {path:?}: {e}")))?;
    if !meta.is_file() {
        return Err(LuaError::Load(format!("read {path:?}: not a regular file")));
    }
    if meta.len() > MAX_SCRIPT_FILE_SIZE {
        return Err(LuaError::Load(format!(
            "read {path:?}: exceeds maximum script file size ({MAX_SCRIPT_FILE_SIZE} bytes)"
        )));
    }
    let mut bytes = Vec::new();
    file.take(MAX_SCRIPT_FILE_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| LuaError::Load(format!("read {path:?}: {e}")))?;
    if bytes.len() as u64 > MAX_SCRIPT_FILE_SIZE {
        return Err(LuaError::Load(format!(
            "read {path:?}: exceeds maximum script file size ({MAX_SCRIPT_FILE_SIZE} bytes)"
        )));
    }
    String::from_utf8(bytes).map_err(|e| LuaError::Load(format!("read {path:?}: {e}")))
}
