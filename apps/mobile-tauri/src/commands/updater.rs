//! Android In-App Self-Updater Tauri commands (todo-android-updater.md).
//!
//! Provides ABI-aware manifest checks, resumable streaming downloads with SHA-256
//! verification, safety pre-flight checks, pre-update SQLite backup snapshots,
//! and handoff to the Android package installer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use foundation::identity::trimmed_identity_ref;
use kasirmu_bridge::updater_guard::{
    download_exceeded_expected, sha256_hex_is_well_formed, update_redirect_policy,
    update_url_is_trusted, validate_expected_sha256, validate_update_url,
};
use kasirmu_core::permissions;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State, command};
use tokio::io::AsyncWriteExt;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

/// Default public manifest URL for mobile releases.
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/kardelitaitu/kasirmu/releases/latest/download/latest-android.json";

/// Settings key for storing previous version before an update.
pub const SETTING_PREVIOUS_VERSION: &str = "updater.previous_version";

/// Settings key for storing the pre-update backup snapshot path.
pub const SETTING_LAST_BACKUP_PATH: &str = "updater.last_backup_path";

/// Settings key for the last download whose digest verified: one row
/// holding `<file name>\n<sha256>`, so the pair is atomic.
pub const SETTING_VERIFIED_APK: &str = "updater.verified_apk";

/// How many pre-update backups a tablet keeps in its cache directory.
///
/// The updater writes one VACUUM INTO snapshot per install attempt and nothing
/// ever removed them, so the directory grew without a bound. That was merely
/// untidy while an install could only be attempted once per downloaded APK --
/// and became a real leak once cancelling the OS installer started handing the
/// card back to the ready step for a retry: every retry is a fresh vault-sized
/// file in app-private storage.
///
/// Three, not one: the newest may belong to an install that is still running,
/// and the one before it is the recovery point for the build being replaced.
/// A fourth exists only because something went wrong twice.
pub const PRE_UPDATE_BACKUP_RETENTION: usize = 3;

/// How long the APK download may go without receiving a byte before it fails.
///
/// The manifest check has always had a 10 s ceiling, but the download client was
/// built with `Client::new()` and so had NO timeout of any kind. A connection
/// that completes its handshake and then stops sending -- a dropped Wi-Fi link
/// that the socket layer has not noticed yet, a proxy that holds the response
/// open, a server that died mid-body -- left `response.chunk()` pending
/// forever. The command never returned, so the tablet sat on the downloading
/// step with a frozen progress bar and no cancel control: the only escape was
/// to kill the app.
///
/// This is a per-read ceiling, NOT a whole-request one: a total timeout would
/// abort a perfectly healthy 105 MB download on a slow link. Each poll of the
/// stream gets a fresh budget, and progress is what refreshes it.
pub const DOWNLOAD_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long the APK download may spend establishing its TCP connection.
///
/// Separate from `read_timeout`, which only starts once a response exists: an
/// unreachable host can otherwise stall inside `send()`.
pub const DOWNLOAD_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Largest update-manifest body accepted, in bytes (256 KiB).
///
/// A real latest-android.json is a few KiB -- version, release notes, one
/// asset per ABI -- so this is generous headroom for longer notes, not a
/// tight fit. It exists because the manifest fetch used
/// `response.json().await`, which buffers the WHOLE body before parsing:
/// a hostile or compromised manifest server (the loopback-HTTP dev
/// endpoint included) could make the tablet hold an unbounded body in
/// memory inside the 10 s fetch timeout. Past the cap the manifest is
/// refused by name, declared length first, then while streaming.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// Hard ceiling on one APK download, in bytes (512 MiB).
///
/// The per-chunk cap normally comes from the manifest size, but that size
/// reaches `start_apk_download` as a renderer-supplied `expected_size_bytes`
/// where 0 means "unknown" (the card passes `fileSizeBytes ?? 0`), and
/// `download_exceeded_expected` treats 0 as no cap at all. The storage
/// pre-flight is skipped for 0 as well, so a hostile or compromised
/// manifest server could stream bytes forever and fill the tablet cache
/// before the checksum ever runs. A real APK is ~27 MB per ABI, ~105 MB
/// universal, so 512 MiB is generous headroom for growth, not a tight fit;
/// past it the download is refused whatever size was advertised.
pub const MAX_APK_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// The byte cap one APK download is held to, given its advertised size.
///
/// An advertised size of 0 means unknown, never unlimited, so it falls
/// back to [`MAX_APK_DOWNLOAD_BYTES`]; an absurd advertised size is
/// clamped to the same ceiling rather than raising the cap past it.
fn download_cap_bytes(expected_size_bytes: u64) -> u64 {
    match expected_size_bytes {
        0 => MAX_APK_DOWNLOAD_BYTES,
        n => n.min(MAX_APK_DOWNLOAD_BYTES),
    }
}

// ── Manifest and DTO types ──────────────────────────────────────────

/// Platform asset metadata inside latest-android.json.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AndroidPlatformAsset {
    /// Remote URL of the downloadable APK.
    pub url: String,
    /// Expected SHA-256 hex digest.
    pub sha256: String,
    /// Total binary size in bytes.
    pub size_bytes: u64,
}

/// Remote release manifest for mobile platforms.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidUpdateManifest {
    /// Target semantic version string (e.g. "0.0.42").
    pub version: String,
    /// Numeric Android version code.
    #[serde(default)]
    pub version_code: Option<u64>,
    /// Release publication timestamp.
    #[serde(default)]
    pub release_date: Option<String>,
    /// Minimum required current version to upgrade.
    #[serde(default)]
    pub min_supported_version: Option<String>,
    /// Release notes and changelog markdown.
    #[serde(default)]
    pub notes: Option<String>,
    /// Map of platform ABI keys to release assets.
    pub platforms: HashMap<String, AndroidPlatformAsset>,
}

/// Result returned to frontend upon update check.
///
/// camelCase on the wire, because this struct exists only to be handed to the
/// renderer and ui/src/api/updater.ts types the answer that way. It used to
/// serialise snake_case while the TypeScript declared camelCase, so the tablet
/// card read undefined for every field: the check reported "Your application
/// is up to date." with an update published, and the download button had no URL.
/// updater_tests.rs pins the keys now.
///
/// The field NAMES also moved to meet the UI (notes -> release_notes,
/// size_bytes -> file_size_bytes, target_platform -> abi_matched) rather than
/// making the renderer learn a second vocabulary for the same three facts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    /// Whether a strictly newer version is available.
    pub update_available: bool,
    /// Current running app version.
    pub current_version: String,
    /// Latest version reported by the remote manifest.
    pub latest_version: String,
    /// Remote release date.
    pub release_date: Option<String>,
    /// Remote changelog and release notes.
    pub release_notes: Option<String>,
    /// Download URL for the resolved device ABI.
    pub download_url: Option<String>,
    /// Size of the APK binary in bytes.
    pub file_size_bytes: Option<u64>,
    /// Expected SHA-256 digest of the APK.
    pub sha256: Option<String>,
    /// Matched platform key (e.g. "android-arm64-v8a").
    pub abi_matched: Option<String>,
    /// Minimum version the release still supports, echoed from the manifest.
    pub min_supported_version: Option<String>,
    /// True when the running build is BELOW `min_supported_version`.
    ///
    /// This is the manifest's force-upgrade signal, and it was dead: the
    /// generator emitted the field, `mergeManifest` kept the lowest value across
    /// fragments, and this struct parsed it into `min_supported_version` — and
    /// then nothing read it. A tablet below the floor was told "up to date" like
    /// any other, so a release that genuinely needed a reinstall could not say so.
    /// It is computed here rather than in the renderer so the two shells (and the
    /// dev-mock) cannot disagree about it.
    pub below_min_supported: bool,
    /// True when a newer release exists but carries no asset for this device's
    /// ABI — so there is nothing installable here, and "up to date" would be
    /// false. Distinct from `update_available: false`, which most often means
    /// the running build IS current.
    pub release_without_asset: bool,
}

/// Download progress payload emitted via `update-download-progress`.
/// camelCase on the wire: the renderer listener (UpdateSettingsCard.tsx) reads
/// speedBytesPerSec and divides it, so a snake_case payload rendered the
/// literal string "NaN MB/s".
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressPayload {
    /// Number of bytes received so far.
    pub received_bytes: u64,
    /// Total expected file size in bytes.
    pub total_bytes: u64,
    /// Percentage downloaded (0.0 to 100.0).
    pub percentage: f64,
    /// Instantaneous speed in bytes per second.
    pub speed_bytes_per_sec: u64,
    /// Estimated time to completion in seconds.
    pub eta_seconds: u64,
}

/// Result of preparing an update (after pre-update backup).
///
/// camelCase on the wire, matching ui/src/api/updater.ts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PrepareUpdateResult {
    /// Whether preparation and backup succeeded.
    pub ready: bool,
    /// Local filesystem path to the verified APK.
    pub apk_path: String,
    /// Path to the pre-update SQLite backup snapshot.
    pub backup_path: Option<String>,
    /// Version string before applying update.
    pub previous_version: String,
}

// ── ABI Resolution & Semver Helpers ─────────────────────────────────

/// Determine optimal ABI key matching this device architecture.
pub fn detect_device_abi() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "android-arm64-v8a"
    } else if cfg!(target_arch = "arm") {
        "android-armeabi-v7a"
    } else {
        "android-universal"
    }
}

/// Select matching asset from platforms map: exact ABI -> android-universal.
///
/// Only assets inside the trust boundary (trusted URL, well-formed digest,
/// installable size) are candidates, in that order: an untrusted exact-ABI
/// entry must not shadow a trusted universal build the device could
/// install instead. The size belongs to that boundary -- the generator
/// always emits the real byte count, so 0 names an empty file the install
/// step refuses, and past `MAX_APK_DOWNLOAD_BYTES` the download cap
/// refuses the body before the checksum can pass; offering either strands
/// the tablet on a download that cannot finish.
pub fn select_platform_asset(
    platforms: &HashMap<String, AndroidPlatformAsset>,
    device_abi: &str,
) -> Option<(String, AndroidPlatformAsset)> {
    for abi in [device_abi, "android-universal"] {
        if let Some(asset) = platforms.get(abi).filter(|asset| {
            update_url_is_trusted(&asset.url)
                && sha256_hex_is_well_formed(&asset.sha256)
                && (1..=MAX_APK_DOWNLOAD_BYTES).contains(&asset.size_bytes)
        }) {
            return Some((abi.to_string(), asset.clone()));
        }
    }
    None
}

/// Parse a version string into its numeric components.
///
/// One parser for both rules below, so "is there an update" and "is this build
/// still supported" cannot disagree about what `0.0.42` means. Trailing zero
/// components are dropped before the comparison: `0.0.42.0` names the same
/// release as `0.0.42`, but the parsed vectors would rank the longer one
/// above its prefix, offering the installed build as its own update (and
/// reading the same spelling as a floor the current build sits below). The
/// sign filter keeps a signed component (`+42`, which `u32` parsing alone
/// accepts) unparseable, as before; parsing itself rejects the rest.
fn parse_version(v: &str) -> Option<Vec<u32>> {
    let v = v.trim().strip_prefix('v').unwrap_or(v.trim());
    let mut parts: Vec<u32> = Vec::new();
    for p in v.split('.') {
        parts.push(p.parse().ok().filter(|_| !p.starts_with('+'))?);
    }
    // Keep at least one component: an all-zero version is [0], not [].
    parts.truncate(parts.iter().rposition(|p| *p != 0).map_or(1, |i| i + 1));
    Some(parts)
}

/// Compare two semver version strings (e.g. "0.0.41" and "0.0.42").
/// Returns true if remote is strictly newer than current. A version that
/// does not parse whole offers no update: dropping its malformed component
/// used to shift the rest left, so "0.x.2" read as [0, 2] and outranked a
/// running 0.1.0.
pub fn is_version_newer(current: &str, remote: &str) -> bool {
    matches!((parse_version(current), parse_version(remote)), (Some(c), Some(r)) if r > c)
}

/// Whether `current` is older than `minimum`.
///
/// Fail-OPEN on a version it cannot parse whole: a manifest that ships a
/// typo in `min_supported_version` must not lock every tablet in the field
/// out of the update flow — the operator can still install. Returns false
/// when the manifest states no minimum at all.
pub fn is_below_min_supported(current: &str, minimum: Option<&str>) -> bool {
    let floor = minimum.and_then(parse_version);
    matches!((parse_version(current), floor), (Some(r), Some(f)) if r < f)
}

/// Decide which cache directory the updater commands may use. The
/// download writes and prunes APKs under `<cache>/updates/` and the
/// install step writes a full vault snapshot under `<cache>/backups/`,
/// so a non-absolute resolution (empty, `.`, relative) would do that
/// under the launch CWD, outside app-private storage. Refuse it
/// instead; mirrors `resolve_media_cache_dir` (state.rs) and
/// `resolve_image_download_cache_dir` (image_download.rs). Split from
/// the `AppHandle` lookup so the refusal paths are testable without
/// mocking Tauri.
fn resolve_updater_cache_dir<E: std::fmt::Display>(
    resolved: Result<PathBuf, E>,
) -> Result<PathBuf, AppError> {
    match resolved {
        Ok(dir) if dir.is_absolute() => Ok(dir),
        Ok(dir) => Err(AppError::Internal(format!(
            "Resolve cache dir: not absolute: {}",
            dir.display()
        ))),
        Err(e) => Err(AppError::Internal(format!("Resolve cache dir: {e}"))),
    }
}

/// Resolve updates cache directory: `$APPCACHE/updates/`.
pub fn get_updates_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("updates")
}

/// Filename prefix the APK downloader gives every file it writes.
const APK_FILE_PREFIX: &str = "kasirmu-";

/// Whether a name stem (an APK's version/ABI stem, a snapshot's
/// version) is one a writer here could have produced: non-empty, bounded by
/// alphanumerics, with no empty dot/dash/underscore segment. An empty version
/// (`kasirmu--universal.apk`, `pre_update__<stamp>.db`) names no release:
/// every such download would share one `.part` resume file across releases,
/// and a snapshot with no version is not one this module wrote, so neither
/// pruner may retire it nor count it against retention.
fn owned_name_stem(segment: &str) -> bool {
    let mut chars = segment.chars();
    matches!(chars.next(), Some(c) if c.is_alphanumeric())
        && segment.chars().last().is_some_and(|c| c.is_alphanumeric())
        && !segment.split(['.', '-', '_']).any(|part| part.is_empty())
}

/// Whether `name` is an APK download this module wrote, finished or partial.
fn is_downloaded_apk(name: &str) -> bool {
    name.strip_prefix(APK_FILE_PREFIX)
        .and_then(|stem| {
            stem.strip_suffix(".apk.part")
                .or_else(|| stem.strip_suffix(".apk"))
        })
        .is_some_and(owned_name_stem)
}

/// Resolve a renderer-supplied download file name to a name this module owns.
///
/// The renderer names every download `kasirmu-<version>-<abi>.apk`, and the
/// pruner only recognises that prefix. Filtering the characters was not enough:
/// `.` and `..` survive the filter (dot is allowed for the extension), so a
/// name of `..` resolved `updates_dir.join("..")` to the cache directory
/// itself, and a name without the prefix would create a file the cache-bound
/// rule would never retire. Refuse anything that is not already a clean
/// download name rather than silently rewriting it to something else.
fn safe_apk_file_name(file_name: &str) -> Result<String, AppError> {
    let sanitized: String = file_name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
        .collect();
    if sanitized != file_name || !sanitized.ends_with(".apk") || !is_downloaded_apk(&sanitized) {
        return Err(AppError::Invalid(format!(
            "Refusing APK file name outside the updater's downloads: {file_name}"
        )));
    }
    Ok(sanitized)
}

/// Whether `path` is a finished APK this module downloaded into `updates_dir`.
///
/// `prepare_and_launch_update` used to accept ANY existing path handed to it by
/// the renderer. It requires SETTINGS_EDIT and the renderer only ever passes
/// the result of `start_apk_download`, but the command itself did not verify
/// that, so any session holding the permission could name an arbitrary file,
/// take a vault snapshot and report it as ready to install. Canonicalise both
/// sides first: on Android the cache directory is reachable through more than
/// one path (`/data/user/0/...` and `/data/data/...`), so a lexical prefix
/// check would reject the real file on some devices. The file must also sit
/// directly in the updates directory under a finished download name, and be
/// a non-empty regular file: a directory or zero-byte namesake wearing that
/// name would otherwise be snapshotted for and reported ready to install,
/// a handoff the OS installer cannot perform.
async fn is_managed_apk_path(path: &Path, updates_dir: &Path) -> bool {
    let (Ok(real_path), Ok(real_dir)) = (
        tokio::fs::canonicalize(path).await,
        tokio::fs::canonicalize(updates_dir).await,
    ) else {
        return false;
    };
    let Ok(metadata) = tokio::fs::metadata(&real_path).await else {
        return false;
    };
    metadata.is_file()
        && metadata.len() > 0
        && real_path.parent() == Some(real_dir.as_path())
        && real_path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.ends_with(".apk") && is_downloaded_apk(name))
}

/// Record the download whose digest just verified, for launch to
/// re-check. Written only on a verified exit of `start_apk_download`;
/// a failure propagates, so a download that cannot be vouched for at
/// launch is refused now rather than after the backup.
fn record_verified_apk(
    conn: &rusqlite::Connection,
    file_name: &str,
    sha256: &str,
) -> Result<(), AppError> {
    if safe_apk_file_name(file_name).is_err() || !sha256_hex_is_well_formed(sha256) {
        return Err(AppError::Invalid(
            "Refusing to record an unverified APK".to_string(),
        ));
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![
            SETTING_VERIFIED_APK,
            format!("{file_name}\n{}", sha256.to_ascii_lowercase())
        ],
    )
    .map_err(|e| AppError::Internal(format!("Record verified APK: {e}")))?;
    Ok(())
}

/// The recorded verified download, or `None` when absent or garbled:
/// a record that does not parse whole vouches for nothing.
fn verified_apk_record(conn: &rusqlite::Connection) -> Option<(String, String)> {
    let value: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            rusqlite::params![SETTING_VERIFIED_APK],
            |row| row.get(0),
        )
        .ok()?;
    let (name, sha256) = value.split_once('\n')?;
    (safe_apk_file_name(name).is_ok() && sha256_hex_is_well_formed(sha256))
        .then(|| (name.to_string(), sha256.to_string()))
}

/// Refuse a launch whose bytes are not the download that verified.
/// Path confinement alone accepted any non-empty managed-name file --
/// swapped, corrupted or planted after verification -- and took the
/// pre-update backup and rollback markers for it. An APK downloaded
/// before this record existed has none: re-downloading records it
/// (the already-verified exit), which is the honest recovery.
async fn require_verified_apk(
    path: &Path,
    record: Option<(String, String)>,
) -> Result<(), AppError> {
    let refuse = || {
        AppError::Invalid(
            "Refusing to install an APK that does not match the verified download; download it again"
                .to_string(),
        )
    };
    let (name, sha256) = record.ok_or_else(refuse)?;
    if path.file_name().and_then(|n| n.to_str()) != Some(name.as_str()) {
        return Err(refuse());
    }
    let digest = sha256_file(path).await.map_err(|_| refuse())?;
    digest
        .eq_ignore_ascii_case(&sha256)
        .then_some(())
        .ok_or_else(refuse)
}

/// Every entry directly inside `dir`, or none when it cannot be read: both
/// pruners treat an unreadable cache directory as nothing to retire.
async fn dir_entries(dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            paths.push(entry.path());
        }
    }
    paths
}

/// Delete every downloaded APK except the one a download is about to use.
///
/// The renderer names each download after the version and ABI it carries
/// (`kasirmu-<version>-<abi>.apk`), so every release lands in the cache under a
/// NEW name and nothing ever removed the previous one: an arm64 APK is ~27 MB
/// and a universal one is ~105 MB, left in app-private storage for the life of
/// the install. Android reclaims app cache only under storage pressure, which
/// on a till with a full local vault is exactly when it must not be disturbed.
///
/// Only names this module wrote are eligible — the prefix is checked, so an
/// operator's own file in the cache directory is never taken. Deletion is best
/// effort for the same reason the backup pruner's is: a stale APK that will not
/// delete is not a reason to fail a download the operator asked for.
async fn prune_other_apks(updates_dir: &Path, keep: &Path, keep_part: &Path) {
    for path in dir_entries(updates_dir).await {
        let owned = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_downloaded_apk);
        if path == keep || path == keep_part || !owned {
            continue;
        }
        if let Err(error) = tokio::fs::remove_file(&path).await {
            tracing::warn!(
                path = %path.display(),
                %error,
                "could not delete a superseded update download"
            );
        }
    }
}

/// Turn a fetched manifest into the answer the renderer acts on.
///
/// Pure, and separated from the command on purpose: the command's job is the
/// network and the session check, and every rule below is a decision a test has
/// to be able to reach. It also made one real defect impossible to repeat — the
/// command used to compute `below_min_supported` and nothing pinned that it did,
/// so replacing the call with `false` restored the original bug (the manifest
/// floor silently ignored) and the suite stayed green.
///
/// Three independent signals, deliberately not collapsed:
///
/// - `update_available`: a strictly newer release exists AND an asset matches
///   this device's ABI. Without an asset there is nothing to install, so saying
///   "update available" would offer a button that cannot work.
/// - `below_min_supported`: this build is under the manifest's floor. It does
///   NOT suppress `download_url` — the devices furthest behind are the ones that
///   most need the download, and stranding them would be the worst reading.
/// - `update_available` requires the device ABI to be present in the manifest.
///   A newer release with no asset for this tablet is `release_without_asset`,
///   not "up to date"; the card reads the two fields separately.
/// - `latest_version` is echoed even when nothing is available, because the
///   card's "Available Version" badge is informational.
pub fn decide_update(
    manifest: AndroidUpdateManifest,
    current_version: &str,
    device_abi: &str,
) -> UpdateCheckResult {
    let newer = is_version_newer(current_version, &manifest.version);
    // An asset outside the trust boundary (plain-HTTP url, malformed
    // digest, impossible size)
    // is not installable: offering it would let a rewritten manifest verify
    // its own APK. Selection skips such assets, so a trusted universal build
    // still serves the device; with none trusted it reads as
    // release_without_asset, not as up to date.
    let (abi_matched, asset) = select_platform_asset(&manifest.platforms, device_abi).unzip();
    let download_url = asset.as_ref().map(|asset| asset.url.clone());
    let file_size_bytes = asset.as_ref().map(|asset| asset.size_bytes);
    let sha256 = asset.map(|asset| asset.sha256);

    let below_min_supported =
        is_below_min_supported(current_version, manifest.min_supported_version.as_deref());

    // `abi_matched` is None when the release carries no asset for THIS device's
    // ABI. That is a real state, not a missing answer: the manifest was fetched
    // and it named a newer version, but a build for this tablet is not in it.
    // The card used to reach it with `update_available: false` and no way to
    // tell it apart from "you are current", so a device left behind by an
    // arm64-only publish read "Your application is up to date" forever — the
    // one sentence that stops an operator looking further.
    let release_without_asset = newer && abi_matched.is_none();

    UpdateCheckResult {
        update_available: newer && download_url.is_some(),
        current_version: current_version.to_string(),
        latest_version: manifest.version,
        release_date: manifest.release_date,
        release_notes: manifest.notes,
        download_url,
        file_size_bytes,
        sha256,
        abi_matched,
        min_supported_version: manifest.min_supported_version,
        below_min_supported,
        release_without_asset,
    }
}

// ── Tauri Commands ──────────────────────────────────────────────────

/// Read a manifest body under MAX_MANIFEST_BYTES and parse it.
///
/// The declared length is refused up front when present; a chunked body
/// declares none, so the same bound is enforced again on every chunk
/// before it is buffered -- the buffer can never grow past the cap.
async fn read_manifest(mut response: reqwest::Response) -> Result<AndroidUpdateManifest, AppError> {
    let too_big = || AppError::Internal(format!("Manifest exceeds {MAX_MANIFEST_BYTES} bytes"));
    let declared = response.content_length();
    if declared.is_some_and(|n| n > MAX_MANIFEST_BYTES) {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| AppError::Internal(format!("Failed to fetch update manifest: {e}")))?
    {
        if download_exceeded_expected(body.len() as u64, chunk.len() as u64, MAX_MANIFEST_BYTES) {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|e| AppError::Internal(format!("Invalid update manifest JSON: {e}")))
}

/// The caller-named manifest, when it is not the default one.
///
/// Blank and default spellings (after trimming) are not custom: they read
/// the default manifest under SETTINGS_READ alone. Anything else names a
/// new trust root for the APK URL and digest the card will offer, which is
/// the same authority as downloading from it, so the check
/// additionally requires SETTINGS_EDIT before fetching it. A custom CDN
/// manifest stays possible for whoever could install from it anyway.
///
/// The trim/blank-as-absent step is the `foundation::identity` seam
/// ([`trimmed_identity_ref`]); the default comparison layered on it is
/// the updater's own trust-root rule, kept here as a thin wrapper.
fn non_default_manifest(custom: Option<&str>) -> Option<&str> {
    trimmed_identity_ref(custom).filter(|u| *u != DEFAULT_MANIFEST_URL)
}

/// Query release manifest and check for available Android updates.
#[command]
#[specta::specta]
pub async fn check_app_update(
    session_token: String,
    custom_manifest_url: Option<String>,
    state: State<'_, AppState>,
) -> Result<UpdateCheckResult, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;

    let custom = non_default_manifest(custom_manifest_url.as_deref());
    if custom.is_some() {
        require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    }
    let manifest_url = custom.unwrap_or(DEFAULT_MANIFEST_URL);
    validate_update_url(manifest_url, "update manifest")?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .redirect(update_redirect_policy())
        .no_proxy()
        .build()
        .map_err(|e| AppError::Internal(format!("HTTP client build: {e}")))?;

    let response = client
        .get(manifest_url)
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("Failed to fetch update manifest: {e}")))?;

    if !response.status().is_success() {
        return Err(AppError::Internal(format!(
            "Update server returned HTTP {}",
            response.status()
        )));
    }

    let manifest = read_manifest(response).await?;

    Ok(decide_update(
        manifest,
        env!("CARGO_PKG_VERSION"),
        detect_device_abi(),
    ))
}

/// What an in-flight download should do with a response, given whether it asked
/// the server to continue a partial file.
#[derive(Debug, PartialEq, Eq)]
enum RangePlan {
    /// Abort: the response cannot be turned into a usable file.
    Fail {
        /// The status that caused the refusal.
        status: reqwest::StatusCode,
    },
    /// Write the body as a fresh file from byte zero (a 2xx answer to a ranged
    /// request: the server ignored the Range and is sending the whole file).
    RestartFromZero,
    /// Discard the partial and issue the download again WITHOUT a Range header.
    ///
    /// A 416 response body is the server's explanation, not the APK; writing it
    /// into the just-truncated `.part` file produced a misleading checksum
    /// mismatch and discarded the partial a second time. The second request is
    /// what actually starts the transfer over.
    ReRequestFromZero,
    /// Append the body to the existing partial file.
    Resume,
}

/// Decide what to do with `status` for a download that asked for `attempted_offset`.
///
/// A 416 is the case that used to brick the updater: when the partial file is
/// already at least as long as the server's copy — a truncated previous
/// download that overshot, or a file re-uploaded shorter — the server answers
/// `416 Range Not Satisfiable`, which is neither a success nor a 206, so the
/// old code returned an error and KEPT the partial file. Every retry then asked
/// for the same unsatisfiable range and failed the same way, with no way out
/// short of clearing the app's storage. The partial file is worthless in that
/// state, so it is discarded and the download is re-requested without a Range
/// header (the 416 body itself is an error page, never the APK).
///
/// A 206 with no range requested is a misbehaving server: its body is a
/// fragment, so writing it as the whole APK would produce a file that only
/// fails later at the checksum. Refuse it by name instead.
fn range_response_plan(status: reqwest::StatusCode, attempted_offset: u64) -> RangePlan {
    match status {
        reqwest::StatusCode::PARTIAL_CONTENT if attempted_offset > 0 => RangePlan::Resume,
        reqwest::StatusCode::RANGE_NOT_SATISFIABLE if attempted_offset > 0 => {
            RangePlan::ReRequestFromZero
        }
        s if s.is_success() && s != reqwest::StatusCode::PARTIAL_CONTENT => {
            RangePlan::RestartFromZero
        }
        _ => RangePlan::Fail { status },
    }
}

/// Read the complete representation length out of a `Content-Range` header.
///
/// A `206 Partial Content` response is required to carry
/// `Content-Range: bytes <start>-<end>/<total>` (RFC 9110 §14.4). Only the
/// total after the slash is used here; a `*` total means the server does not
/// know it, and a non-bytes unit or a malformed value is ignored rather than
/// guessed at.
fn content_range_parts(value: &str) -> Option<(&str, &str)> {
    let (unit, rest) = value.trim().split_once(' ')?;
    unit.eq_ignore_ascii_case("bytes")
        .then(|| rest.trim().split_once('/'))
        .flatten()
}

fn parse_content_range_total(value: &str) -> Option<u64> {
    content_range_parts(value)?.1.trim().parse::<u64>().ok()
}

/// Read the first byte position out of a `Content-Range` header.
///
/// `Content-Range: bytes <start>-<end>/<total>` names the first byte of the
/// response body. A `206` whose start does not equal the offset we asked for is
/// not a continuation of the partial file on disk — appending it would put the
/// bytes at the wrong position and guarantee a checksum failure.
fn parse_content_range_start(value: &str) -> Option<u64> {
    let (range, _) = content_range_parts(value)?;
    range.split_once('-')?.0.trim().parse::<u64>().ok()
}

/// True when a resumed `206` continues from the offset already on disk.
///
/// Only a parseable start that disagrees refuses the resume. A missing or
/// malformed `Content-Range` keeps the old lenient behaviour: the server said
/// `206`, we asked for `Range: bytes=<offset>-`, and the checksum still verifies
/// the finished APK. Refusing there would break servers that omit the header.
fn resume_matches_requested_offset(content_range: Option<&str>, offset: u64) -> bool {
    content_range
        .and_then(parse_content_range_start)
        .is_none_or(|start| start == offset)
}

/// The full size of the APK being downloaded, for the progress payload.
///
/// A resumed 206 response can omit `Content-Length` (chunked transfer, or a
/// transparently decoded gzip body, where reqwest reports no length), and the
/// old arithmetic `initial_offset + content_length.unwrap_or(0)` then returned
/// the offset already on disk as the total: the card showed 100% and zero
/// seconds remaining before a single new byte arrived. The total from
/// `Content-Range` is authoritative for a 206; the content-length sum remains
/// the fallback for a server that does not send the header. That sum saturates:
/// a `Content-Length` near `u64::MAX` from a hostile or broken server must not
/// panic in debug or wrap to a small total in release, where the partial on
/// disk would read as already complete. `unwrap_or_else` also keeps the sum
/// unevaluated when `Content-Range` carries a usable total.
///
/// An advertised total past the download cap is impossible, not merely
/// large: the per-chunk cap refuses the body before it can ever reach
/// that total, so `download_ended_early` would keep even a complete
/// `.part`, the next attempt would resume past its end, draw a 416, and
/// discard the good partial -- a loop the checksum never breaks. Such a
/// total is replaced by the manifest size when that is plausible (so a
/// genuinely truncated body still keeps its resumable partial), and by
/// 0 (unknown; the checksum arbitrates) when it is not.
fn response_total_bytes(
    is_resumed: bool,
    initial_offset: u64,
    content_length: Option<u64>,
    content_range: Option<&str>,
    expected_size_bytes: u64,
) -> u64 {
    let advertised = match (
        is_resumed,
        content_range.and_then(parse_content_range_total),
    ) {
        (true, Some(total)) => total,
        (true, None) => initial_offset.saturating_add(content_length.unwrap_or(0)),
        (false, _) => content_length.unwrap_or(0),
    };
    match advertised {
        total if total <= download_cap_bytes(expected_size_bytes) => total,
        _ if (1..=MAX_APK_DOWNLOAD_BYTES).contains(&expected_size_bytes) => expected_size_bytes,
        _ => 0,
    }
}

/// True when a body stream ended cleanly before delivering its promised length.
///
/// `total_bytes` is `0` when neither `Content-Length` nor `Content-Range`
/// gave a length; there is nothing to compare against then, and the checksum
/// stays the only arbiter. A non-zero total is a promise the server made in
/// its own headers, so a clean stream end short of it means the transfer was
/// cut short without a socket error (a proxy closing the connection, a server
/// that died after its Content-Length). Hashing that partial file would fail
/// the checksum and the verification path would DELETE the `.part` file,
/// discarding every byte received so far and forcing a 100 MB restart on a
/// link that had almost finished. The partial is kept instead, so the next
/// attempt resumes it with a `Range` request.
fn download_ended_early(received_bytes: u64, total_bytes: u64) -> bool {
    total_bytes > 0 && received_bytes < total_bytes
}

/// Headroom kept free after an APK download completes (100 MiB).
///
/// The download stages a `.part` file and the verified APK coexists with the
/// pre-update SQLite snapshot the install step takes next, so the updater
/// refuses to begin when the cache volume cannot hold twice the APK plus this
/// margin. Matches the contract in docs/plans/_done/done-todo-android-updater.md
/// section 5.2: `(APK_SIZE * 2) + 100 MB`.
const DOWNLOAD_STORAGE_HEADROOM_BYTES: u64 = 100 * 1024 * 1024;

/// Free bytes an APK download requires before it may start, or `None` when
/// the manifest reported no size.
///
/// `None` is deliberate: a manifest without `size_bytes` must not be turned
/// into an invented requirement that blocks every download. A genuine size is
/// doubled with `saturating_mul` so an absurd manifest value saturates at
/// `u64::MAX` instead of wrapping to a tiny requirement that would let any
/// download start.
pub fn required_storage_bytes(apk_size_bytes: u64) -> Option<u64> {
    (apk_size_bytes > 0).then(|| {
        apk_size_bytes
            .saturating_mul(2)
            .saturating_add(DOWNLOAD_STORAGE_HEADROOM_BYTES)
    })
}

/// Decide whether `available_bytes` can hold an APK download of `apk_size_bytes`.
///
/// Returns the typed shortfall in whole MiB: `required_mb` is rounded up (never
/// understate what the operator must free) and `available_mb` rounded down
/// (never overstate what is free).
fn check_download_storage(available_bytes: u64, apk_size_bytes: u64) -> Result<(), AppError> {
    required_storage_bytes(apk_size_bytes)
        .map_or(Ok(()), |required| check_storage(available_bytes, required))
}

/// The typed shortfall both storage pre-flights refuse with, in whole MiB:
/// required rounded up (never understate what the operator must free),
/// available rounded down (never overstate what is free).
fn check_storage(available_bytes: u64, required_bytes: u64) -> Result<(), AppError> {
    const MIB: u64 = 1024 * 1024;
    (available_bytes >= required_bytes)
        .then_some(())
        .ok_or(AppError::InsufficientStorage {
            required_mb: required_bytes.div_ceil(MIB),
            available_mb: available_bytes / MIB,
        })
}

/// Refuse an APK download the cache volume cannot hold.
///
/// Runs after the already-verified-target early return and before any HTTP
/// request or `.part` file is opened or truncated, so a low-storage refusal
/// leaves an existing resumable partial intact. Fails OPEN when the
/// filesystem probe itself fails, matching the backup/restore pre-flight in
/// `kasirmu-bridge`: an unreadable statvfs must not block an update the OS
/// could still complete. A known shortfall is refused with
/// [`AppError::InsufficientStorage`].
fn ensure_storage_for_download(updates_dir: &Path, apk_size_bytes: u64) -> Result<(), AppError> {
    probe_available_bytes(updates_dir).map_or(Ok(()), |a| check_download_storage(a, apk_size_bytes))
}

/// Free bytes on the volume holding `dir`, or `None` when the probe fails:
/// both storage pre-flights fail open on an unreadable statvfs.
fn probe_available_bytes(dir: &Path) -> Option<u64> {
    platform_instance_guard::get_disk_space(dir)
        .ok()
        .map(|space| space.available_bytes)
}

/// Build the HTTP client used for the APK download.
///
/// Split out from the command body only so a test can hand it millisecond
/// budgets and prove the ceiling really fires; production always passes
/// [`DOWNLOAD_READ_TIMEOUT`] and [`DOWNLOAD_CONNECT_TIMEOUT`].
fn build_download_client(
    read_timeout: std::time::Duration,
    connect_timeout: std::time::Duration,
) -> Result<reqwest::Client, AppError> {
    reqwest::Client::builder()
        .read_timeout(read_timeout)
        .connect_timeout(connect_timeout)
        .redirect(update_redirect_policy())
        .no_proxy()
        .build()
        .map_err(|e| AppError::Internal(format!("Download client build: {e}")))
}

/// Stream a file through SHA-256 and return its hex digest.
///
/// Read failures are returned as errors rather than silently ending the hash.
/// Callers treat an error as "this file cannot be verified": the existing
/// target is re-downloaded and a partial file is left for the next resume.
async fn sha256_file(path: &Path) -> Result<String, AppError> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| AppError::Internal(format!("Verify open error: {e}")))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file
            .read(&mut buf)
            .await
            .map_err(|e| AppError::Internal(format!("Verify read error: {e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Whether an existing `.part` is already the whole APK, checksum-proven.
///
/// A crash after the last byte but before the rename leaves a complete
/// partial: resuming it asks for bytes past its end, draws a 416, and the
/// discard-and-re-request arm then re-downloads bytes already on disk. Hash
/// it first when its length says it could be complete -- exactly the
/// advertised size, or any length when no size was advertised (the checksum
/// arbitrates) -- but never past the download cap, so an absurd advertised
/// size cannot make an oversized file acceptable. A mismatch is not a
/// discard: the part may be a resumable prefix under a wrong advertised
/// size, so the resume/416 flow still decides its fate.
async fn part_is_complete(part: &Path, offset: u64, size: u64, sha: &str) -> bool {
    (size == 0 || offset == size)
        && (1..=download_cap_bytes(size)).contains(&offset)
        && sha256_file(part)
            .await
            .is_ok_and(|d| d.eq_ignore_ascii_case(sha))
}

/// Whether an APK download currently owns the updates directory.
///
/// Every download stages into `<name>.apk.part` and prunes every other
/// owned APK on success, so two concurrent calls are never independent:
/// the same version shares one `.part` both calls read, append to,
/// truncate, rename and delete under each other, and a different version's
/// prune deletes the partial still being written. One claim for the whole
/// directory is the honest granularity; a second call is refused rather
/// than queued, so the operator sees why nothing started and can retry
/// once the running download finishes. The claim is process state, not a
/// lock file, so a crash cannot leave a stale claim behind -- the `.part`
/// it was writing stays resumable by the next attempt, as before.
static APK_DOWNLOAD_CLAIMED: AtomicBool = AtomicBool::new(false);

/// RAII release for [`APK_DOWNLOAD_CLAIMED`]: dropping it, on any exit
/// path including cancellation, frees the slot for the next attempt.
struct ApkDownloadClaim;

impl Drop for ApkDownloadClaim {
    fn drop(&mut self) {
        APK_DOWNLOAD_CLAIMED.store(false, Ordering::Release);
    }
}

/// Claim the single APK-download slot, or `None` when one is running.
fn claim_apk_download() -> Option<ApkDownloadClaim> {
    APK_DOWNLOAD_CLAIMED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
        .then_some(ApkDownloadClaim)
}

/// Download APK streaming with resume and SHA-256 verification.
#[command]
#[specta::specta]
pub async fn start_apk_download(
    session_token: String,
    url: String,
    expected_sha256: String,
    file_name: String,
    expected_size_bytes: u64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;
    validate_update_url(&url, "APK download")?;
    validate_expected_sha256(&expected_sha256)?;

    // Held for the whole call: see APK_DOWNLOAD_CLAIMED. Taken before the
    // updates directory is touched, so a refused second call cannot create,
    // truncate, rename or prune anything the running download owns.
    let _download_claim = claim_apk_download().ok_or_else(|| {
        AppError::Invalid(
            "An APK download is already in progress; wait for it to finish".to_string(),
        )
    })?;

    let cache_dir = resolve_updater_cache_dir(app.path().app_cache_dir())?;

    let updates_dir = get_updates_dir(&cache_dir);
    tokio::fs::create_dir_all(&updates_dir)
        .await
        .map_err(|e| AppError::Internal(format!("Create updates dir: {e}")))?;

    let safe_file_name = safe_apk_file_name(&file_name)?;
    let part_path = updates_dir.join(format!("{safe_file_name}.part"));
    let target_path = updates_dir.join(&safe_file_name);

    // If final file already exists and valid, return early
    if target_path.exists() {
        if let Ok(digest) = sha256_file(&target_path).await
            && digest.eq_ignore_ascii_case(&expected_sha256)
        {
            // A verified copy is already here, so nothing below will run;
            // this exit path still owns the cache-bound rule.
            {
                let conn = state.db.lock().await;
                record_verified_apk(&conn, &safe_file_name, &expected_sha256)?;
            }
            prune_other_apks(&updates_dir, &target_path, &part_path).await;
            return Ok(target_path.to_string_lossy().to_string());
        }
        let _ = tokio::fs::remove_file(&target_path).await;
    }

    // A complete, checksum-proven `.part` (crash before the rename) needs no
    // request and no new space: rename and return before either gate below
    // can refuse or discard it.
    let mut initial_offset = tokio::fs::metadata(&part_path).await.map_or(0, |m| m.len());
    if part_is_complete(
        &part_path,
        initial_offset,
        expected_size_bytes,
        &expected_sha256,
    )
    .await
    {
        tokio::fs::rename(&part_path, &target_path)
            .await
            .map_err(|e| AppError::Internal(format!("Rename part to target: {e}")))?;
        {
            let conn = state.db.lock().await;
            record_verified_apk(&conn, &safe_file_name, &expected_sha256)?;
        }
        prune_other_apks(&updates_dir, &target_path, &part_path).await;
        return Ok(target_path.to_string_lossy().to_string());
    }

    // Storage pre-flight: the download must not begin (or truncate an existing
    // `.part`) unless the cache volume can hold the APK plus its headroom.
    // The verified-target return above skips this deliberately: a copy already
    // on disk needs no new space.
    ensure_storage_for_download(&updates_dir, expected_size_bytes)?;

    let client = build_download_client(DOWNLOAD_READ_TIMEOUT, DOWNLOAD_CONNECT_TIMEOUT)?;
    if download_exceeded_expected(initial_offset, 0, download_cap_bytes(expected_size_bytes)) {
        // A partial already longer than the APK it claims to be a prefix of
        // can never verify; resuming it only asks for an unsatisfiable range.
        let _ = tokio::fs::remove_file(&part_path).await;
        initial_offset = 0;
    }

    // Two requests at most: a ranged continuation, and -- when the server
    // answers 416 Range Not Satisfiable -- one fresh request without a Range
    // header. The 416 response body is the server's explanation, not the APK;
    // it must never be written into the `.part` file.
    let (mut response, content_range, is_resumed) = loop {
        let mut request = client.get(&url);
        if initial_offset > 0 {
            request = request.header("Range", format!("bytes={initial_offset}-"));
        }

        let candidate = request
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("Download request failed: {e}")))?;

        let candidate_range = candidate
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);

        match range_response_plan(candidate.status(), initial_offset) {
            RangePlan::Resume => {
                if resume_matches_requested_offset(candidate_range.as_deref(), initial_offset) {
                    break (candidate, candidate_range, true);
                }
                // A 206 that starts somewhere other than the offset we asked
                // for is not a continuation of the partial file. Appending it
                // would put the bytes at the wrong position and guarantee a
                // checksum failure, and taking the fragment as a fresh start
                // would fail the same way. Drop the partial so the next
                // attempt has no Range to resume from, then refuse this one.
                tracing::warn!(
                    attempted_offset = initial_offset,
                    content_range = candidate_range.as_deref().unwrap_or(""),
                    "discarding a partial download whose Content-Range does not match the request"
                );
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(AppError::Internal(format!(
                    "Server returned a partial range that does not continue the download (asked for offset {initial_offset}, got {})",
                    candidate_range.as_deref().unwrap_or("no Content-Range")
                )));
            }
            RangePlan::RestartFromZero => {
                if initial_offset > 0 {
                    // The server ignored the range and is sending the complete
                    // representation: the bytes on disk cannot be its prefix.
                    tracing::warn!(
                        attempted_offset = initial_offset,
                        status = %candidate.status(),
                        "discarding a partial download the server would not continue"
                    );
                    let _ = tokio::fs::remove_file(&part_path).await;
                }
                initial_offset = 0;
                break (candidate, candidate_range, false);
            }
            RangePlan::ReRequestFromZero => {
                // The partial is already at least as long as the server's copy.
                // A 416's body is an error page, not the APK, so drop the
                // partial and ask again without a Range header; the next
                // iteration consumes that fresh response as the whole file.
                tracing::warn!(
                    attempted_offset = initial_offset,
                    status = %candidate.status(),
                    "discarding a partial download the server would not continue"
                );
                let _ = tokio::fs::remove_file(&part_path).await;
                initial_offset = 0;
                continue;
            }
            RangePlan::Fail { status } => {
                return Err(AppError::Internal(format!(
                    "Server returned HTTP {status} on download"
                )));
            }
        }
    };

    // A non-resume arm starts the file over, and the byte counter with it: a
    // leftover offset would report progress above 100% and a negative
    // remaining time for a download that has not begun.
    let mut options = tokio::fs::OpenOptions::new();
    options.create(true).write(true);
    if is_resumed {
        options.append(true);
    } else {
        initial_offset = 0;
        options.truncate(true);
    }
    let mut file = options
        .open(&part_path)
        .await
        .map_err(|e| AppError::Internal(format!("Open part file: {e}")))?;

    let total_bytes = response_total_bytes(
        is_resumed,
        initial_offset,
        response.content_length(),
        content_range.as_deref(),
        expected_size_bytes,
    );

    let mut received_bytes = initial_offset;
    let mut last_progress_emit = Instant::now();
    let mut last_received_sample = received_bytes;
    let mut last_sample_time = Instant::now();

    while let Some(chunk) = response.chunk().await.map_err(|e| {
        // The partial file is deliberately left in place: the next attempt
        // resumes from it by Range rather than starting 100 MB over.
        AppError::Internal(format!(
            "Download stalled or failed after {received_bytes} of {total_bytes} bytes: {e}"
        ))
    })? {
        let cap_bytes = download_cap_bytes(expected_size_bytes);
        if download_exceeded_expected(received_bytes, chunk.len() as u64, cap_bytes) {
            // Longer than the manifest size (or the hard ceiling when no
            // size was advertised) cannot be the named APK. Drop the
            // partial too: it is not a resumable prefix of anything.
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(AppError::Invalid(format!(
                "Download exceeded the expected {cap_bytes} bytes; refusing it"
            )));
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| AppError::Internal(format!("Write chunk error: {e}")))?;

        received_bytes += chunk.len() as u64;

        if last_progress_emit.elapsed() >= std::time::Duration::from_millis(250)
            || received_bytes == total_bytes
        {
            let elapsed_sample = last_sample_time.elapsed().as_secs_f64();
            let bytes_delta = received_bytes.saturating_sub(last_received_sample);
            let speed = if elapsed_sample > 0.0 {
                (bytes_delta as f64 / elapsed_sample) as u64
            } else {
                0
            };
            let remaining = total_bytes.saturating_sub(received_bytes);
            // checked_div keeps the guard explicit: no division by zero, and no
            // branch that duplicates what the type system can express.
            let eta = remaining.checked_div(speed).unwrap_or(0);
            let percentage = if total_bytes > 0 {
                ((received_bytes as f64 / total_bytes as f64) * 100.0).min(100.0)
            } else {
                0.0
            };

            // R10 #3: the progress event rides the bridge's injected EventSink
            // (BridgeCtx::emitter), the same seam the delegated doors use, not a
            // raw AppHandle.
            if let Some(sink) = state.bridge_ctx().emitter {
                let payload = serde_json::to_value(DownloadProgressPayload {
                    received_bytes,
                    total_bytes,
                    percentage,
                    speed_bytes_per_sec: speed,
                    eta_seconds: eta,
                })
                .unwrap_or(serde_json::Value::Null);
                sink.emit("update-download-progress", payload);
            }

            last_progress_emit = Instant::now();
            last_received_sample = received_bytes;
            last_sample_time = Instant::now();
        }
    }

    if download_ended_early(received_bytes, total_bytes) {
        // The stream ended without an Err, but short of the length the
        // response promised. Do NOT fall through to the checksum: its mismatch
        // branch deletes the `.part` file, which would throw away every byte
        // received so far and force the next attempt to start from zero. Keep
        // the partial (flushed first) so the next request resumes it by Range.
        let _ = file.flush().await;
        drop(file);
        return Err(AppError::Internal(format!(
            "Download ended early after {received_bytes} of {total_bytes} bytes"
        )));
    }

    file.flush()
        .await
        .map_err(|e| AppError::Internal(format!("Flush error: {e}")))?;
    drop(file);

    // Compute full SHA-256. A read failure is propagated, not hashed as a
    // shorter file: the old `while let Ok(n) = read(...)` loop ended on an
    // error, reported the partial digest as a checksum mismatch and deleted
    // the resumable `.part` file. The failed read keeps the partial file so
    // the next attempt can resume.
    let computed_digest = sha256_file(&part_path).await?;

    if !computed_digest.eq_ignore_ascii_case(&expected_sha256) {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(AppError::Invalid(format!(
            "Checksum mismatch: expected {expected_sha256}, got {computed_digest}"
        )));
    }

    tokio::fs::rename(&part_path, &target_path)
        .await
        .map_err(|e| AppError::Internal(format!("Rename part to target: {e}")))?;

    {
        let conn = state.db.lock().await;
        record_verified_apk(&conn, &safe_file_name, &expected_sha256)?;
    }

    // ONLY on success, and only now. The renderer names each download after the
    // version and ABI it carries (`kasirmu-<version>-<abi>.apk`), so every
    // release lands in the cache under a new name and nothing removed the
    // previous one: ~27 MB per arm64 APK, ~105 MB universal, kept for the life
    // of the install. Pruning BEFORE the transfer is the tempting placement and
    // it is wrong — a download that then fails on a flaky link would have taken
    // the known-good APK with it, leaving the operator nothing to sideload.
    prune_other_apks(&updates_dir, &target_path, &part_path).await;

    Ok(target_path.to_string_lossy().to_string())
}

/// Filename prefix the pre-update writer uses, and the only prefix the pruner
/// may delete. `parse_pre_update_snapshot` strips this same constant to order
/// snapshots, so the writer and the pruner cannot drift.
const PRE_UPDATE_BACKUP_PREFIX: &str = "pre_update_";

/// Whether `name` is a pre-update snapshot this module wrote.
fn is_pre_update_snapshot(name: &str) -> bool {
    name.starts_with(PRE_UPDATE_BACKUP_PREFIX) && name.ends_with(".db")
}

/// Whether an existing file at `candidate` can serve as this attempt's
/// pre-update snapshot.
///
/// `VACUUM INTO` refuses to overwrite an existing destination, so a second
/// preparation inside the same second lands on the file the first attempt just
/// wrote. Reuse it only when it still opens read-only, passes
/// `PRAGMA integrity_check` and carries a schema through
/// `kasirmu_core::db::validate_candidate`: an empty or truncated file left by an
/// interrupted write must never be reported as a recovery point.
fn existing_snapshot_is_reusable(candidate: &Path) -> bool {
    let report = candidate
        .is_file()
        .then(|| kasirmu_core::db::validate_candidate(candidate));
    // `is_restorable` alone would accept a zero-byte file: SQLite opens it as
    // an empty database and `PRAGMA integrity_check` answers ok. A snapshot of
    // the store always carries `schema_migrations`, so require a schema id too.
    report.is_some_and(|r| r.verdict.is_restorable() && r.candidate_schema.is_some())
}

/// Which backup path an attempt may report after `VACUUM INTO`.
///
/// `written` is `Some` only when the snapshot was created by this call.
/// When it is `None`, an existing file at `backup_target` is reused only if
/// `existing_snapshot_is_reusable` accepts it; every other outcome goes
/// through `require_pre_update_backup`, which fails closed -- including a
/// missing snapshot with no writer error to report, which must never be
/// read as "the backup exists".
fn backup_path_for_attempt(
    written: Option<String>,
    backup_target: &Path,
    backup_error: Option<&str>,
) -> Result<Option<String>, AppError> {
    let path = if let Some(path) = written {
        Some(path)
    } else if existing_snapshot_is_reusable(backup_target) {
        tracing::info!(
            path = %backup_target.display(),
            "reusing the existing pre-update snapshot for this attempt"
        );
        Some(backup_target.to_string_lossy().to_string())
    } else {
        // `require_pre_update_backup(None)` means "the backup exists", so a
        // missing snapshot must never reach it without an error: synthesize
        // one when the writer reported none, rather than reporting ready
        // with no recovery point.
        let error = backup_error.unwrap_or("no snapshot was written or found reusable");
        tracing::warn!("VACUUM INTO pre-update backup warning: {error}");
        require_pre_update_backup(Some(error))?;
        None
    };
    // ADR-87 D5: this snapshot is a database copy in the cache
    // directory; it carries no named API keys, whether this attempt
    // wrote it or reuses one an older build left behind. A strip
    // failure removes the snapshot and fails the preparation closed,
    // like a failed VACUUM INTO.
    if let Some(path) = &path {
        platform_core::database::wipe_api_keys_in_file(Path::new(path)).map_err(|e| {
            let _ = std::fs::remove_file(path);
            AppError::Internal(format!(
                "stripping API keys from the pre-update snapshot failed: {e}"
            ))
        })?;
    }
    Ok(path)
}

/// Delete all but the newest `keep` pre-update backups in `backup_dir`.
///
/// Ordering is by the timestamp PARSED OUT of the name, never by the name and
/// never by modification time. Parse, because the name is
/// `pre_update_<version>_<timestamp>.db` and the version sorts before the
/// timestamp: comparing names ranks every snapshot of a newer version above
/// every snapshot of an older one, so the first attempt after an update would
/// rank the backup it just wrote BELOW older pre-update files and delete it.
/// Parse rather than use mtime, because mtime is a filesystem property that a
/// copy, a restore or a clock step can move; the stamp in the name is the
/// writer's own record of when it ran. Anything unparseable, and anything that
/// does not carry the prefix, is left alone -- this may only delete files it
/// wrote.
///
/// Best effort by design: the backup this call runs after has already been
/// verified, and failing an update because an OLD snapshot could not be deleted
/// would trade a real upgrade for tidiness. Errors are logged, never returned.
async fn prune_pre_update_backups(backup_dir: &Path, keep: usize) {
    if keep == 0 {
        // `snapshots.len() - keep` below would underflow, and a caller asking
        // for zero would be asking to delete a snapshot it just verified. The
        // bound has no meaning without at least one survivor.
        tracing::warn!("pre-update backup retention of 0 ignored; keeping at least one");
        return;
    }

    let mut snapshots: Vec<PreUpdateSnapshot> = dir_entries(backup_dir)
        .await
        .iter()
        .filter_map(|path| path.file_name()?.to_str())
        .filter_map(parse_pre_update_snapshot)
        .collect();

    if snapshots.len() <= keep {
        return;
    }
    snapshots.sort_by_key(|left| left.written_at);

    // Oldest first, and only the surplus: the newest `keep` are the ones that
    // may still be needed.
    let surplus = snapshots.len() - keep;
    for stale in snapshots.into_iter().take(surplus) {
        let stale = backup_dir.join(&stale.name);
        if let Err(error) = tokio::fs::remove_file(&stale).await {
            tracing::warn!(
                path = %stale.display(),
                %error,
                "could not delete a stale pre-update backup"
            );
        } else {
            tracing::info!(
                path = %stale.display(),
                "deleted a stale pre-update backup"
            );
        }
    }
}

/// Whether an update may proceed when its pre-update safety backup could not be
/// written. `None` means the backup exists; `Some(_)` carries the writer's error.
///
/// Fail closed, for the same reason the desktop shell does: `createBackup()` in
/// `ui/src/hooks/useUpdaterInstall.ts:178` rejects and the banner stays up with the error
/// instead of installing, and this command takes the tablet's ONLY pre-update backup — the one whose
/// only recovery route is by hand (UPDR-01). A tablet update that installs with no
/// recovery point is the state UPDR-01 in `docs/records/findings/audit-open-findings.md`
/// exists to describe, and a logcat warning is not a refusal anyone can act on.
///
/// The refusal is cheap: `executeInstall` in
/// `ui/src/features/settings/screens/UpdateSettingsCard.tsx` already turns this command's
/// error into a localized message and installs nothing, so the operator reads one
/// sentence instead of losing the ability to roll back an APK swap.
fn require_pre_update_backup(backup_error: Option<&str>) -> Result<(), AppError> {
    backup_error.map_or(Ok(()), |error| {
        Err(AppError::Internal(format!(
            "the pre-update safety backup failed ({error}); refusing to install an update with no recovery point"
        )))
    })
}

/// Headroom kept free alongside the pre-update snapshot (50 MiB).
///
/// Matches the backup/restore pre-flight in `kasirmu-bridge`: the snapshot is
/// about the size of the live database, and leaving a margin means a nearly
/// full cache volume is refused with a readable shortfall instead of a SQLite
/// "database or disk is full" error halfway through `VACUUM INTO`.
const PRE_UPDATE_BACKUP_HEADROOM_BYTES: u64 = 50 * 1024 * 1024;

/// Free bytes the pre-update snapshot needs for a database of `db_size_bytes`.
///
/// Saturating rather than wrapping: a huge or corrupt page count must produce
/// a huge requirement, never a tiny one that lets the snapshot start.
pub fn required_backup_storage_bytes(db_size_bytes: u64) -> u64 {
    db_size_bytes.saturating_add(PRE_UPDATE_BACKUP_HEADROOM_BYTES)
}

/// Size of the live database in bytes, read from SQLite's own page counters.
///
/// `PRAGMA page_count` reflects the current connection's view (including a WAL
/// written by another connection), so this is the size `VACUUM INTO` will
/// write rather than a possibly stale file length.
fn current_database_size_bytes(conn: &rusqlite::Connection) -> u64 {
    let pragma = |name: &str, fallback: i64| {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap_or(fallback)
    };
    (pragma("page_count", 0).max(0) as u64).saturating_mul(pragma("page_size", 4096).max(0) as u64)
}

/// Decide whether `available_bytes` can hold a pre-update snapshot of
/// `db_size_bytes`.
///
/// Returns the same typed shortfall as the download pre-flight, in whole MiB
/// (required rounded up, available rounded down), so the operator gets one
/// localized "free up space" message for both phases.
pub fn check_backup_storage(available_bytes: u64, db_size_bytes: u64) -> Result<(), AppError> {
    check_storage(
        available_bytes,
        required_backup_storage_bytes(db_size_bytes),
    )
}

/// Refuse a pre-update snapshot the cache volume cannot hold.
///
/// Fails OPEN when the filesystem probe itself fails, matching the download
/// pre-flight and the bridge backup/restore pre-flight: an unreadable statvfs
/// must not block an update the OS could still complete. A known shortfall is
/// refused with [`AppError::InsufficientStorage`], before `VACUUM INTO` starts.
fn ensure_storage_for_backup(backup_dir: &Path, db_size_bytes: u64) -> Result<(), AppError> {
    probe_available_bytes(backup_dir).map_or(Ok(()), |a| check_backup_storage(a, db_size_bytes))
}

/// A pre-update snapshot, as the pruner and the lookup see it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PreUpdateSnapshot {
    /// The snapshot's own file name.
    name: String,
    /// The instant encoded in the name, used for ordering.
    written_at: chrono::NaiveDateTime,
}

/// Parse a snapshot name into its ordering key.
///
/// The writer names a snapshot `pre_update_<version>_<timestamp>.db` with
/// `%Y%m%d_%H%M%S`; this pulls the timestamp back out. Ordering by the parsed
/// instant, never by the file name, because the version sits BEFORE the
/// timestamp in the name: after an update to 0.0.42, lexical order ranks every
/// 0.0.42 snapshot above every 0.0.41 one, so a name comparison calls an old
/// 0.0.42 file newer than the 0.0.41 backup the current attempt just wrote.
/// Returns `None` for anything this module did not write, which keeps the
/// pruner from deleting files it does not own.
fn parse_pre_update_snapshot(name: &str) -> Option<PreUpdateSnapshot> {
    if !is_pre_update_snapshot(name) {
        return None;
    }
    let stem = name
        .strip_prefix(PRE_UPDATE_BACKUP_PREFIX)?
        .strip_suffix(".db")?;
    // The stamp itself contains an underscore (`%Y%m%d_%H%M%S`), so it is the
    // last TWO underscore-separated segments, and the version is everything
    // before them.
    let mut tail = stem.rsplitn(3, '_');
    let time = tail.next()?;
    let date = tail.next()?;
    // The version is everything before the stamp; absent or empty means the
    // writer did not produce this name, however parseable the stamp is.
    if !tail.next().is_some_and(owned_name_stem) {
        return None;
    }
    let written_at =
        chrono::NaiveDateTime::parse_from_str(&format!("{date}_{time}"), "%Y%m%d_%H%M%S").ok()?;
    Some(PreUpdateSnapshot {
        name: name.to_string(),
        written_at,
    })
}

/// Persist the two rollback markers for an install attempt, atomically.
///
/// `updater.previous_version` and `updater.last_backup_path` are a PAIR: the
/// banner reads the version and the backup path as one recovery point. They used
/// to be written with two bare `execute` calls outside any transaction, so a
/// failure on the second write (or a process kill between them) left the version
/// naming the replaced build while the backup path still named an older,
/// possibly pruned file — a recovery point that cannot be restored. One
/// transaction makes the pair all-or-nothing, the same rule every other DB write
/// in this workspace follows.
fn save_pre_update_markers(
    conn: &rusqlite::Connection,
    previous_version: &str,
    backup_path: Option<&str>,
) -> Result<(), AppError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![SETTING_PREVIOUS_VERSION, previous_version],
    )
    .map_err(|e| AppError::Internal(format!("Save previous version: {e}")))?;
    if let Some(bp) = backup_path {
        tx.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            rusqlite::params![SETTING_LAST_BACKUP_PATH, bp],
        )
        .map_err(|e| AppError::Internal(format!("Save last backup path: {e}")))?;
    }
    tx.commit()
        .map_err(|e| AppError::Internal(format!("Commit updater markers: {e}")))?;
    Ok(())
}

/// Create safety SQLite backup snapshot before installing update.
#[command]
#[specta::specta]
pub async fn prepare_and_launch_update(
    session_token: String,
    apk_path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PrepareUpdateResult, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_EDIT).await?;

    let path = PathBuf::from(&apk_path);
    if !path.exists() {
        return Err(AppError::Invalid(format!(
            "Target APK file does not exist: {apk_path}"
        )));
    }

    let cache_dir = resolve_updater_cache_dir(app.path().app_cache_dir())?;

    let updates_dir = get_updates_dir(&cache_dir);
    if !is_managed_apk_path(&path, &updates_dir).await {
        return Err(AppError::Invalid(format!(
            "Refusing to install an APK outside the updater's downloads: {apk_path}"
        )));
    }

    // Re-verify the bytes against the digest the download proved,
    // before the backup or markers move for a file that may have
    // been swapped or corrupted since.
    let record = {
        let conn = state.db.lock().await;
        verified_apk_record(&conn)
    };
    require_verified_apk(&path, record).await?;

    let backup_dir = cache_dir.join("backups");
    let _ = tokio::fs::create_dir_all(&backup_dir).await;

    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let timestamp = chrono::Utc::now().format("%Y%m%d_%H%M%S");
    let backup_filename = format!("pre_update_{current_version}_{timestamp}.db");
    let backup_target = backup_dir.join(&backup_filename);

    let backup_str = backup_target.to_string_lossy().to_string();

    // Pre-flight the cache volume before taking the snapshot: the download
    // pre-flight covered the download phase only, and the vault can grow
    // between download and install. A reusable snapshot already at this
    // attempt's path needs no new space, so the check is skipped for it (the
    // same rule the download pre-flight applies to an already-verified APK).
    // Read the size under the connection lock and DROP it before the
    // filesystem probe, so statvfs never stalls every other command waiting
    // on the connection (BR-C4).
    if !existing_snapshot_is_reusable(&backup_target) {
        let db_size_bytes = {
            let conn = state.db.lock().await;
            current_database_size_bytes(&conn)
        };
        ensure_storage_for_backup(&backup_dir, db_size_bytes)?;
    }

    // Perform safe SQLite snapshot via global db connection
    let db_guard = state.db.lock().await;

    let backup_result = db_guard.execute("VACUUM INTO ?1", rusqlite::params![backup_str]);

    // `VACUUM INTO` refuses a destination that already exists. Two preparations
    // inside the same clock second share a file name, so a retry after an
    // interrupted handoff used to fail closed even though the first attempt's
    // snapshot was sitting on disk. Reuse an existing file only when it still
    // validates as a restorable snapshot; every other failure stays fail-closed.
    let backup_error = backup_result.as_ref().err().map(ToString::to_string);
    let written = backup_result.ok().map(|_| backup_str.clone());
    let backup_path_opt =
        backup_path_for_attempt(written, &backup_target, backup_error.as_deref())?;

    // Save previous version and backup path in settings as ONE transaction.
    // Both writes are fail-closed, and deliberately so: `require_pre_update_backup`
    // above refuses an update whose backup could not be taken, and the symmetric
    // refusal here is for the metadata that names it. Discarding the error (the
    // old `let _ =`) left a backup on disk with no settings row pointing at it,
    // so the rollback path would find no previous version and no last backup path
    // — silent, one round later. The pair is also atomic (save_pre_update_markers
    // uses one transaction): a failure on the second write used to leave the
    // version naming a recovery point the backup path did not.
    save_pre_update_markers(&db_guard, &current_version, backup_path_opt.as_deref())?;
    drop(db_guard);

    // Bound the cache directory. The snapshot just written is now the newest, so
    // pruning here keeps the recovery point that matters and discards only older
    // attempts. Deliberately after the two settings writes: those name the backup
    // this call produced, and a prune that ran first could delete a file the same
    // call was about to depend on.
    prune_pre_update_backups(&backup_dir, PRE_UPDATE_BACKUP_RETENTION).await;

    Ok(PrepareUpdateResult {
        ready: true,
        apk_path,
        backup_path: backup_path_opt,
        previous_version: current_version,
    })
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod tests;
