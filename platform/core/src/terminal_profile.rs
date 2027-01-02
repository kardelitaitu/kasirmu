/*
last audited 25-07-26 by RSA-Agent (platform-core slice E: terminal_profile verified)
crate: platform-core | status: SAFE | lint: CLEAN
findings: clean typed kiosk-profile persistence (save/load/ensure-default); PC-1 INFO: filename interpolates terminal_id without sanitization (line 173) - same hardening note as manager.rs store paths; ids UUID-minted in normal flows
next: none | perf: N/A
PC-1 remains INFO and is deliberately NOT closed by sanitising here:
profile_path (terminal_profile.rs:187) joins format!("{terminal_id}.json")
with no filter, so a traversal-shaped id ("../x", an absolute path, a
separator) would escape terminal_profiles/. It is unreachable today because
the only production callers - kasirmu-bridge get_hardware_settings
(settings.rs:327) and set_hardware_settings_scoped (settings.rs:704), plus
platform-startup hardware.rs:143 - pass the
terminal_id held in AppState, which is set at startup from the registered
terminal row (UUID-minted), never from renderer input. Recorded rather than
hardened so the invariant that keeps it unreachable (ids are DB-minted) is
explicit; if a caller ever accepts a terminal id from IPC, sanitise at the
edge before this function.
*/
//! Per-terminal hardware profile — stores printer, scanner, scale, and
//! local preference configuration in per-terminal JSON files under
//! `terminal_profiles/`.
//!
//! ## File layout
//!
//! ```text
//! {app_data_dir}/terminal_profiles/
//!   ├── terminal-001.json
//!   ├── terminal-002.json
//!   └── unknown.json
//! ```
//!
//! ## Crash-safe writes (ADR #22)
//!
//! Every save uses write-to-temp-then-atomic-rename:
//! 1. Write to `<path>.tmp`
//! 2. Rename old → `<path>.bak` (best-effort backup)
//! 3. Rename `<path>.tmp` → `<path>` (atomic on most filesystems)
//! 4. Remove `<path>.bak` on success
//!
//! If the process crashes mid-write, either the original or the new
//! profile survives — never a partial write.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::PlatformError;

/// Per-terminal hardware and local-preference configuration stored in
/// `terminal_profiles/<id>.json`.
///
/// Missing fields in existing (pre-expansion) JSON files fall back to
/// serde defaults so old profiles are forward-compatible.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TerminalProfile {
    /// Printer connection type: `"network"`, `"usb"`, `"serial"`, `"auto"`.
    #[serde(default = "default_printer_connection")]
    pub printer_connection: String,

    /// Printer device path or IP address.
    #[serde(default)]
    pub printer_device_path: String,

    /// Printer paper size: `"58"`, `"80"`, `"a4"`, `"letter"`.
    #[serde(default = "default_printer_paper_size")]
    pub printer_paper_size: String,

    /// Selected scanner device ID.
    #[serde(default)]
    pub scanner_device_id: String,

    /// Scanner input mode: `"auto"`, `"keyboard"`, `"serial"`.
    #[serde(default = "default_scanner_input_mode")]
    pub scanner_input_mode: String,

    // ── Scale (ADR #22 Phase 2) ──────────────────────────────
    /// Scale connection type: `"serial"`, `"usb"`, `"none"`.
    #[serde(default = "default_scale_connection")]
    pub scale_connection: String,

    /// Scale device path (e.g. `/dev/ttyUSB0`, `COM3`).
    #[serde(default)]
    pub scale_device_path: String,

    /// Scale baud rate (default 9600).
    #[serde(default = "default_scale_baud_rate")]
    pub scale_baud_rate: u32,

    /// Zero the scale automatically on boot.
    #[serde(default = "default_scale_zero_on_boot")]
    pub scale_zero_on_boot: bool,

    // ── Kitchen printer ───────────────────────────────────
    /// Kitchen printer connection type: `"network"`, `"usb"`, `"serial"`, `"disabled"`.
    #[serde(default = "default_kitchen_printer_connection")]
    pub kitchen_printer_connection: String,

    /// Kitchen printer device path or IP address.
    #[serde(default)]
    pub kitchen_printer_device_path: String,

    // ── Local preferences ────────────────────────────────────
    /// Sound volume percentage (0–100, default 80).
    #[serde(default = "default_sound_volume")]
    pub sound_volume: u32,

    /// Dark mode enabled.
    #[serde(default)]
    pub dark_mode: bool,

    /// Scale auto-zero after each transaction.
    #[serde(default = "default_scale_auto_zero")]
    pub scale_auto_zero: bool,

    // ── Schema version for forward-compatible evolution ──────────
    /// Schema version of this profile (incremented when fields are
    /// added, removed, or renamed). Starts at 1.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
}

fn default_printer_connection() -> String {
    "auto".into()
}

fn default_printer_paper_size() -> String {
    "80".into()
}

fn default_scanner_input_mode() -> String {
    "auto".into()
}

fn default_scale_connection() -> String {
    "none".into()
}

fn default_scale_baud_rate() -> u32 {
    9600
}

fn default_scale_zero_on_boot() -> bool {
    false
}

fn default_sound_volume() -> u32 {
    80
}

fn default_kitchen_printer_connection() -> String {
    "disabled".into()
}

fn default_schema_version() -> u32 {
    1
}

fn default_scale_auto_zero() -> bool {
    true
}

impl Default for TerminalProfile {
    fn default() -> Self {
        Self {
            printer_connection: default_printer_connection(),
            printer_device_path: String::default(),
            printer_paper_size: default_printer_paper_size(),
            scanner_device_id: String::default(),
            scanner_input_mode: default_scanner_input_mode(),
            scale_connection: default_scale_connection(),
            scale_device_path: String::default(),
            scale_baud_rate: default_scale_baud_rate(),
            scale_zero_on_boot: default_scale_zero_on_boot(),
            kitchen_printer_connection: default_kitchen_printer_connection(),
            kitchen_printer_device_path: String::default(),
            schema_version: default_schema_version(),
            sound_volume: default_sound_volume(),
            dark_mode: false,
            scale_auto_zero: default_scale_auto_zero(),
        }
    }
}

impl TerminalProfile {
    /// Build the filesystem path for a terminal's profile.
    ///
    /// Returns `<base_dir>/terminal_profiles/<terminal_id>.json`.
    pub fn profile_path(base_dir: &Path, terminal_id: &str) -> PathBuf {
        // Terminal ids normally come from the UUID-minted database row, but this
        // public helper also serves recovery tooling. Keep malformed ids as a
        // filename under the profile directory rather than allowing traversal.
        // Encode disallowed bytes instead of replacing them: replacement would
        // make distinct IDs (for example `a/b` and `a_b`) collide. The `~HH`
        // form is injective because `~` itself is encoded.
        let mut safe_id = String::with_capacity(terminal_id.len());
        for byte in terminal_id.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
                safe_id.push(byte as char);
            } else {
                use std::fmt::Write as _;
                write!(&mut safe_id, "~{byte:02X}").expect("writing to String cannot fail");
            }
        }
        base_dir
            .join("terminal_profiles")
            .join(format!("{safe_id}.json"))
    }

    /// Load a profile from disk. Returns `Ok(Some(profile))` if the file
    /// exists, `Ok(None)` if the file is missing (caller should use
    /// defaults), or `Err` on read/parse failure.
    pub fn load(path: &Path) -> Result<Option<Self>, PlatformError> {
        match Self::load_file(path) {
            Ok(Some(profile)) => Ok(Some(profile)),
            Ok(None) => Self::load_backup(path),
            Err(primary_error) => match Self::load_backup(path) {
                Ok(Some(profile)) => Ok(Some(profile)),
                Ok(None) | Err(_) => Err(primary_error),
            },
        }
    }

    fn load_backup(path: &Path) -> Result<Option<Self>, PlatformError> {
        let backup_path = path.with_extension("bak");
        let profile = Self::load_file(&backup_path)?;
        if profile.is_some() {
            fs::rename(&backup_path, path).map_err(|e| {
                PlatformError::Internal(format!(
                    "failed to restore terminal profile backup {}: {e}",
                    backup_path.display()
                ))
            })?;
        }
        Ok(profile)
    }

    fn load_file(path: &Path) -> Result<Option<Self>, PlatformError> {
        match fs::symlink_metadata(path) {
            Ok(metadata)
                if metadata.file_type().is_symlink() || !metadata.file_type().is_file() =>
            {
                return Err(PlatformError::Internal(format!(
                    "refusing terminal profile path that is not a regular file: {}",
                    path.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(PlatformError::Internal(format!(
                    "failed to inspect terminal profile {}: {e}",
                    path.display()
                )));
            }
        }

        match fs::read_to_string(path) {
            Ok(json) => {
                // PC4: require a JSON object before the typed parse. The
                // derived Deserialize also accepts the seq form, and every
                // field has a default, so a corrupt "[]" used to load as a
                // silently-defaulted profile instead of the documented Err.
                let value: serde_json::Value = serde_json::from_str(&json).map_err(|e| {
                    PlatformError::Internal(format!(
                        "failed to parse terminal profile {}: {e}",
                        path.display()
                    ))
                })?;
                if !value.is_object() {
                    return Err(PlatformError::Internal(format!(
                        "failed to parse terminal profile {}: expected a JSON object",
                        path.display()
                    )));
                }
                let profile: TerminalProfile = serde_json::from_value(value).map_err(|e| {
                    PlatformError::Internal(format!(
                        "failed to parse terminal profile {}: {e}",
                        path.display()
                    ))
                })?;
                Ok(Some(profile))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(PlatformError::Internal(format!(
                "failed to read terminal profile {}: {e}",
                path.display()
            ))),
        }
    }

    /// Save a profile to disk using three-phase commit for crash safety.
    ///
    /// 1. Write to `<path>.tmp`
    /// 2. Rename `<path>` → `<path>.bak` (if exists)
    /// 3. Rename `<path>.tmp` → `<path>`
    /// 4. Remove `<path>.bak`
    pub fn save(&self, path: &Path) -> Result<(), PlatformError> {
        let tmp_path = path.with_extension("tmp");
        let bak_path = path.with_extension("bak");

        // Ensure the parent chain contains no symlinked or non-directory entry
        // before creating it; otherwise a planted `terminal_profiles` link can
        // redirect profile writes outside the application data directory.
        if let Some(parent) = path.parent() {
            let mut ancestor = Some(parent);
            while let Some(current) = ancestor {
                if let Ok(metadata) = fs::symlink_metadata(current)
                    && (metadata.file_type().is_symlink() || !metadata.file_type().is_dir())
                {
                    return Err(PlatformError::Internal(format!(
                        "refusing terminal profile parent that is not a regular directory: {}",
                        current.display()
                    )));
                }
                ancestor = current.parent();
            }
            fs::create_dir_all(parent).map_err(|e| {
                PlatformError::Internal(format!(
                    "failed to create terminal profile dir {}: {e}",
                    parent.display()
                ))
            })?;
        }

        // An existing final path must be a regular file. Refuse directories and
        // other non-regular entries before creating the temp file or backup.
        // skipcq: RS-A1000 -- symlink_metadata (not metadata) is the point: a planted symlink must refuse, not resolve to its target
        if let Ok(metadata) = fs::symlink_metadata(path)
            && (metadata.file_type().is_symlink() || !metadata.file_type().is_file())
        {
            return Err(PlatformError::Internal(format!(
                "refusing terminal profile path that is not a regular file: {}",
                path.display()
            )));
        }

        // Phase 1: Write to temp file. Refuse a planted symlink or non-file
        // at the temporary path before fs::write follows it.
        // skipcq: RS-A1000 -- symlink_metadata (not metadata) is the point: a planted symlink must refuse, not resolve to its target
        if let Ok(metadata) = fs::symlink_metadata(&tmp_path)
            && (metadata.file_type().is_symlink() || !metadata.file_type().is_file())
        {
            return Err(PlatformError::Internal(format!(
                "refusing terminal profile temp path that is not a regular file: {}",
                tmp_path.display()
            )));
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| {
            PlatformError::Internal(format!("failed to serialize terminal profile: {e}"))
        })?;
        fs::write(&tmp_path, &json).map_err(|e| {
            PlatformError::Internal(format!(
                "failed to write terminal profile tmp {}: {e}",
                tmp_path.display()
            ))
        })?;

        // Phase 2: Rename existing → backup (best-effort).
        if path.exists() {
            let _ = fs::rename(path, &bak_path);
        }

        // Phase 3: Rename temp → final.
        fs::rename(&tmp_path, path).map_err(|e| {
            let _ = fs::rename(&bak_path, path);
            PlatformError::Internal(format!(
                "failed to commit terminal profile {}: {e}",
                path.display()
            ))
        })?;

        // Phase 4: Clean up backup.
        let _ = fs::remove_file(&bak_path);

        Ok(())
    }

    /// Create a default profile and save it to disk if no profile exists
    /// for the given terminal. Returns `true` if a new profile was created.
    pub fn ensure_default(base_dir: &Path, terminal_id: &str) -> Result<bool, PlatformError> {
        let path = Self::profile_path(base_dir, terminal_id);
        // skipcq: RS-A1000 -- symlink_metadata (not metadata) is the point: a planted symlink must refuse, not resolve to its target
        match fs::symlink_metadata(&path) {
            Ok(metadata)
                if metadata.file_type().is_symlink() || !metadata.file_type().is_file() =>
            {
                return Err(PlatformError::Internal(format!(
                    "refusing terminal profile path that is not a regular file: {}",
                    path.display()
                )));
            }
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(PlatformError::Internal(format!(
                    "failed to inspect terminal profile {}: {error}",
                    path.display()
                )));
            }
        }
        // A crash can leave only the last good backup. Restore it before
        // creating defaults, otherwise the first boot after the crash would
        // overwrite the recoverable profile and discard the backup.
        let backup_path = path.with_extension("bak");
        if backup_path.exists() {
            Self::load_backup(&path)?;
            return Ok(false);
        }
        let profile = TerminalProfile::default();
        profile.save(&path)?;
        Ok(true)
    }
}

#[cfg(test)]
#[path = "terminal_profile_tests.rs"]
mod tests;
