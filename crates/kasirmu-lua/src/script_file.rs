//! The script-file read door: capped, regular-file-only reads for
//! [`LuaRuntime::load_file`](crate::LuaRuntime::load_file),
//! `load_file_in_env`, and `load_dir` (through `load_file`), plus
//! `load_dir` itself, whose aggregate caps live here with the
//! per-file read they bound.

use std::path::Path;

use crate::{
    LuaError, LuaRuntime, MAX_LOAD_DIR_ENTRIES, MAX_LOAD_DIR_FILES, MAX_LOAD_DIR_TOTAL_BYTES,
    MAX_SCRIPT_FILE_SIZE, run_atomic,
};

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

impl LuaRuntime {
    /// Load all `.lua` files from a directory (non-recursive).
    /// The extension match is case-insensitive (`.LUA`/`.Lua`
    /// load too): on the case-insensitive filesystems merchants
    /// copy plugin folders from, an uppercase extension is the
    /// same script kind, and skipping it silently behind an
    /// `Ok(())` would leave its hooks absent while the load
    /// reports success.
    ///
    /// The set is aggregate-bounded (scanned entries, script
    /// files, total script bytes; see `MAX_LOAD_DIR_ENTRIES`):
    /// past a cap the load refuses whole before any file loads,
    /// never truncating the excess behind an `Ok(())`. The whole
    /// call also shares one load budget (instruction cap and
    /// wall-clock deadline): one call is one invocation, so the
    /// per-file guards nest inside it instead of each file
    /// starting a fresh budget.
    ///
    /// An absent directory is a healthy no-scripts install and
    /// loads nothing; a present-but-broken one (a dangling
    /// symlink, an unreadable entry) errors instead of silently
    /// loading zero or fewer scripts behind an `Ok(())`.
    ///
    /// All-or-nothing w.r.t. top-level definitions: if any file
    /// fails, globals are restored to their pre-`load_dir` state,
    /// so an earlier file's hooks do not stay live behind an `Err`.
    /// (The old shape stopped at the failing file and kept whatever
    /// alphabetically-earlier files had defined — partial state
    /// behind an error, with no production caller relying on it;
    /// the plugin manager loads per-plugin via
    /// [`load_file_in_env`](LuaRuntime::load_file_in_env) and aborts
    /// on error.) Same rollback boundary as
    /// [`load_str`](LuaRuntime::load_str).
    pub fn load_dir(&self, dir: impl AsRef<Path>) -> Result<(), LuaError> {
        let dir = dir.as_ref();
        // Absent is a healthy no-scripts install; present but
        // broken is not. `Path::exists` follows symlinks, so a
        // dangling-symlink root read as absent and reported
        // `Ok(())` with zero scripts loaded -- every hook
        // silently absent behind a successful load. Judge the
        // entry itself (`symlink_metadata`): only a genuinely
        // absent path is the healthy case, anything else that
        // cannot be read (dangling target, unreadable parent)
        // errors from `read_dir` below or here.
        match std::fs::symlink_metadata(dir) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(LuaError::Load(format!("read dir {dir:?}: {e}"))),
        }
        self.load_dir_capped(
            dir,
            MAX_LOAD_DIR_ENTRIES,
            MAX_LOAD_DIR_FILES,
            MAX_LOAD_DIR_TOTAL_BYTES,
        )
    }

    /// [`load_dir`](LuaRuntime::load_dir) with explicit aggregate
    /// caps, split out so tests can pin each boundary without
    /// materialising a thousand entries or 64 MiB of scripts (the
    /// plugin loader's `load_plugins_capped` shape). Every cap
    /// refuses whole, before any file loads, so nothing is live
    /// behind the `Err`.
    pub(crate) fn load_dir_capped(
        &self,
        dir: &Path,
        max_entries: usize,
        max_files: usize,
        max_total_bytes: u64,
    ) -> Result<(), LuaError> {
        // One load budget for the whole set, held from the scan
        // through the last file: without it every file's own
        // `load_guard` started fresh, so the file cap still
        // allowed 128 instruction caps and 128 deadlines of
        // startup work behind one call. Nested guards share the
        // outermost counter and the tightest deadline, so the
        // per-file guards below can only tighten this one.
        let _guard = self.load_guard();
        // Entry errors propagate: silently skipping an unreadable
        // entry is a script that never loads behind an `Ok(())`.
        // The scan counts as it goes and refuses past the entry
        // cap instead of collecting an unbounded directory first.
        let mut scanned = 0usize;
        let mut entries = Vec::new();
        for entry in
            std::fs::read_dir(dir).map_err(|e| LuaError::Load(format!("read dir {dir:?}: {e}")))?
        {
            let entry = entry.map_err(|e| LuaError::Load(format!("read dir {dir:?}: {e}")))?;
            scanned += 1;
            if scanned > max_entries {
                return Err(LuaError::Load(format!(
                    "read dir {dir:?}: more than {max_entries} entries"
                )));
            }
            if entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lua"))
            {
                if entries.len() >= max_files {
                    return Err(LuaError::Load(format!(
                        "read dir {dir:?}: more than {max_files} script files"
                    )));
                }
                entries.push(entry);
            }
        }
        entries.sort_by_key(|e| e.file_name());

        // Aggregate size is judged before any file loads, on the
        // followed metadata `load_file` will judge again per file
        // (a dangling symlink errors here exactly as it would
        // there; a FIFO or directory counts ~0 and still refuses
        // as non-regular at its own door).
        let mut total_bytes = 0u64;
        for entry in &entries {
            let path = entry.path();
            let meta = std::fs::metadata(&path)
                .map_err(|e| LuaError::Load(format!("read {path:?}: {e}")))?;
            total_bytes = total_bytes.saturating_add(meta.len());
            if total_bytes > max_total_bytes {
                return Err(LuaError::Load(format!(
                    "read dir {dir:?}: scripts exceed {max_total_bytes} total bytes"
                )));
            }
        }

        let globals = self.lua.globals();
        run_atomic(&globals, || {
            for entry in &entries {
                self.load_file(entry.path())?;
            }
            Ok(())
        })
    }
}
