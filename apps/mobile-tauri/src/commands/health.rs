//! Health-check commands used by the front-end's startup smoke test and
//! the About dialog. No state required.

// Phase 3.3 T1 (tablet bridge-sharing): the bodies moved to
// kasirmu_bridge::health, same Wave-F shape the desktop shell landed. The
// compile-time identity constants (env!/option_env!) still resolve HERE —
// they are per-crate, and threading them keeps the About dialog answering
// with the tablet shell's values (name would otherwise read "kasirmu-bridge").
// The tablet registers no scoped health commands today, so this slice
// needs no BridgeCtx; the scoped twins arrive with a later slice that
// also builds the tablet seam.

use tauri::{Manager, command};

use crate::error::AppError;
use foundation::identity::trimmed_identity_strict_control;

pub use kasirmu_bridge::diagnostics::{CrashReport, DiagnosticExportResult};
pub use kasirmu_bridge::health::{StorageHealthResult, VersionInfo};

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
pub(crate) const COMPUTERNAME_ENV: &str = "COMPUTERNAME";
pub(crate) const HOSTNAME_ENV: &str = "HOSTNAME";

/// Liveness probe. Returns `Ok("pong")` if the Tauri runtime is alive.
#[command]
#[specta::specta]
pub async fn ping() -> Result<String, AppError> {
    kasirmu_bridge::health::ping().await.map_err(Into::into)
}

#[command]
#[specta::specta]
/// Version.
pub async fn version() -> Result<VersionInfo, AppError> {
    shell_version().await
}

/// The tablet shell's compile-time identity, threaded to the bridge body
/// (the env!/option_env! values are per-crate, so they resolve here).
async fn shell_version() -> Result<VersionInfo, AppError> {
    kasirmu_bridge::health::version(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_RUST_VERSION"),
        option_env!("TARGET").unwrap_or("unknown"),
    )
    .await
    .map_err(Into::into)
}

/// Version info resolved from a session token. ADR #7.
///
/// The tablet shell never registered `version_scoped`, so the settings
/// fan-out's call failed with "Command version_scoped not found" on every
/// cold start and silently fell back to unscoped `version`
/// (`ui/src/api/system.ts`) — measured by the device walk's IPC recorder.
/// The body matches the bridge twin: resolve the session, then report the
/// same compile-time version.
#[command]
#[specta::specta]
pub async fn version_scoped(
    session_token: String,
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<VersionInfo, AppError> {
    // The session is the whole point of the scoped call: a dead token must
    // not get version data.
    let _session = state.resolve_session(&session_token)?;
    shell_version().await
}

/// Get the stable device identifier for terminal binding.
///
/// On Android, resolves or generates a persistent device UUID stored in
/// settings (`device.terminal_id`) and cached in `AppState::terminal_id`.
/// If an existing provisioning row exists (e.g. legacy `unknown-device`),
/// it adopts that row so existing installs do not re-onboard on update.
/// On desktop/host builds, falls back to `COMPUTERNAME` / `HOSTNAME` or persistent ID.
#[command]
#[specta::specta]
pub async fn get_device_id(
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<String, AppError> {
    resolve_device_id(&state).await
}

pub(crate) async fn resolve_device_id(state: &crate::state::AppState) -> Result<String, AppError> {
    // The cache is judged by the same strict classifier as the
    // persistent resolve below, never trusted verbatim: a verbatim
    // hit could hand back a blank or garbled identity every other
    // cache consumer (table leases, LAN dial, stock stamps)
    // normalises or refuses -- one tablet, two bindings. A padded spelling is
    // repaired in the cache so raw readers agree; a cache naming no
    // terminal falls through to the persistent resolve, which
    // repairs or mints and overwrites it.
    // Bound before the branch: a guard temporary in the scrutinee
    // would live across the block and deadlock the repair lock.
    let cached_id = state.terminal_id.lock().await.clone();
    if let Some(id) = trimmed_identity_strict_control(cached_id) {
        return Ok(settle_device_id_cache(state, id).await);
    }

    let is_android = cfg!(target_os = "android");
    let id = {
        let conn = state.db.lock().await;
        resolve_persistent_device_id(&conn, is_android)?
    };

    Ok(settle_device_id_cache(state, id).await)
}

/// Write `candidate` into the cache only if the cache still names no
/// terminal. The cache has another writer -- enabling MultiTerminal
/// auto-registers this device and stamps it with the terminal row id
/// (bridge features) -- and this resolve drops the cache lock while it
/// waits on the db, so a fresher binding can land in between.
/// Overwriting it would split the tablet in two: consumers that
/// already read the cache name the fresher terminal while
/// `get_device_id` names this resolve's answer. A fresher valid
/// identity therefore wins (its padded spelling repaired in place,
/// like the cache-hit path above); only an empty or garbled cache
/// takes the candidate.
async fn settle_device_id_cache(state: &crate::state::AppState, candidate: String) -> String {
    let mut cached = state.terminal_id.lock().await;
    if let Some(current) = trimmed_identity_strict_control(cached.clone()) {
        if cached.as_deref() != Some(current.as_str()) {
            *cached = Some(current.clone());
        }
        return current;
    }
    *cached = Some(candidate.clone());
    candidate
}

// The identity this root writer may return or persist is classified
// by `trimmed_identity_strict_control` (foundation identity seam):
// trimmed, blank read as absent, control chars refused outright — a
// garbled identity is no identity, and persisting one verbatim would
// flip or share the terminal binding between the consumers that trim
// and the ones that trust the stored value.

pub(crate) fn resolve_persistent_device_id(
    conn: &rusqlite::Connection,
    is_android: bool,
) -> Result<String, AppError> {
    // Each env candidate is classified in turn: a blank or garbled
    // COMPUTERNAME must not shadow HOSTNAME (classifying only the
    // first present value fell through to minting a fresh random id
    // while HOSTNAME named the bound terminal).
    if !is_android
        && let Some(id) = foundation::identity::first_trimmed_identity_strict_control([
            std::env::var(COMPUTERNAME_ENV).ok(),
            std::env::var(HOSTNAME_ENV).ok(),
        ])
    {
        return Ok(id);
    }

    // `?`, not `if let Ok(Some(..))`. Only an absent setting may fall through
    // to provisioning adoption; a FAILED read (missing/locked settings table)
    // must not look like "first boot", because the code below would then mint
    // a fresh random device id and report an identity the tablet never stored.
    if let Some(raw_id) = kasirmu_core::Settings::get(conn, "device.terminal_id")?
        && let Some(id) = trimmed_identity_strict_control(Some(raw_id.clone()))
    {
        // Repair a padded stored spelling in place: returning the trimmed
        // id while leaving the padded one persisted keeps the flip alive
        // for every reader that trusts the stored value verbatim.
        if id != raw_id {
            kasirmu_core::Settings::set(conn, "device.terminal_id", &id)?;
        }
        return Ok(id);
    }

    // `?` for the same reason: an unreadable provisioning table is not "zero
    // rows", and adopting the fresh-install UUID off a failed query strands
    // the tablet on an identity that changes at the next resolve.
    let mut stmt = conn.prepare("SELECT terminal_id FROM provisioning")?;
    let existing_rows: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;

    // Adopt the single existing provisioned terminal_id (e.g. legacy
    // 'unknown-device'), normalized: a blank row adopted verbatim is an
    // identity every such tablet shares, so blank/control-char rows fall
    // through to the fresh-install UUID like zero/multiple rows do.
    let id = match existing_rows.as_slice() {
        [only] => trimmed_identity_strict_control(Some(only.clone())),
        _ => None,
    }
    .unwrap_or_else(|| format!("android-{}", uuid::Uuid::new_v4().simple()));

    // A device identity that could not be persisted is not a stable identity:
    // returning it would hand the caller a value that disappears on restart,
    // so the terminal binding changes between boots.
    kasirmu_core::Settings::set(conn, "device.terminal_id", &id)?;

    Ok(id)
}

/// Get the local IP address of the machine.
#[command]
#[specta::specta]
pub async fn get_local_ip() -> Result<String, AppError> {
    kasirmu_bridge::health::get_local_ip()
        .await
        .map_err(Into::into)
}

/// Report this installation’s APK signing-certificate fingerprint (ADR #57 §2.1).
///
/// **Why this is a command rather than only an argument to the licence call.**
/// The fingerprint is otherwise produced strictly inside `check_license_status`,
/// which returns early when no licence is activated — so on a fresh or
/// free-tier install the entire JNI path is unreachable and therefore
/// unverifiable. That is exactly the situation that let it ship with no on-device
/// evidence. Exposing the read makes it observable on ANY device, which is what
/// turns "the tablet app compiles" into "the tablet reports the certificate we
/// pinned".
///
/// **It reveals nothing sensitive.** The fingerprint is a property of the public
/// APK, published in the release artifact; anyone with the APK can compute it. It
/// is explicitly NOT a credential and is not in the credential-family deny list
/// (`platform/core/src/settings/keys.rs` makes the same argument for
/// `DEVICE_REVOKED`). An operator comparing it against the pinned value is the
/// intended use.
///
/// Returns `None` off Android and on every failure inside the Android path —
/// the fail-open direction ADR #57 §2.2 requires, since an absent value
/// classifies as `unknown` and never as a mismatch.
#[command]
#[specta::specta]
pub async fn get_build_fingerprint() -> Result<Option<String>, AppError> {
    // `spawn_blocking`: the read performs JNI calls, and the Bluetooth transport
    // documents why that must never run on a runtime worker or the main thread.
    tokio::task::spawn_blocking(kasirmu_bridge::build_integrity::apk_signing_fingerprint)
        .await
        .map_err(|e| AppError::Internal(format!("fingerprint read panicked: {e}")))
}

#[command]
#[specta::specta]
/// Check storage capacity and low space warning on mobile.
pub async fn get_storage_health(
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<StorageHealthResult, AppError> {
    kasirmu_bridge::health::get_storage_health(&state.db_path)
        .await
        .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Export comprehensive diagnostic archive (.zip) containing system telemetry,
/// sync status, and sanitized logs on mobile.
pub async fn export_diagnostics(
    session_token: String,
    output_path: String,
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<DiagnosticExportResult, AppError> {
    let ctx = state.bridge_ctx();
    let db_path = &state.db_path;
    let log_dir = app_handle.path().app_log_dir().ok();

    kasirmu_bridge::diagnostics::export_diagnostics(
        &ctx,
        &session_token,
        &output_path,
        db_path,
        log_dir.as_deref(),
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_RUST_VERSION"),
        option_env!("TARGET").unwrap_or("unknown"),
    )
    .await
    .map_err(Into::into)
}

#[command]
#[specta::specta]
/// Record fatal frontend or runtime crash telemetry report without sensitive PII.
pub async fn record_crash_report(
    report: CrashReport,
    app_handle: tauri::AppHandle,
) -> Result<(), AppError> {
    let log_dir = app_handle.path().app_log_dir().ok();
    kasirmu_bridge::diagnostics::record_crash_report(log_dir.as_deref(), report)
        .await
        .map_err(Into::into)
}

/// Clamp a reported trim level to Android's maximum
/// (`TRIM_MEMORY_COMPLETE`, 80). The door is unauthenticated — the OS
/// event arrives through the renderer, possibly pre-session — so an
/// unclamped 255 must not gate background sync beyond what any real
/// trim event warrants (gate-debt batch 2). The daemon gate clamps
/// again on report; this keeps the door's own contract explicit.
pub(crate) fn clamped_memory_pressure(level: u8) -> u8 {
    level.min(80)
}

#[command]
/// Dispatched when Android OS reports memory pressure (onTrimMemory / onLowMemory).
///
/// Levels >= 40 (`TRIM_MEMORY_BACKGROUND` or higher) cause background
/// sync to skip ticks, conserving process memory for cashier checkout;
/// the reported level halves every 60s with no fresher report, so a
/// stale trim event cannot wedge sync. Below 40 the cashier is active
/// and the queue keeps draining.
#[specta::specta]
pub async fn notify_memory_pressure(
    level: u8,
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<(), AppError> {
    let level = clamped_memory_pressure(level);
    state.sync_daemon.report_memory_pressure(level);
    if level >= platform_sync::daemon::MEMORY_PRESSURE_THRESHOLD {
        tracing::warn!(
            level,
            "Android memory pressure notification received; background sync backed off"
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
