//! Health-check command bodies (startup smoke test and About dialog).
//!
//! Wave F: extracted from `apps/desktop-tauri/src/commands/health.rs`.
//! The runtime host probes (`std::env::var` COMPUTERNAME/HOSTNAME and the
//! `UdpSocket` local-IP trick) moved VERBATIM — plain std, headless-safe.
//! The compile-time identity fields are the one deliberate restructure:
//! `env!`/`option_env!` resolve per-crate, so they stay evaluated in the
//! desktop shim and are threaded here as extra parameters — a byte-identical
//! wire shape (`name` would otherwise answer `"kasirmu-bridge"` post-move).
//! The scoped variants keep the resolve-then-delegate shape (no permission
//! gate on any health command).

use std::path::Path;

use serde::Serialize;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const COMPUTERNAME_ENV: &str = "COMPUTERNAME";
const HOSTNAME_ENV: &str = "HOSTNAME";

/// Build/version information for the About dialog.
#[derive(Debug, Serialize, specta::Type)]
pub struct VersionInfo {
    /// Display name.
    pub name: &'static str,
    /// Version.
    pub version: &'static str,
    /// Rust Version.
    pub rust_version: &'static str,
    /// Target.
    pub target: &'static str,
}

/// Liveness probe. Returns `Ok("pong")` if the Tauri runtime is alive.
pub async fn ping() -> Result<String, BridgeError> {
    Ok("pong".into())
}

/// Version information from the shell's compile-time constants (see module
/// doc: the `env!` reads live in the desktop shim, threaded in as params).
pub async fn version(
    name: &'static str,
    version: &'static str,
    rust_version: &'static str,
    target: &'static str,
) -> Result<VersionInfo, BridgeError> {
    Ok(VersionInfo {
        name,
        version,
        rust_version,
        target,
    })
}

/// Version info resolved from a session token. ADR #7.
/// Validates the session token and returns the same compile-time version info.
pub async fn version_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    name: &'static str,
    version: &'static str,
    rust_version: &'static str,
    target: &'static str,
) -> Result<VersionInfo, BridgeError> {
    let _session = ctx.resolve_session(session_token)?;
    Ok(VersionInfo {
        name,
        version,
        rust_version,
        target,
    })
}

/// Get the stable device identifier (hostname) for terminal binding.
///
/// Reads `COMPUTERNAME` on Windows, `HOSTNAME` on Unix, or falls back
/// to `"unknown-device"`. This is used by WorkspaceContext to populate
/// the `terminal_id` field when creating session tokens (ADR #7).
pub async fn get_device_id() -> Result<String, BridgeError> {
    Ok(device_hostname())
}

/// This machine's device identity from the environment: the one home
/// for the `COMPUTERNAME`/`HOSTNAME` read, shared by the health
/// command and the multi-terminal auto-registration in `features`
/// (which carried its own copy, so the two could name different
/// devices for one machine).
pub(crate) fn device_hostname() -> String {
    device_id_from(
        std::env::var(COMPUTERNAME_ENV).ok(),
        std::env::var(HOSTNAME_ENV).ok(),
    )
}

/// Device-id precedence over already-read env values, split from the
/// env reads so every arm (either name, neither name) is testable
/// without mutating process-global environment state. Each candidate
/// goes through the foundation identity seam's strict-control
/// classifier — the same one the tablet mints its id with — so a
/// blank or control-carrying name falls through to the next instead
/// of winning verbatim as a shared/garbled terminal binding, and
/// padding is trimmed rather than persisted.
fn device_id_from(computername: Option<String>, hostname: Option<String>) -> String {
    foundation::identity::trimmed_identity_strict_control(computername)
        .or_else(|| foundation::identity::trimmed_identity_strict_control(hostname))
        .unwrap_or_else(|| "unknown-device".to_string())
}

/// Get the local IP address of the machine.
pub async fn get_local_ip() -> Result<String, BridgeError> {
    // A trick to get the local IP address without making actual network requests.
    // The unspecified bind is not a listener: the socket is ephemeral,
    // connect-only (route selection), never receives, and is dropped with
    // this call. Binding loopback instead would answer 127.0.0.1, which is
    // not the local address this probe exists to report.
    Ok(local_ip_from(
        std::net::UdpSocket::bind("0.0.0.0:0"), // skipcq: RS-S1006 -- ephemeral connect-only UDP route probe, never receives
        "8.8.8.8:80",
    ))
}

/// Local-IP decision over an already-bound socket, split from the bind
/// so the degradation arms are testable: a failed bind, a connect
/// that cannot route, or an unreadable local address all degrade to
/// loopback rather than failing the probe.
fn local_ip_from(socket: std::io::Result<std::net::UdpSocket>, target: &str) -> String {
    let Ok(socket) = socket else {
        return "127.0.0.1".into();
    };
    if socket.connect(target).is_ok()
        && let Ok(local_addr) = socket.local_addr()
    {
        return local_addr.ip().to_string();
    }
    "127.0.0.1".into()
}

/// Storage health status and capacity info.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StorageHealthResult {
    /// Available bytes on the database volume.
    pub available_bytes: u64,
    /// Total bytes on the database volume.
    pub total_bytes: u64,
    /// Whether available space is below the 500 MB threshold.
    pub is_low_space: bool,
    /// Critical low storage threshold in bytes (500 MiB).
    pub threshold_bytes: u64,
}

/// Check storage capacity and low-space warning for the volume holding
/// `db_path`. Extracted from the desktop shell, which carried the only
/// handwritten copy of this decision (the tablet shell still carries its
/// twin); the measurement itself is `platform_instance_guard`'s.
pub async fn get_storage_health(db_path: &Path) -> Result<StorageHealthResult, BridgeError> {
    let space = platform_instance_guard::get_disk_space(db_path)
        .map_err(|e| BridgeError::Internal(format!("failed to query storage space: {e}")))?;
    Ok(storage_health_from(space))
}

/// Storage-health decision over an already-measured volume, split from
/// the platform query so the threshold boundary is testable without
/// filling a disk: strictly below the threshold is low, exactly at it
/// is not.
fn storage_health_from(space: platform_instance_guard::DiskSpace) -> StorageHealthResult {
    StorageHealthResult {
        available_bytes: space.available_bytes,
        total_bytes: space.total_bytes,
        is_low_space: space.available_bytes < platform_instance_guard::LOW_STORAGE_THRESHOLD_BYTES,
        threshold_bytes: platform_instance_guard::LOW_STORAGE_THRESHOLD_BYTES,
    }
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
