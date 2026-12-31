//! Android self-update manifest contract and the pure update decision.
//!
//! The tablet shell (`apps/mobile-tauri/src/commands/updater.rs`) owns the
//! network fetch, the resumable APK download, the pre-update backup and the
//! installer handoff. Everything that is a pure function of a fetched
//! manifest -- the manifest/DTO shapes, ABI asset selection, version
//! comparison, the digest shape check, [`decide_update`], and the pure
//! download arithmetic (Content-Range parsing, resume/total/overshoot
//! rules, storage requirements) -- lives here
//! instead: pure computation and value types, no IO, which is this tier's
//! rule. The one shell-owned input is the URL trust verdict, injected into
//! [`decide_update`] as a predicate because the rule parses URLs with the
//! shell's HTTP client types.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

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

/// Determine optimal ABI key matching this device architecture.
pub fn detect_device_abi() -> &'static str {
    #[cfg(target_arch = "aarch64")]
    {
        "android-arm64-v8a"
    }
    #[cfg(target_arch = "arm")]
    {
        "android-armeabi-v7a"
    }
    #[cfg(target_arch = "x86_64")]
    {
        "android-universal"
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm", target_arch = "x86_64")))]
    {
        "android-universal"
    }
}

/// Select matching asset from platforms map: exact ABI -> android-universal.
pub fn select_platform_asset<S: std::hash::BuildHasher>(
    platforms: &HashMap<String, AndroidPlatformAsset, S>,
    device_abi: &str,
) -> Option<(String, AndroidPlatformAsset)> {
    if let Some(asset) = platforms.get(device_abi) {
        return Some((device_abi.to_string(), asset.clone()));
    }
    if let Some(asset) = platforms.get("android-universal") {
        return Some(("android-universal".to_string(), asset.clone()));
    }
    None
}

/// Parse a version string into its numeric components.
///
/// One parser for both rules below, so "is there an update" and "is this build
/// still supported" cannot disagree about what `0.0.42` means.
fn parse_version(v: &str) -> Vec<u32> {
    v.trim_start_matches('v')
        .split('.')
        .filter_map(|part| part.parse::<u32>().ok())
        .collect()
}

/// Compare two semver version strings (e.g. "0.0.41" and "0.0.42").
/// Returns true if remote is strictly newer than current.
pub fn is_version_newer(current: &str, remote: &str) -> bool {
    parse_version(remote) > parse_version(current)
}

/// Whether `current` is older than `minimum`.
///
/// Fail-OPEN on a version it cannot parse: `parse_version` yields an empty Vec
/// for anything non-numeric, and an empty Vec compares below every real one. A
/// manifest that ships a typo in `min_supported_version` must not lock every
/// tablet in the field out of the update flow — the operator can still install.
/// Returns false when the manifest states no minimum at all.
pub fn is_below_min_supported(current: &str, minimum: Option<&str>) -> bool {
    let Some(minimum) = minimum else {
        return false;
    };
    if minimum.trim().is_empty() {
        return false;
    }
    let floor = parse_version(minimum);
    if floor.is_empty() {
        return false;
    }
    let running = parse_version(current);
    if running.is_empty() {
        return false;
    }
    running < floor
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
///
/// `url_is_trusted` is injected by the shell: the trust rule itself parses
/// URLs with the shell's HTTP client types, which this tier must not depend
/// on, so the decision takes the verdict as a predicate instead. The shell
/// passes its HTTPS-or-loopback rule; nothing here weakens it.
pub fn decide_update(
    manifest: AndroidUpdateManifest,
    current_version: &str,
    device_abi: &str,
    url_is_trusted: impl Fn(&str) -> bool,
) -> UpdateCheckResult {
    let newer = is_version_newer(current_version, &manifest.version);
    let selected_asset = select_platform_asset(&manifest.platforms, device_abi);

    // An asset outside the trust boundary (plain-HTTP url, malformed digest)
    // is not installable: offering it would let a rewritten manifest verify
    // its own APK. It reads as release_without_asset, not as up to date.
    let selected_asset = selected_asset.filter(|(_, asset)| {
        url_is_trusted(&asset.url) && sha256_hex_is_well_formed(&asset.sha256)
    });
    let (abi_matched, download_url, file_size_bytes, sha256) = match selected_asset {
        Some((platform, asset)) => (
            Some(platform),
            Some(asset.url),
            Some(asset.size_bytes),
            Some(asset.sha256),
        ),
        None => (None, None, None, None),
    };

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

/// Whether `digest` is shaped like a SHA-256 hex digest.
pub fn sha256_hex_is_well_formed(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Read the complete representation length out of a `Content-Range` header.
///
/// A `206 Partial Content` response is required to carry
/// `Content-Range: bytes <start>-<end>/<total>` (RFC 9110 §14.4). Only the
/// total after the slash is used here; a `*` total means the server does not
/// know it, and a non-bytes unit or a malformed value is ignored rather than
/// guessed at.
pub fn parse_content_range_total(value: &str) -> Option<u64> {
    let (unit, rest) = value.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (_, total) = rest.trim().split_once('/')?;
    total.trim().parse::<u64>().ok()
}

/// Read the first byte position out of a `Content-Range` header.
///
/// `Content-Range: bytes <start>-<end>/<total>` names the first byte of the
/// response body. A `206` whose start does not equal the offset we asked for is
/// not a continuation of the partial file on disk — appending it would put the
/// bytes at the wrong position and guarantee a checksum failure.
pub fn parse_content_range_start(value: &str) -> Option<u64> {
    let (unit, rest) = value.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, _) = rest.trim().split_once('/')?;
    let (start, _) = range.split_once('-')?;
    start.trim().parse::<u64>().ok()
}

/// True when a resumed `206` continues from the offset already on disk.
///
/// Only a parseable start that disagrees refuses the resume. A missing or
/// malformed `Content-Range` keeps the old lenient behaviour: the server said
/// `206`, we asked for `Range: bytes=<offset>-`, and the checksum still verifies
/// the finished APK. Refusing there would break servers that omit the header.
pub fn resume_matches_requested_offset(content_range: Option<&str>, offset: u64) -> bool {
    match content_range.and_then(parse_content_range_start) {
        Some(start) => start == offset,
        None => true,
    }
}

/// The full size of the APK being downloaded, for the progress payload.
///
/// A resumed 206 response can omit `Content-Length` (chunked transfer, or a
/// transparently decoded gzip body, where reqwest reports no length), and the
/// old arithmetic `initial_offset + content_length.unwrap_or(0)` then returned
/// the offset already on disk as the total: the card showed 100% and zero
/// seconds remaining before a single new byte arrived. The total from
/// `Content-Range` is authoritative for a 206; the content-length sum remains
/// the fallback for a server that does not send the header.
pub fn response_total_bytes(
    is_resumed: bool,
    initial_offset: u64,
    content_length: Option<u64>,
    content_range: Option<&str>,
) -> u64 {
    if is_resumed {
        if let Some(total) = content_range.and_then(parse_content_range_total) {
            return total;
        }
        initial_offset + content_length.unwrap_or(0)
    } else {
        content_length.unwrap_or(0)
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
pub fn download_ended_early(received_bytes: u64, total_bytes: u64) -> bool {
    total_bytes > 0 && received_bytes < total_bytes
}

/// True when accepting `chunk_len` more bytes would exceed the manifest size.
///
/// The storage pre-flight trusts `expected_size_bytes`, but nothing bounded
/// the stream itself: a server could send bytes forever and fill the cache
/// volume, because the checksum only runs after the stream ends. A body
/// longer than the manifest size cannot be the APK the digest names, so the
/// chunk that crosses the bound refuses the download. `expected == 0` means
/// the manifest stated no size; there is no bound to enforce then and the
/// checksum stays the arbiter (the same rule as `download_ended_early`).
pub fn download_exceeded_expected(
    received_bytes: u64,
    chunk_len: u64,
    expected_bytes: u64,
) -> bool {
    expected_bytes > 0 && received_bytes.saturating_add(chunk_len) > expected_bytes
}

/// Headroom kept free after an APK download completes (100 MiB).
///
/// The download stages a `.part` file and the verified APK coexists with the
/// pre-update SQLite snapshot the install step takes next, so the updater
/// refuses to begin when the cache volume cannot hold twice the APK plus this
/// margin. Matches the contract in docs/plans/_done/done-todo-android-updater.md
/// section 5.2: `(APK_SIZE * 2) + 100 MB`.
pub const DOWNLOAD_STORAGE_HEADROOM_BYTES: u64 = 100 * 1024 * 1024;

/// Free bytes an APK download requires before it may start, or `None` when
/// the manifest reported no size.
///
/// `None` is deliberate: a manifest without `size_bytes` must not be turned
/// into an invented requirement that blocks every download. A genuine size is
/// doubled with `saturating_mul` so an absurd manifest value saturates at
/// `u64::MAX` instead of wrapping to a tiny requirement that would let any
/// download start.
pub fn required_storage_bytes(apk_size_bytes: u64) -> Option<u64> {
    if apk_size_bytes == 0 {
        return None;
    }
    Some(
        apk_size_bytes
            .saturating_mul(2)
            .saturating_add(DOWNLOAD_STORAGE_HEADROOM_BYTES),
    )
}

/// Headroom kept free alongside the pre-update snapshot (50 MiB).
///
/// Matches the backup/restore pre-flight in `kasirmu-bridge`: the snapshot is
/// about the size of the live database, and leaving a margin means a nearly
/// full cache volume is refused with a readable shortfall instead of a SQLite
/// "database or disk is full" error halfway through `VACUUM INTO`.
pub const PRE_UPDATE_BACKUP_HEADROOM_BYTES: u64 = 50 * 1024 * 1024;

/// Free bytes the pre-update snapshot needs for a database of `db_size_bytes`.
///
/// Saturating rather than wrapping: a huge or corrupt page count must produce
/// a huge requirement, never a tiny one that lets the snapshot start.
pub fn required_backup_storage_bytes(db_size_bytes: u64) -> u64 {
    db_size_bytes.saturating_add(PRE_UPDATE_BACKUP_HEADROOM_BYTES)
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod tests;
