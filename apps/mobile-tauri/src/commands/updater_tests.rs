//! Unit tests for Android In-App Self-Updater commands.

use super::*;
use std::collections::HashMap;

#[test]
fn test_version_newer_comparison() {
    assert!(is_version_newer("0.0.41", "0.0.42"));
    assert!(is_version_newer("0.0.41", "0.1.0"));
    assert!(is_version_newer("0.0.41", "1.0.0"));
    assert!(is_version_newer("0.0.41", "v0.0.42"));
    assert!(!is_version_newer("0.0.41", "0.0.41"));
    assert!(!is_version_newer("0.0.41", "0.0.40"));
    assert!(!is_version_newer("0.0.41", "0.0.39"));
}

#[test]
fn test_select_platform_asset_exact_match() {
    let mut platforms = HashMap::new();
    platforms.insert(
        "android-arm64-v8a".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/arm64.apk".to_string(),
            sha256: "a".repeat(64),
            size_bytes: 50_000_000,
        },
    );
    platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/universal.apk".to_string(),
            sha256: "b".repeat(64),
            size_bytes: 80_000_000,
        },
    );

    let (key, asset) = select_platform_asset(&platforms, "android-arm64-v8a").unwrap();
    assert_eq!(key, "android-arm64-v8a");
    assert_eq!(asset.url, "https://example.com/arm64.apk");
    assert_eq!(asset.size_bytes, 50_000_000);
}

#[test]
fn test_select_platform_asset_universal_fallback() {
    let mut platforms = HashMap::new();
    platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/universal.apk".to_string(),
            sha256: "b".repeat(64),
            size_bytes: 80_000_000,
        },
    );

    let (key, asset) = select_platform_asset(&platforms, "android-x86_64").unwrap();
    assert_eq!(key, "android-universal");
    assert_eq!(asset.url, "https://example.com/universal.apk");
}

#[test]
fn test_select_platform_asset_missing() {
    let mut platforms = HashMap::new();
    platforms.insert(
        "android-armeabi-v7a".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/v7a.apk".to_string(),
            sha256: "abc123v7a".to_string(),
            size_bytes: 40_000_000,
        },
    );

    let result = select_platform_asset(&platforms, "android-arm64-v8a");
    assert!(result.is_none());
}

#[test]
fn an_impossible_size_asset_does_not_shadow_the_universal_build() {
    // The size is part of the trust boundary the URL and digest
    // already form: the generator always emits the real byte count,
    // so 0 names an empty file the install step refuses as not a
    // managed APK, and past MAX_APK_DOWNLOAD_BYTES the download cap
    // refuses the body before the checksum can ever pass. Offering
    // either as this device's update -- and letting it shadow a
    // universal build that could install -- strands the tablet on
    // a download that cannot finish. (Driven through decide_update:
    // after the foundation extraction the boundary is enforced in
    // that wrapper before selection, not inside select_platform_asset.)
    for size_bytes in [0, MAX_APK_DOWNLOAD_BYTES + 1] {
        let mut manifest = manifest_at("0.0.42", None, Some("https://example.com/arm64.apk"));
        manifest
            .platforms
            .get_mut("android-arm64-v8a")
            .expect("asset")
            .size_bytes = size_bytes;
        manifest.platforms.insert(
            "android-universal".to_string(),
            AndroidPlatformAsset {
                url: "https://example.com/universal.apk".to_string(),
                sha256: "b".repeat(64),
                size_bytes: 80_000_000,
            },
        );
        let result = decide_update(manifest.clone(), "0.0.41", "android-arm64-v8a");
        assert!(result.update_available, "size {size_bytes} must not shadow");
        assert_eq!(
            result.abi_matched.as_deref(),
            Some("android-universal"),
            "size {size_bytes} must not shadow"
        );
        assert_eq!(result.file_size_bytes, Some(80_000_000));

        manifest.platforms.remove("android-universal");
        let result = decide_update(manifest, "0.0.41", "android-arm64-v8a");
        assert!(
            !result.update_available && result.download_url.is_none(),
            "size {size_bytes} alone is no installable asset"
        );
        assert!(result.release_without_asset);
    }
    // The cap itself stays installable: the download cap admits a
    // body of exactly MAX_APK_DOWNLOAD_BYTES.
    let mut manifest = manifest_at("0.0.42", None, Some("https://example.com/arm64.apk"));
    manifest
        .platforms
        .get_mut("android-arm64-v8a")
        .expect("asset")
        .size_bytes = MAX_APK_DOWNLOAD_BYTES;
    let result = decide_update(manifest, "0.0.41", "android-arm64-v8a");
    assert!(result.update_available);
    assert_eq!(result.file_size_bytes, Some(MAX_APK_DOWNLOAD_BYTES));
}

#[test]
fn an_unsatisfiable_range_restarts_instead_of_failing_forever() {
    use reqwest::StatusCode;
    // The wedge: `416` for a partial file that is already as long as the
    // server's copy. It must discard the partial and start over, not fail.
    assert_eq!(
        range_response_plan(StatusCode::RANGE_NOT_SATISFIABLE, 500),
        RangePlan::ReRequestFromZero
    );
    // 416 with nothing on disk is a server-side oddity: there is no partial to
    // discard and no range was requested, so it is a plain failure.
    assert_eq!(
        range_response_plan(StatusCode::RANGE_NOT_SATISFIABLE, 0),
        RangePlan::Fail {
            status: StatusCode::RANGE_NOT_SATISFIABLE
        }
    );
}

#[test]
fn a_server_that_ignores_the_range_starts_the_file_over() {
    use reqwest::StatusCode;
    // A plain 200 to a ranged request means the whole body is being sent, so
    // the partial file must be replaced, not appended to.
    assert_eq!(
        range_response_plan(StatusCode::OK, 4096),
        RangePlan::RestartFromZero
    );
    assert_eq!(
        range_response_plan(StatusCode::PARTIAL_CONTENT, 4096),
        RangePlan::Resume
    );
    // A 206 nobody asked for is a fragment; writing it as a whole APK only
    // fails later at the checksum, so refuse it at the status instead.
    assert_eq!(
        range_response_plan(StatusCode::PARTIAL_CONTENT, 0),
        RangePlan::Fail {
            status: StatusCode::PARTIAL_CONTENT
        }
    );
}

#[test]
fn the_download_retries_a_416_without_writing_its_error_body() {
    // A 416's body is an error page, not the APK. The plan must say RE-REQUEST,
    // not "restart from zero", so the loop issues a fresh request without a
    // Range header instead of hashing the explanation as the download.
    use reqwest::StatusCode;
    assert_eq!(
        range_response_plan(StatusCode::RANGE_NOT_SATISFIABLE, 500),
        RangePlan::ReRequestFromZero
    );
    // A 200 to a ranged request is already the complete representation: that
    // arm must keep consuming the response, not re-request it.
    assert_eq!(
        range_response_plan(StatusCode::OK, 500),
        RangePlan::RestartFromZero
    );

    // Source pin: the ReRequestFromZero arm must actually continue the loop
    // (and reset the offset) after deleting the partial. Reverting it to a
    // break/fall-through compiles and the unit test above stays green.
    let src = include_str!("updater.rs");
    let live = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let arm_start = live
        .find("RangePlan::ReRequestFromZero => {")
        .expect("the download must handle the re-request plan");
    let arm_end = live[arm_start..]
        .find("RangePlan::Fail")
        .map(|offset| arm_start + offset)
        .expect("the Fail arm must follow the re-request arm");
    let arm = &live[arm_start..arm_end];
    assert!(
        arm.contains("let _ = tokio::fs::remove_file(&part_path).await;"),
        "the 416 arm must discard the stale partial before retrying"
    );
    assert!(
        arm.contains("initial_offset = 0;"),
        "the 416 arm must clear the offset so the retry sends no Range header"
    );
    assert!(
        arm.contains("continue;"),
        "the 416 arm must continue to the fresh request instead of breaking out with the error body"
    );
}

#[test]
fn server_and_transport_errors_are_not_silently_restarted() {
    use reqwest::StatusCode;
    for status in [
        StatusCode::NOT_FOUND,
        StatusCode::INTERNAL_SERVER_ERROR,
        StatusCode::FORBIDDEN,
    ] {
        assert_eq!(
            range_response_plan(status, 1024),
            RangePlan::Fail { status },
            "{status} must fail the download rather than restart it"
        );
    }
}

/// Removing the pruner's CALL left every test green — the recurring
/// "enforced but never invoked" shape this crate has been caught by before
/// (see `the_install_path_actually_prunes_the_backup_directory`). The body is
/// pinned here: the call must exist, and it must sit on the SUCCESS paths only.
#[test]
fn the_download_path_actually_prunes_the_update_cache() {
    let source = include_str!("updater.rs");
    let code_lines: Vec<&str> = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();

    let calls = code_lines
        .iter()
        .filter(|line| line.contains("prune_other_apks(&updates_dir"))
        .count();
    assert!(
        calls >= 2,
        "start_apk_download no longer prunes the update cache on both success paths (found {calls}), so the cache grows by one full APK per release"
    );

    // The failure paths return before the rename, so no call may precede the
    // first `if target_path.exists()` branch — pruning there would delete the
    // known-good APK before its replacement has even been downloaded.
    let first_branch = code_lines
        .iter()
        .position(|line| line.contains("if target_path.exists()"))
        .expect("the early-return branch disappeared");
    let first_call = code_lines
        .iter()
        .position(|line| line.contains("prune_other_apks(&updates_dir"))
        .expect("no pruner call");
    assert!(
        first_call > first_branch,
        "the pruner runs before the cache is consulted, so a failed download would delete the APK the operator could still sideload"
    );
}
#[tokio::test]
async fn a_new_download_retires_the_previous_apks_and_nothing_else() {
    // The renderer names each download after the version it carries, so every
    // release arrives under a NEW name and the cache grew by one full APK per
    // update, forever.
    let dir = tempfile::tempdir().expect("temp dir");
    let current = dir.path().join("kasirmu-0.0.42-android-arm64-v8a.apk");
    std::fs::write(&current, b"the download in flight").expect("seed the current apk");
    std::fs::write(
        dir.path().join("kasirmu-0.0.41-android-arm64-v8a.apk"),
        b"an older release",
    )
    .expect("seed an old apk");
    std::fs::write(
        dir.path().join("kasirmu-0.0.40-android-universal.apk.part"),
        b"an abandoned partial",
    )
    .expect("seed a partial");
    // Not written by this module: an operator file and a foreign download.
    std::fs::write(dir.path().join("notes.txt"), b"keep me").expect("seed a note");
    std::fs::write(dir.path().join("other-app.apk"), b"keep me too").expect("seed a foreign apk");
    // Empty identity segment: not a download this module wrote (the renderer
    // always names a version), so the pruner may not retire it either.
    std::fs::write(dir.path().join("kasirmu-.apk"), b"keep me as well").expect("seed empty apk");
    std::fs::write(dir.path().join("kasirmu-.apk.part"), b"and me").expect("seed empty part");

    prune_other_apks(dir.path(), &current, &dir.path().join("unused.part")).await;

    let names = snapshot_names(dir.path());
    assert_eq!(
        names,
        vec![
            "kasirmu-.apk".to_string(),
            "kasirmu-.apk.part".to_string(),
            "kasirmu-0.0.42-android-arm64-v8a.apk".to_string(),
            "notes.txt".to_string(),
            "other-app.apk".to_string(),
        ],
        "only this module's superseded downloads may be deleted"
    );
}

#[tokio::test]
async fn the_download_in_flight_survives_its_own_prune() {
    // The partial file of THIS attempt is the one path a keep-only-the-target
    // pruner would delete, and it is the one thing a resume needs.
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("kasirmu-0.0.42-android-arm64-v8a.apk");
    let part = dir.path().join("kasirmu-0.0.42-android-arm64-v8a.apk.part");
    std::fs::write(&part, b"half a download").expect("seed the partial");

    prune_other_apks(dir.path(), &target, &part).await;

    assert!(
        part.exists(),
        "a prune must not delete the download it is keeping for"
    );
}

#[test]
fn test_detect_device_abi_is_valid() {
    let abi = detect_device_abi();
    assert_ne!(abi, "");
    assert!(
        abi == "android-arm64-v8a" || abi == "android-armeabi-v7a" || abi == "android-universal"
    );
}

#[test]
fn test_get_updates_dir() {
    let base = Path::new("/data/data/mu.kasir.mobile/cache");
    let updates = get_updates_dir(base);
    assert_eq!(
        updates,
        PathBuf::from("/data/data/mu.kasir.mobile/cache/updates")
    );
}

/// The updater writes the downloaded APK under `<cache>/updates/` (and
/// prunes superseded APKs there) and the pre-update vault snapshot under
/// `<cache>/backups/`. A cache dir that is empty, `.` or otherwise
/// relative would do all of that under the launch CWD -- including a
/// full database snapshot outside app-private storage -- so resolution
/// must refuse it, mirroring `resolve_media_cache_dir` (state.rs) and
/// `resolve_image_download_cache_dir` (image_download.rs).
#[test]
fn updater_cache_dir_relative_path_is_refused() {
    for dir in ["", ".", "..", "cache", "relative/cache"] {
        let err = resolve_updater_cache_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("a non-absolute app cache dir must refuse the update");
        assert!(
            matches!(err, AppError::Internal(_)),
            "refusal for {dir:?} must be the internal resolution error, got {err:?}"
        );
    }
}

#[test]
fn updater_cache_dir_absolute_path_is_kept() {
    let dir = PathBuf::from("/data/data/mu.kasir.mobile/cache");
    assert_eq!(
        resolve_updater_cache_dir::<&str>(Ok(dir.clone())).expect("absolute cache dir"),
        dir
    );
}

#[test]
fn updater_cache_dir_resolution_failure_is_refused() {
    let err = resolve_updater_cache_dir::<&str>(Err("no cache dir"))
        .expect_err("a failed app cache dir resolution must refuse the update");
    assert!(matches!(err, AppError::Internal(_)), "got {err:?}");
}

/// The helper only protects the commands if both resolve through it and
/// no raw cache-dir lookup survives beside it.
#[test]
fn both_updater_commands_resolve_the_cache_dir_through_the_guard() {
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert_eq!(
        live.iter()
            .filter(|line| line.contains("resolve_updater_cache_dir(app.path().app_cache_dir())?"))
            .count(),
        2,
        "download and prepare must both guard the resolved cache dir"
    );
    assert_eq!(
        live.iter()
            .filter(|line| line.contains("app_cache_dir()"))
            .count(),
        2,
        "no unguarded app cache dir lookup may remain in the updater"
    );
}

#[test]
fn test_deserialize_manifest_json() {
    let json_data = r#"{
        "version": "0.0.42",
        "version_code": 42,
        "release_date": "2026-10-15T08:00:00Z",
        "min_supported_version": "0.0.1",
        "notes": "Bug fixes and performance improvements",
        "platforms": {
            "android-arm64-v8a": {
                "url": "https://github.com/kardelitaitu/kasirmu/releases/download/v0.0.42/kasirmu-arm64.apk",
                "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                "size_bytes": 62450120
            }
        }
    }"#;

    let manifest: AndroidUpdateManifest = serde_json::from_str(json_data).unwrap();
    assert_eq!(manifest.version, "0.0.42");
    assert_eq!(manifest.version_code, Some(42));
    assert_eq!(manifest.platforms.len(), 1);
    let asset = manifest.platforms.get("android-arm64-v8a").unwrap();
    assert_eq!(asset.size_bytes, 62450120);
}

/// The ABI keys the release manifest may use, exactly as `detect_device_abi()`
/// can report them.
///
/// This is the CLIENT half of a contract whose other half is
/// `scripts/android/generate-android-manifest.mjs`. The generator's `--self-test` reads
/// this file and fails when the two disagree, so the pair is checked from both
/// ends rather than trusted from one. The failure it prevents does not look like
/// a failure: a manifest keyed `android-arm64` instead of `android-arm64-v8a`
/// parses cleanly and reads as "no update available" on every device.
const MANIFEST_ABI_KEYS: [&str; 3] = [
    "android-arm64-v8a",
    "android-armeabi-v7a",
    "android-universal",
];

#[test]
fn the_device_abi_is_always_one_of_the_manifest_keys() {
    let abi = detect_device_abi();
    assert!(
        MANIFEST_ABI_KEYS.contains(&abi),
        "detect_device_abi() returned '{abi}', which is not a key the release manifest uses — \
         every device on this architecture would silently see no update"
    );
}

/// A manifest carrying only the universal fallback must still serve an arm64
/// device: `select_platform_asset` is what the generator relies on when it
/// publishes a multi-ABI APK under `android-universal`.
#[test]
fn a_universal_only_manifest_reaches_an_arm64_device() {
    let mut platforms = HashMap::new();
    platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/kasirmu-universal.apk".to_string(),
            sha256: "00".repeat(32),
            size_bytes: 100,
        },
    );

    for device in [
        "android-arm64-v8a",
        "android-armeabi-v7a",
        "android-universal",
    ] {
        let found = select_platform_asset(&platforms, device);
        assert!(
            found.is_some(),
            "a device reporting '{device}' found no asset in a universal-only manifest"
        );
        assert_eq!(found.unwrap().0, "android-universal");
    }
}

/// The manifest the generator emits uses these exact JSON keys, and
/// `AndroidUpdateManifest` is what parses them. This fixture is the serialized
/// shape `scripts/android/generate-android-manifest.mjs` produces — including
/// `release_date`, `version_code`, `min_supported_version` and the
/// `android-universal` key — so a divergence fails here as well as in the
/// generator's own self-test.
#[test]
fn the_generated_manifest_shape_parses() {
    let json_data = r#"{
        "version": "0.0.42",
        "release_date": "2026-12-14T04:00:00.000Z",
        "platforms": {
            "android-universal": {
                "url": "https://github.com/kardelitaitu/kasirmu/releases/download/v0.0.42/kasirmu-v0.0.42-universal-release.apk",
                "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                "size_bytes": 527
            }
        },
        "version_code": 42,
        "notes": "Release v0.0.42",
        "min_supported_version": "0.0.40"
    }"#;

    let manifest: AndroidUpdateManifest = serde_json::from_str(json_data).unwrap();
    assert_eq!(manifest.version, "0.0.42");
    assert_eq!(manifest.version_code, Some(42));
    assert_eq!(
        manifest.release_date.as_deref(),
        Some("2026-12-14T04:00:00.000Z")
    );
    assert_eq!(manifest.min_supported_version.as_deref(), Some("0.0.40"));
    assert_eq!(manifest.notes.as_deref(), Some("Release v0.0.42"));

    let (key, asset) = select_platform_asset(&manifest.platforms, "android-arm64-v8a")
        .expect("an arm64 device must reach the universal asset");
    assert_eq!(key, "android-universal");
    assert_eq!(asset.size_bytes, 527);
    assert_eq!(asset.sha256.len(), 64);
    // The generator never emits a signature field: the Android client verifies a
    // digest instead. A manifest carrying one would mean the wrong generator ran.
    assert!(!json_data.contains("signature"));
}

/// UPDR-01 / the desktop-tablet asymmetry: `VACUUM INTO` failing must REFUSE the
/// update, exactly as the desktop shell refuses when `create_backup` rejects.
/// The update card already turns this refusal into a localized error and installs
/// nothing (`executeInstall` in `ui/src/features/settings/screens/UpdateSettingsCard.tsx`),
/// so failing closed costs the operator one readable message instead of an
/// unrecoverable APK swap.
#[test]
fn a_failed_pre_update_backup_refuses_the_update() {
    assert!(
        require_pre_update_backup(None).is_ok(),
        "an update whose safety backup exists must proceed"
    );

    let error = require_pre_update_backup(Some("disk I/O error")).expect_err(
        "an update whose pre-update safety backup could not be written must be refused",
    );
    let message = error.to_string();
    assert!(
        message.contains("safety backup"),
        "the refusal must name what failed, got: {message}"
    );
    assert!(
        message.contains("recovery point"),
        "the refusal must say why it matters, got: {message}"
    );
}

// ── Pre-update backup retention ─────────────────────────────────────
//
// The updater wrote one VACUUM INTO snapshot per install attempt and nothing
// ever deleted them, so app-private storage grew unbounded. The card can now
// be retried after a cancelled OS install (the visibilitychange rewind), which
// turns every abandoned attempt into another vault-sized file. These cases pin
// the bound and, more importantly, pin WHICH files it may delete.

/// Write `count` snapshots whose names follow the writer's pattern, one minute
/// apart so lexical order is unambiguous.
fn seed_snapshots(dir: &Path, count: usize) {
    for minute in 0..count {
        let name = format!("pre_update_0.0.41_20260101_1200{minute:02}.db");
        std::fs::write(dir.join(name), b"snapshot").expect("seed a snapshot");
    }
}

fn snapshot_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read the backup dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn pruning_keeps_the_newest_snapshots_and_deletes_the_rest() {
    let dir = tempfile::tempdir().expect("temp dir");
    seed_snapshots(dir.path(), 5);

    prune_pre_update_backups(dir.path(), 3).await;

    let names = snapshot_names(dir.path());
    // The NEWEST three survive; the oldest two go. A retention that kept the
    // oldest would delete the recovery point the update just created.
    assert_eq!(
        names,
        vec![
            "pre_update_0.0.41_20260101_120002.db",
            "pre_update_0.0.41_20260101_120003.db",
            "pre_update_0.0.41_20260101_120004.db",
        ],
        "the newest snapshots must be the survivors"
    );
}

/// The regression that a filename comparison ships: the first update to a new
/// version writes a snapshot whose name sorts BELOW every snapshot taken before
/// the update, because the version part of the name leads. Pruning after that
/// write would delete the recovery point it was just given.
#[tokio::test]
async fn a_snapshot_taken_across_a_version_change_survives_the_prune() {
    let dir = tempfile::tempdir().expect("temp dir");
    // Three older-version snapshots, all lexically ABOVE the newer version's
    // name, and all older by their stamp.
    for name in [
        "pre_update_1.0.0_20260101_090000.db",
        "pre_update_1.0.0_20260101_090500.db",
        "pre_update_1.0.0_20260101_091000.db",
    ] {
        std::fs::write(dir.path().join(name), b"snapshot").expect("seed a snapshot");
    }
    let just_written = "pre_update_0.0.42_20260101_120000.db";
    std::fs::write(dir.path().join(just_written), b"snapshot").expect("seed the new one");

    prune_pre_update_backups(dir.path(), 1).await;

    assert_eq!(
        snapshot_names(dir.path()),
        vec![just_written.to_string()],
        "the newest snapshot must survive even when its name sorts first"
    );
}

/// A file the writer did not produce is not a snapshot, even with the prefix:
/// the stamp must parse, or the pruner has no basis to order it.
#[tokio::test]
async fn an_unparseable_stamp_is_never_deleted() {
    let dir = tempfile::tempdir().expect("temp dir");
    let unparseable = "pre_update_0.0.41_not-a-timestamp.db";
    std::fs::write(dir.path().join(unparseable), b"snapshot").expect("seed it");
    for minute in 0..3 {
        let name = format!("pre_update_0.0.41_20260101_1200{minute:02}.db");
        std::fs::write(dir.path().join(name), b"snapshot").expect("seed a snapshot");
    }

    prune_pre_update_backups(dir.path(), 1).await;

    assert!(
        snapshot_names(dir.path()).contains(&unparseable.to_string()),
        "a name this module cannot parse may not be deleted by it"
    );
}

/// The writer always stamps its own version into the snapshot name, so an
/// empty or missing version segment is a file this module did not write.
/// Counting it as a snapshot both lets the pruner delete a foreign file and
/// lets it consume a retention slot, retiring a genuine recovery point early.
#[tokio::test]
async fn an_empty_version_snapshot_is_never_pruned_nor_counted() {
    let dir = tempfile::tempdir().expect("temp dir");
    for name in [
        "pre_update__20260101_115958.db",
        "pre_update_20260101_115959.db",
        "pre_update_0.0.41_20260101_120000.db",
        "pre_update_0.0.41_20260101_120001.db",
    ] {
        std::fs::write(dir.path().join(name), b"snapshot").expect("seed a snapshot");
    }

    prune_pre_update_backups(dir.path(), 1).await;

    assert_eq!(
        snapshot_names(dir.path()),
        vec![
            "pre_update_0.0.41_20260101_120001.db".to_string(),
            "pre_update_20260101_115959.db".to_string(),
            "pre_update__20260101_115958.db".to_string(),
        ],
        "only the genuine snapshots are bounded; empty-version names are not owned"
    );
}

#[tokio::test]
async fn pruning_logs_and_keeps_an_owned_apk_directory_it_cannot_remove() {
    let dir = tempfile::tempdir().expect("temp dir");
    let keep = dir.path().join("kasirmu-0.0.44-android-arm64-v8a.apk");
    let keep_part = dir.path().join("kasirmu-0.0.45-android-arm64-v8a.apk.part");
    std::fs::write(&keep, b"current").expect("seed current apk");
    std::fs::create_dir(dir.path().join("kasirmu-0.0.43-android-arm64-v8a.apk"))
        .expect("seed an apk-shaped directory");

    prune_other_apks(dir.path(), &keep, &keep_part).await;

    assert!(
        dir.path()
            .join("kasirmu-0.0.43-android-arm64-v8a.apk")
            .is_dir()
    );
    assert!(keep.is_file());
}

#[tokio::test]
async fn pruning_leaves_unrelated_files_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    seed_snapshots(dir.path(), 5);
    std::fs::write(dir.path().join("update.apk"), b"not a backup").expect("seed an apk");
    std::fs::write(dir.path().join("notes.txt"), b"not a backup either").expect("seed a note");

    prune_pre_update_backups(dir.path(), 1).await;

    let names = snapshot_names(dir.path());
    assert!(
        names.contains(&"update.apk".to_string()),
        "deleted a non-backup file"
    );
    assert!(
        names.contains(&"notes.txt".to_string()),
        "deleted a non-backup file"
    );
    assert_eq!(
        names
            .iter()
            .filter(|n| n.starts_with("pre_update_"))
            .count(),
        1,
        "the bound was not applied to the snapshots: {names:?}"
    );
}

#[tokio::test]
async fn pruning_is_a_no_op_below_the_bound_and_on_a_missing_dir() {
    let dir = tempfile::tempdir().expect("temp dir");
    seed_snapshots(dir.path(), 2);
    prune_pre_update_backups(dir.path(), 3).await;
    assert_eq!(
        snapshot_names(dir.path()).len(),
        2,
        "deleted below the bound"
    );

    // A directory that does not exist is not an error: the caller has already
    // verified the backup, and this must never turn into a failed install.
    prune_pre_update_backups(&dir.path().join("absent"), 3).await;
}

/// A second preparation inside one clock second collides with the snapshot the
/// first attempt wrote, because the writer's stamp has one-second resolution.
/// `VACUUM INTO` refuses an existing destination, so the reuse path accepts only
/// a file that still opens read-only, passes `PRAGMA integrity_check` and carries
/// a schema. A zero-byte or garbage file must never be reported as a recovery
/// point just because it sits at the colliding name.
#[test]
fn an_existing_snapshot_is_reused_only_when_it_still_validates() {
    let dir = tempfile::tempdir().expect("temp dir");
    let candidate = dir.path().join("pre_update_0.0.42_20260101_120000.db");
    assert!(
        !existing_snapshot_is_reusable(&candidate),
        "a missing file is not reusable"
    );

    std::fs::write(&candidate, b"").expect("seed an empty file");
    assert!(
        !existing_snapshot_is_reusable(&candidate),
        "a zero-byte file is not a recovery point"
    );

    std::fs::write(&candidate, b"not a sqlite database").expect("seed garbage");
    assert!(
        !existing_snapshot_is_reusable(&candidate),
        "a truncated write must not be reported as a backup"
    );

    // A real migrated snapshot: the path VACUUM INTO just wrote in another call.
    std::fs::remove_file(&candidate).expect("clear the garbage");
    let mut conn = rusqlite::Connection::open(&candidate).expect("create snapshot");
    kasirmu_core::migrations::run(&mut conn).expect("apply migrations");
    drop(conn);
    assert!(
        existing_snapshot_is_reusable(&candidate),
        "a verified migrated snapshot must be reusable for the retry"
    );

    // The decision the command actually makes: a written backup is reported as
    // written; a colliding destination is reported only when it validates; a
    // failed write with no reusable file is refused.
    let target_str = candidate.to_string_lossy().to_string();
    assert_eq!(
        backup_path_for_attempt(Some(target_str.clone()), &candidate, None)
            .expect("a written backup proceeds"),
        Some(target_str.clone()),
        "a freshly written snapshot is the reported recovery point"
    );
    assert_eq!(
        backup_path_for_attempt(None, &candidate, Some("output file already exists"))
            .expect("a validated colliding snapshot is reusable"),
        Some(target_str.clone()),
        "the validated snapshot from an earlier attempt is reported"
    );
    let garbage = dir.path().join("pre_update_0.0.42_20260101_120001.db");
    std::fs::write(&garbage, b"not a sqlite database").expect("seed garbage");
    let refused = backup_path_for_attempt(None, &garbage, Some("output file already exists"))
        .expect_err("an invalid colliding file must fail closed");
    assert!(
        refused.to_string().contains("safety backup"),
        "must name the failed safety backup, got: {refused}"
    );
}

/// No snapshot and no writer error is still no recovery point. The caller
/// derives the error from the same `VACUUM INTO` result that decides
/// `written`, so this pairing should be unreachable today -- but the helper
/// is the fail-closed door, and it must not report `ready` with
/// `backup_path: None` (leaving the previous-version marker naming whatever
/// stale backup path an earlier attempt left) if that derivation ever drifts.
#[test]
fn an_attempt_with_no_snapshot_and_no_writer_error_still_refuses() {
    let dir = tempfile::tempdir().expect("temp dir");
    let missing = dir.path().join("pre_update_0.0.42_20260101_120000.db");
    let refused = backup_path_for_attempt(None, &missing, None)
        .expect_err("no written or reusable snapshot must refuse, error string or not");
    let message = refused.to_string();
    assert!(
        message.contains("safety backup") && message.contains("recovery point"),
        "the refusal must name the missing safety backup, got: {message}"
    );

    // Same door, invalid file at the target: not reusable, still refused.
    std::fs::write(&missing, b"not a sqlite database").expect("seed garbage");
    assert!(
        backup_path_for_attempt(None, &missing, None).is_err(),
        "an invalid snapshot with no writer error must not be reported ready"
    );
}

/// The decision is only used if prepare_and_launch_update actually calls it,
/// and the reused path must be the only non-written success. The command needs
/// a live AppHandle/session/database, so pin the call site.
#[test]
fn the_install_path_routes_the_backup_decision_through_the_validated_helper() {
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter().any(|line| line.contains(
            "backup_path_for_attempt(written, &backup_target, backup_error.as_deref())?"
        )),
        "prepare_and_launch_update no longer routes through the validated backup decision"
    );
}

#[tokio::test]
async fn a_retention_of_zero_never_deletes_a_verified_snapshot() {
    // `snapshots.len() - keep` underflows at zero, and the caller's own backup
    // has just been verified. A misconfigured bound must not become a panic or
    // an empty recovery directory.
    let dir = tempfile::tempdir().expect("temp dir");
    seed_snapshots(dir.path(), 2);

    prune_pre_update_backups(dir.path(), 0).await;

    assert_eq!(
        snapshot_names(dir.path()).len(),
        2,
        "retention 0 deleted snapshots it may not touch"
    );
}

/// The pruner must actually RUN after a backup is taken.
///
/// The three cases above prove `prune_pre_update_backups` keeps the newest and
/// touches nothing else; none of them proves the install path calls it. Deleting
/// the call site left every test green, which is precisely the "enforced but
/// never invoked" shape this file already documents elsewhere (the manifest
/// floor, `require_pre_update_backup`). A source pin is the honest instrument
/// here: the call sits inside a `#[command]` that needs a live `AppHandle`, a
/// session and a database, so no unit test can reach it.
#[test]
fn the_install_path_actually_prunes_the_backup_directory() {
    let src = include_str!("updater.rs");
    let code_lines: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();

    let call = "prune_pre_update_backups(&backup_dir, PRE_UPDATE_BACKUP_RETENTION)";
    assert!(
        code_lines.iter().any(|line| line.contains(call)),
        "prepare_and_launch_update no longer prunes the backup directory, so the cache \
         grows by one vault-sized snapshot per install attempt"
    );

    // And the bound it is called with must be a real limit, not something that
    // keeps one snapshot (which would delete the recovery point the current
    // install depends on).
    const {
        assert!(
            PRE_UPDATE_BACKUP_RETENTION >= 2,
            "retention below 2 keeps no recovery point for the build being replaced"
        );
    }
}

// ── Wire-key pins for the OUTBOUND DTOs ────────────────────────────
//
// These three structs are serialised straight to the renderer, so their
// `serde` spelling IS the contract `ui/src/api/updater.ts` types. Every one
// of them derived `Serialize` with NO `rename_all`, so the wire was
// snake_case while the TypeScript declared camelCase -- and nothing noticed,
// because the dev-mock spoke snake_case too and the unit tests mocked the
// interface rather than the wire.
//
// The consequence was not cosmetic. `check_app_update` returned
// `update_available`, the card read `updateAvailable`, so the check reported
// "Your application is up to date." on a tablet that had a published update
// waiting; `downloadUrl` was likewise undefined, so even a forced update had
// no URL to fetch. The progress listener read `payload.speedBytesPerSec` and
// rendered "NaN MB/s".
//
// Precedent for the DIRECTION of the fix is `commands/sync.rs:30-34`: when the
// settings page reads `serverUrl`/`hasApiKey`, the shell DTO is what carries
// the camelCase. These structs are the shell's own and only the renderer
// consumes them, so the Rust names move to meet the UI.
//
// NOTE the manifest structs (`AndroidUpdateManifest`, `AndroidPlatformAsset`)
// are DELIBERATELY NOT part of this: they are deserialised from the published
// latest-android.json, whose keys are snake_case by the generator's contract.
// A `rename_all` on those would break update checking outright.

#[test]
fn test_update_check_result_wire_keys_are_camel_case() {
    let result = UpdateCheckResult {
        update_available: true,
        current_version: "0.0.41".to_string(),
        latest_version: "0.0.42".to_string(),
        release_date: Some("2026-12-14T00:00:00Z".to_string()),
        release_notes: Some("Fixes".to_string()),
        download_url: Some("https://example.com/app.apk".to_string()),
        file_size_bytes: Some(1024),
        sha256: Some("abc".to_string()),
        abi_matched: Some("android-arm64-v8a".to_string()),
        min_supported_version: Some("0.0.40".to_string()),
        below_min_supported: false,
        release_without_asset: false,
    };
    let wire = serde_json::to_value(&result).unwrap();

    // The keys ui/src/api/updater.ts declares. A missing one reads as
    // `undefined` in the renderer, which is how "up to date" was shown for a
    // tablet that was not.
    assert_eq!(wire["updateAvailable"], serde_json::json!(true));
    assert_eq!(wire["currentVersion"], serde_json::json!("0.0.41"));
    assert_eq!(wire["latestVersion"], serde_json::json!("0.0.42"));
    assert_eq!(
        wire["downloadUrl"],
        serde_json::json!("https://example.com/app.apk")
    );
    assert_eq!(wire["fileSizeBytes"], serde_json::json!(1024));
    assert_eq!(wire["abiMatched"], serde_json::json!("android-arm64-v8a"));
    assert_eq!(wire["releaseNotes"], serde_json::json!("Fixes"));
    assert_eq!(wire["minSupportedVersion"], serde_json::json!("0.0.40"));
    assert_eq!(wire["belowMinSupported"], serde_json::json!(false));
    assert_eq!(wire["releaseWithoutAsset"], serde_json::json!(false));

    // And the snake_case spelling must be GONE, or the pin passes for the wrong
    // reason the day someone carries both.
    for stale in [
        "update_available",
        "current_version",
        "size_bytes",
        "target_platform",
    ] {
        assert!(
            wire.get(stale).is_none(),
            "wire key {stale} still present: {wire}"
        );
    }
}

#[test]
fn test_download_progress_wire_keys_are_camel_case() {
    let payload = DownloadProgressPayload {
        received_bytes: 512,
        total_bytes: 2048,
        percentage: 25.0,
        speed_bytes_per_sec: 1024,
        eta_seconds: 2,
    };
    let wire = serde_json::to_value(&payload).unwrap();

    // UpdateSettingsCard divides `speedBytesPerSec` by 1 MiB and calls
    // .toFixed(1) -- on undefined that renders the literal string "NaN MB/s".
    assert_eq!(wire["receivedBytes"], serde_json::json!(512));
    assert_eq!(wire["totalBytes"], serde_json::json!(2048));
    assert_eq!(wire["percentage"], serde_json::json!(25.0));
    assert_eq!(wire["speedBytesPerSec"], serde_json::json!(1024));
    assert_eq!(wire["etaSeconds"], serde_json::json!(2));
    assert!(wire.get("speed_bytes_per_sec").is_none(), "wire: {wire}");
}

#[test]
fn test_prepare_update_result_wire_keys_are_camel_case() {
    let prepared = PrepareUpdateResult {
        ready: true,
        apk_path: "/cache/updates/app.apk".to_string(),
        backup_path: Some("/cache/backups/pre.db".to_string()),
        previous_version: "0.0.41".to_string(),
    };
    let wire = serde_json::to_value(&prepared).unwrap();

    assert_eq!(wire["ready"], serde_json::json!(true));
    assert_eq!(wire["apkPath"], serde_json::json!("/cache/updates/app.apk"));
    assert_eq!(
        wire["backupPath"],
        serde_json::json!("/cache/backups/pre.db")
    );
    assert_eq!(wire["previousVersion"], serde_json::json!("0.0.41"));
    assert!(wire.get("apk_path").is_none(), "wire: {wire}");
}

#[test]
fn test_manifest_still_parses_snake_case_keys() {
    // The inverse contract, pinned beside the three above so a well-meaning
    // `rename_all` cannot be added to the manifest structs "for consistency".
    // This is the shape scripts/android/generate-android-manifest.mjs writes.
    let json_data = r#"{
        "version": "0.0.42",
        "release_date": "2026-12-14T00:00:00Z",
        "min_supported_version": "0.0.1",
        "notes": "Release v0.0.42",
        "platforms": {
            "android-arm64-v8a": {
                "url": "https://example.com/app.apk",
                "sha256": "abc",
                "size_bytes": 1024
            }
        }
    }"#;
    let manifest: AndroidUpdateManifest = serde_json::from_str(json_data).unwrap();
    assert_eq!(manifest.version, "0.0.42");
    assert_eq!(manifest.min_supported_version.as_deref(), Some("0.0.1"));
    assert_eq!(manifest.platforms["android-arm64-v8a"].size_bytes, 1024);
}

// ── The manifest floor is ENFORCED, not just parsed ──────────────────
//
// `min_supported_version` was parsed into the struct and then read by nothing,
// so the field the generator emits, merges and normalises had no effect on a
// device. These pin the rule itself, including the direction it fails.

#[test]
fn below_min_supported_is_true_only_under_the_floor() {
    assert!(is_below_min_supported("0.0.39", Some("0.0.40")));
    assert!(is_below_min_supported("0.0.39", Some("v0.0.40")));
    assert!(is_below_min_supported("0.0.9", Some("0.0.10")));
    assert!(is_below_min_supported("0.9.0", Some("1.0.0")));
    // Equal is NOT below: the floor is inclusive, so the release that states it
    // can still be installed by the build that meets it.
    assert!(!is_below_min_supported("0.0.40", Some("0.0.40")));
    assert!(!is_below_min_supported("0.0.41", Some("0.0.40")));
    assert!(!is_below_min_supported("1.0.0", Some("0.0.40")));
}

#[test]
fn a_manifest_with_no_floor_blocks_nobody() {
    assert!(!is_below_min_supported("0.0.1", None));
    assert!(!is_below_min_supported("0.0.1", Some("")));
    assert!(!is_below_min_supported("0.0.1", Some("   ")));
}

#[test]
fn an_unparseable_floor_fails_open() {
    // A typo in a published manifest must not lock the whole fleet out of the
    // update flow. Empty/unparseable on either side means "cannot compare", and
    // the only safe answer there is to let the ordinary update path run.
    assert!(!is_below_min_supported("0.0.39", Some("not-a-version")));
    assert!(!is_below_min_supported("0.0.39", Some("v")));
    assert!(!is_below_min_supported("dev-build", Some("0.0.40")));
}

#[test]
fn a_below_floor_device_still_gets_the_download() {
    // The two signals are independent on purpose: "an update exists" decides
    // whether there is something to install, and "below the floor" decides how
    // loudly to say it. Gating the URL on the floor would strand exactly the
    // devices that most need the update.
    let manifest: AndroidUpdateManifest = serde_json::from_str(
        r#"{
            "version": "0.0.42",
            "min_supported_version": "0.0.40",
            "platforms": {
                "android-arm64-v8a": {
                    "url": "https://example.com/app.apk",
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "size_bytes": 1024
                }
            }
        }"#,
    )
    .unwrap();

    let (_, asset) = select_platform_asset(&manifest.platforms, "android-arm64-v8a").unwrap();
    assert_eq!(asset.url, "https://example.com/app.apk");

    // 0.0.39 is below the 0.0.40 floor and also below the release itself.
    assert!(is_version_newer("0.0.39", &manifest.version));
    assert!(is_below_min_supported(
        "0.0.39",
        manifest.min_supported_version.as_deref()
    ));
}

// ── decide_update: the command's whole decision, reachable from a test ───
//
// The four cases below exist because a mutation proved the weaker version of
// this suite was blind: replacing the command's floor computation with `false`
// -- exactly the pre-fix behaviour -- left every test green. The helper tests
// pinned `is_below_min_supported` and nothing pinned that the command CALLED it.

fn manifest_at(version: &str, min: Option<&str>, url: Option<&str>) -> AndroidUpdateManifest {
    let mut platforms = HashMap::new();
    if let Some(url) = url {
        platforms.insert(
            "android-arm64-v8a".to_string(),
            AndroidPlatformAsset {
                url: url.to_string(),
                sha256: "a".repeat(64),
                size_bytes: 1024,
            },
        );
    }
    AndroidUpdateManifest {
        version: version.to_string(),
        version_code: None,
        release_date: None,
        min_supported_version: min.map(str::to_string),
        notes: None,
        platforms,
    }
}

#[test]
fn decide_update_reports_a_below_floor_device() {
    let result = decide_update(
        manifest_at("0.0.42", Some("0.0.40"), Some("https://example.com/a.apk")),
        "0.0.39",
        "android-arm64-v8a",
    );
    assert!(result.update_available);
    assert!(result.below_min_supported, "the floor was not enforced");
    // A newer release WITH a matching asset is installable, so it must not be
    // reported as having no build for this device. Without this assertion the
    // asset half of `release_without_asset` was unpinned: dropping it left the
    // whole suite green.
    assert!(!result.release_without_asset);
    assert_eq!(result.min_supported_version.as_deref(), Some("0.0.40"));
    // And the download must still be offered: see the doc comment on decide_update.
    assert_eq!(
        result.download_url.as_deref(),
        Some("https://example.com/a.apk")
    );
}

#[test]
fn decide_update_leaves_a_supported_device_alone() {
    let result = decide_update(
        manifest_at("0.0.42", Some("0.0.40"), Some("https://example.com/a.apk")),
        "0.0.40",
        "android-arm64-v8a",
    );
    assert!(result.update_available);
    assert!(!result.below_min_supported);
}

#[test]
fn decide_update_without_an_asset_offers_nothing_to_install() {
    // The device ABI has no entry and there is no universal fallback. Reporting
    // update_available here would render a button with no URL behind it.
    let result = decide_update(
        manifest_at("0.0.42", None, None),
        "0.0.39",
        "android-armeabi-v7a",
    );
    assert!(!result.update_available);
    assert!(result.download_url.is_none());
    assert!(result.abi_matched.is_none());
    // Nothing to install is not the same as unsupported, and must not be
    // reported as a forced reinstall.
    assert!(!result.below_min_supported);
}

#[test]
fn decide_update_says_a_newer_release_carries_no_build_for_this_device() {
    // The case that read as "up to date": the manifest is newer, but the only
    // asset is for the OTHER ABI. `update_available` is correctly false (there is
    // nothing to install), so the card needs a separate signal or it prints the
    // one sentence that stops an operator looking further.
    let result = decide_update(
        manifest_at("0.0.42", None, Some("https://example.com/arm64.apk")),
        "0.0.41",
        "android-armeabi-v7a",
    );
    assert!(!result.update_available, "there is no asset to install");
    assert!(
        result.release_without_asset,
        "a newer release with no build for this ABI must not read as up to date"
    );
}

#[test]
fn decide_update_does_not_call_a_current_device_assetless() {
    // The negative half: a device that IS current must not be handed the
    // no-build-for-you message, which would send an operator hunting for a
    // download that does not exist.
    let result = decide_update(
        manifest_at("0.0.42", None, Some("https://example.com/arm64.apk")),
        "0.0.42",
        "android-arm64-v8a",
    );
    assert!(!result.update_available);
    assert!(!result.release_without_asset);
}

#[test]
fn decide_update_does_not_call_an_older_release_assetless() {
    // A manifest naming an OLDER version is not a release this device is missing;
    // it is a manifest this device is ahead of. Claiming a missing build there
    // would fire on every device the moment a rollback was published.
    let result = decide_update(
        manifest_at("0.0.41", None, Some("https://example.com/arm64.apk")),
        "0.0.42",
        "android-armeabi-v7a",
    );
    assert!(!result.release_without_asset);
}
#[test]
fn decide_update_falls_back_to_the_universal_asset() {
    let mut manifest = manifest_at("0.0.42", None, None);
    manifest.platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/universal.apk".to_string(),
            sha256: "b".repeat(64),
            size_bytes: 2048,
        },
    );
    let result = decide_update(manifest, "0.0.41", "android-armeabi-v7a");
    assert!(result.update_available);
    assert_eq!(result.abi_matched.as_deref(), Some("android-universal"));
    assert_eq!(result.file_size_bytes, Some(2048));
}

#[test]
fn decide_update_falls_back_when_the_exact_asset_is_untrusted() {
    // The exact-ABI asset rides plain HTTP, so it is outside the trust
    // boundary -- but the same release carries a trusted universal build
    // this device can install. Refusing the whole update would strand the
    // tablet (below the minimum version, worst case) over one bad asset
    // entry when a safe one sits beside it.
    let mut manifest = manifest_at("0.0.42", None, Some("http://example.com/arm64.apk"));
    manifest.platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/universal.apk".to_string(),
            sha256: "b".repeat(64),
            size_bytes: 2048,
        },
    );
    let result = decide_update(manifest, "0.0.41", "android-arm64-v8a");
    assert!(result.update_available);
    assert_eq!(result.abi_matched.as_deref(), Some("android-universal"));
    assert_eq!(
        result.download_url.as_deref(),
        Some("https://example.com/universal.apk")
    );
    assert_eq!(result.sha256.as_deref(), Some("b".repeat(64).as_str()));
    assert_eq!(result.file_size_bytes, Some(2048));
    assert!(!result.release_without_asset);
}

#[test]
fn decide_update_offers_nothing_when_every_candidate_is_untrusted() {
    // The fallback must not become a laundering path: an exact asset with a
    // malformed digest and a universal asset on plain HTTP are both outside
    // the trust boundary, so there is still nothing installable to offer.
    let mut manifest = manifest_at("0.0.42", None, Some("https://example.com/arm64.apk"));
    manifest
        .platforms
        .get_mut("android-arm64-v8a")
        .expect("asset")
        .sha256 = "not-a-digest".to_string();
    manifest.platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "http://example.com/universal.apk".to_string(),
            sha256: "b".repeat(64),
            size_bytes: 2048,
        },
    );
    let result = decide_update(manifest, "0.0.41", "android-arm64-v8a");
    assert!(!result.update_available);
    assert!(result.download_url.is_none());
    assert!(result.abi_matched.is_none());
    assert!(result.release_without_asset);
}

#[test]
fn decide_update_does_not_offer_an_older_release() {
    // A manifest that names an older version than the build must not invite a
    // downgrade, even though an asset matching the ABI exists.
    let result = decide_update(
        manifest_at("0.0.41", None, Some("https://example.com/a.apk")),
        "0.0.42",
        "android-arm64-v8a",
    );
    assert!(!result.update_available);
    assert_eq!(result.latest_version, "0.0.41");
}

// ── Download stall ceiling ─────────────────────────────────────────
//
// The download client was built with `Client::new()`, so nothing bounded a
// stream that stops mid-body: the command never returned and the tablet sat on
// a frozen progress bar with no cancel control. These tests start a real
// socket that answers the request line and then goes silent.

/// Serve exactly one connection: read the request line, then send a status
/// line and headers, and then never write another byte.
///
/// Returns the bound port. The connection is held open (moved into the spawned
/// task) for as long as the test runs, which is what makes the stall
/// observable rather than a plain connection reset.
async fn silent_after_headers() -> u16 {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind a local listener");
    let port = listener.local_addr().expect("local addr").port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await;
        // A complete HTTP head with a body that never arrives: the client sees
        // a live connection and no data, which is exactly the stall.
        let head = b"HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\n\r\n";
        let _ = socket.write_all(head).await;
        // Sleep past any read budget the caller installed, then drop.
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    });
    port
}

#[tokio::test]
async fn a_download_that_stops_sending_fails_instead_of_hanging_forever() {
    let port = silent_after_headers().await;
    let client = build_download_client(
        std::time::Duration::from_millis(150),
        std::time::Duration::from_secs(5),
    )
    .expect("build the client");

    let started = std::time::Instant::now();
    let mut response = client
        .get(format!("http://127.0.0.1:{port}/kasir.apk"))
        .send()
        .await
        .expect("the head arrives before the stall");

    let mut body = Vec::new();
    let read = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while let Some(chunk) = response.chunk().await? {
            body.extend_from_slice(&chunk);
        }
        Ok::<(), reqwest::Error>(())
    })
    .await;

    let elapsed = started.elapsed();
    // The outer timeout is a guard against a hang in the test itself, not the
    // assertion: the client's own read budget must have fired well before it.
    let inner = read.expect("the read budget must end the stall, not the test timeout");
    assert!(
        inner.is_err(),
        "a stream that stops mid-body must surface an error, not an endless future"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "the stall must end on the client's own budget; it took {elapsed:?}"
    );
    assert!(
        body.is_empty(),
        "no body bytes were sent, so none may be reported as received"
    );
}

#[tokio::test]
async fn the_production_download_budget_is_bounded() {
    // A regression here is silent: nothing fails to compile when the constant
    // grows past a lunch break. Thirty seconds is the documented ceiling, and
    // a total timeout must NOT be used instead of a per-read one, because it
    // would abort a healthy 105 MB download on a slow link.
    assert_eq!(DOWNLOAD_READ_TIMEOUT, std::time::Duration::from_secs(30));
    assert_eq!(DOWNLOAD_CONNECT_TIMEOUT, std::time::Duration::from_secs(15));
}

#[test]
fn the_download_command_uses_the_bounded_client() {
    // The client is built in the command body, so a unit test cannot reach the
    // instance. Pin the call instead: removing the timeouts from
    // `build_download_client` compiles, and every other test still passes,
    // which is the "enforced but never invoked" shape.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter().any(|line| line.contains(".read_timeout(")),
        "the download client must set a read timeout"
    );
    assert!(
        live.iter().any(|line| line.contains(".connect_timeout(")),
        "the download client must set a connect timeout"
    );
    assert!(
        live.iter()
            .any(|line| line.contains("build_download_client(DOWNLOAD_READ_TIMEOUT")),
        "start_apk_download must build its client through the bounded helper"
    );
    let unbounded = live
        .iter()
        .filter(|line| line.trim() == "let client = reqwest::Client::new();")
        .count();
    assert_eq!(
        unbounded, 0,
        "a client built without a timeout leaves the download unbounded"
    );
}

// ── Download name + install path containment ────────────────────────
//
// start_apk_download used to filter the renderer-supplied name to
// [A-Za-z0-9._-] and join it to the updates directory. Dot and dash survive
// that filter, so a name of '..' resolved to the cache directory itself, and
// a name without the 'kasirmu-' prefix created a file the cache-bound rule
// (prune_other_apks) would never retire. prepare_and_launch_update then
// accepted ANY existing path the renderer named: it checked exists() and
// nothing else, under a permission the renderer already holds.

#[test]
fn a_renderer_supplied_apk_name_must_be_a_clean_download_name() {
    assert_eq!(
        safe_apk_file_name("kasirmu-0.0.42-android-arm64-v8a.apk").expect("a real download name"),
        "kasirmu-0.0.42-android-arm64-v8a.apk"
    );

    let nul_name = format!("kasirmu-0.0.42.apk{}", char::from(0));
    for rejected in [
        "..",
        ".",
        "../kasirmu-0.0.42.apk",
        "sub/kasirmu-0.0.42.apk",
        "other-app.apk",
        "kasirmu-0.0.42.apk.part",
        // Empty identity: every release would share one `.part` resume file.
        "kasirmu-.apk",
        "kasirmu--universal.apk",
        "kasirmu-...apk",
        nul_name.as_str(),
    ] {
        let error = safe_apk_file_name(rejected)
            .expect_err("only a finished download name under the updater prefix may be written");
        assert!(
            error.to_string().contains("Refusing APK file name"),
            "the refusal must name the file concern, got: {error}"
        );
    }
}

#[tokio::test]
async fn a_missing_apk_path_is_not_installable() {
    let root = tempfile::tempdir().expect("temp dir");
    let updates = root.path().join("updates");
    std::fs::create_dir_all(&updates).expect("create updates dir");
    let missing = updates.join("kasirmu-0.0.42-android-arm64-v8a.apk");
    assert!(!is_managed_apk_path(&missing, &updates).await);
}

#[tokio::test]
async fn only_a_finished_download_inside_the_updates_dir_is_installable() {
    let root = tempfile::tempdir().expect("temp dir");
    let updates = root.path().join("updates");
    std::fs::create_dir_all(&updates).expect("create updates dir");

    let managed = updates.join("kasirmu-0.0.42-android-arm64-v8a.apk");
    std::fs::write(&managed, b"apk bytes").expect("seed the download");
    assert!(
        is_managed_apk_path(&managed, &updates).await,
        "the download this module wrote must remain installable"
    );

    let outside = root.path().join("kasirmu-0.0.42-android-arm64-v8a.apk");
    std::fs::write(&outside, b"a different file").expect("seed an outside file");
    assert!(
        !is_managed_apk_path(&outside, &updates).await,
        "a path outside the updates directory must be refused"
    );

    let foreign = updates.join("other-app.apk");
    std::fs::write(&foreign, b"foreign apk").expect("seed a foreign apk");
    assert!(
        !is_managed_apk_path(&foreign, &updates).await,
        "a file without the updater prefix must be refused even inside the directory"
    );

    let partial = updates.join("kasirmu-0.0.42-android-arm64-v8a.apk.part");
    std::fs::write(&partial, b"partial").expect("seed a partial");
    assert!(
        !is_managed_apk_path(&partial, &updates).await,
        "a partial download is not installable"
    );

    // A directory wearing a finished download's name is not an APK: the
    // install step would snapshot the vault, save the rollback markers and
    // report ready for a handoff the OS installer cannot perform.
    let directory = updates.join("kasirmu-0.0.43-android-arm64-v8a.apk");
    std::fs::create_dir_all(&directory).expect("seed a directory with an apk name");
    assert!(
        !is_managed_apk_path(&directory, &updates).await,
        "a directory named like a finished download must be refused"
    );

    // Nor is a zero-byte file: a finished download is never empty (the
    // complete-part check requires at least one byte before the rename),
    // so an empty namesake is a truncated or planted file, not an install.
    let empty = updates.join("kasirmu-0.0.44-android-arm64-v8a.apk");
    std::fs::write(&empty, b"").expect("seed an empty apk namesake");
    assert!(
        !is_managed_apk_path(&empty, &updates).await,
        "an empty file named like a finished download must be refused"
    );

    #[cfg(unix)]
    {
        let link = updates.join("kasirmu-0.0.42-linked.apk");
        std::os::unix::fs::symlink(&outside, &link).expect("create a symlink");
        assert!(
            !is_managed_apk_path(&link, &updates).await,
            "a symlink whose target escapes the updates directory must be refused"
        );
    }
}

/// The helpers above are only useful if the commands actually call them. The
/// command bodies need a live AppHandle, session and database, so pin the
/// call sites the same way the pruning and timeout guards are pinned.
#[test]
fn both_updater_commands_enforce_the_download_directory() {
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter()
            .any(|line| line.contains("safe_apk_file_name(&file_name)?")),
        "start_apk_download no longer validates the renderer-supplied APK name"
    );
    assert!(
        live.iter()
            .any(|line| line.contains("is_managed_apk_path(&path, &updates_dir)")),
        "prepare_and_launch_update no longer confines apk_path to the updates directory"
    );
}

/// The two rollback markers are ONE recovery point: a failure on the second
/// write must not leave `updater.previous_version` naming a build whose backup
/// path was never updated (or still names an older, prunable file). The helper
/// writes both in one transaction, so the pair is all-or-nothing.
#[test]
fn the_two_rollback_markers_are_saved_atomically() {
    let mut conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
    kasirmu_core::migrations::run(&mut conn).expect("apply migrations");

    // Seed the pair left by an EARLIER attempt, so a partial write is visible.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2), (?3, ?4)",
        rusqlite::params![
            SETTING_PREVIOUS_VERSION,
            "0.0.40",
            SETTING_LAST_BACKUP_PATH,
            "/cache/backups/old.db"
        ],
    )
    .expect("seed markers");

    // Make the SECOND write fail, after the first has already run inside the tx.
    conn.execute_batch(
        "CREATE TRIGGER reject_backup_marker BEFORE INSERT ON settings
         WHEN NEW.key = 'updater.last_backup_path'
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    )
    .expect("install failing trigger");

    let refused = save_pre_update_markers(&conn, "0.0.41", Some("/cache/backups/new.db"))
        .expect_err("the failing second write must fail the whole save");
    assert!(
        refused.to_string().contains("Save last backup path"),
        "must name the backup-path write, got: {refused}"
    );

    let version: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            rusqlite::params![SETTING_PREVIOUS_VERSION],
            |row| row.get(0),
        )
        .expect("read version marker");
    assert_eq!(
        version, "0.0.40",
        "a failed second write must roll back the first: the version still names the old pair"
    );
    let backup: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            rusqlite::params![SETTING_LAST_BACKUP_PATH],
            |row| row.get(0),
        )
        .expect("read backup marker");
    assert_eq!(
        backup, "/cache/backups/old.db",
        "backup path untouched on failure"
    );

    conn.execute_batch("DROP TRIGGER reject_backup_marker;")
        .expect("drop trigger");
    save_pre_update_markers(&conn, "0.0.41", Some("/cache/backups/new.db"))
        .expect("save both markers");
    let pair: (String, String) = conn
        .query_row(
            "SELECT
                (SELECT value FROM settings WHERE key = ?1),
                (SELECT value FROM settings WHERE key = ?2)",
            rusqlite::params![SETTING_PREVIOUS_VERSION, SETTING_LAST_BACKUP_PATH],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read pair");
    assert_eq!(
        pair,
        ("0.0.41".to_string(), "/cache/backups/new.db".to_string()),
        "the successful save writes both markers together"
    );
}

/// The helper is only useful if the install command actually calls it: two
/// bare `execute` calls outside a transaction was the defect. Pin the call
/// site and that the raw writes live only inside the helper.
#[test]
fn the_install_path_saves_the_markers_in_one_transaction() {
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter().any(|line| line.contains(
            "save_pre_update_markers(&db_guard, &current_version, backup_path_opt.as_deref())?"
        )),
        "prepare_and_launch_update no longer routes the marker pair through save_pre_update_markers"
    );
    let raw_writes = live
        .iter()
        .filter(|line| line.contains("INSERT INTO settings (key, value"))
        .count();
    // Two inside save_pre_update_markers, plus the single-row verified-APK
    // record in record_verified_apk (one row, so no pair to split).
    assert_eq!(
        raw_writes, 3,
        "the raw settings INSERTs must exist only inside save_pre_update_markers and record_verified_apk, not inline in a command"
    );
}

#[tokio::test]
async fn sha256_file_digests_the_whole_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("payload.apk");
    tokio::fs::write(&path, b"abc")
        .await
        .expect("write fixture");
    let digest = sha256_file(&path).await.expect("digest");
    assert_eq!(
        digest, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        "sha256_file must hash every byte of the file"
    );
}

#[tokio::test]
async fn a_complete_part_is_verified_before_any_resume_request() {
    // Crash after the last byte but before the rename leaves a complete
    // `.part`: resuming it asks for bytes past its end, draws a 416, and the
    // old flow discarded the good file and re-downloaded the whole APK.
    let dir = tempfile::tempdir().expect("temp dir");
    let part = dir.path().join("kasirmu-0.0.44-android-arm64-v8a.apk.part");
    std::fs::write(&part, b"abc").expect("seed complete part");
    let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert!(
        part_is_complete(&part, 3, 3, sha).await,
        "size-complete part with matching checksum must be accepted without a request"
    );
    assert!(
        part_is_complete(&part, 3, 0, sha).await,
        "unknown manifest size: the checksum alone arbitrates completeness"
    );
    // A same-size part whose bytes are wrong is not accepted, and the helper
    // must not discard it: it may still be a resumable prefix if the
    // advertised size itself is wrong, so the 206/416 answer decides.
    assert!(!part_is_complete(&part, 3, 3, &"0".repeat(64)).await);
    assert!(
        part.exists(),
        "a refused complete part must be left for the resume flow"
    );
    // A part short of the advertised size is not hashed into acceptance:
    // ordinary resumes must not pay a full-file hash on every attempt.
    assert!(!part_is_complete(&part, 3, 4, sha).await);
    // An absurd advertised size past the download cap never verifies, and an
    // empty part never does either (empty-file digest, unknown size).
    assert!(
        !part_is_complete(
            &part,
            MAX_APK_DOWNLOAD_BYTES + 1,
            MAX_APK_DOWNLOAD_BYTES + 1,
            sha
        )
        .await
    );
    let empty_sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert!(!part_is_complete(&part, 0, 0, empty_sha).await);
}

#[test]
fn the_complete_part_check_runs_before_storage_and_range() {
    // Source pin: the helper alone does nothing if the command never calls
    // it, calls it after the storage pre-flight (a full disk would refuse a
    // download that needs no new bytes), or after the Range request (the
    // 416 discard this slice removes).
    let src = include_str!("updater.rs");
    let call = src
        .find("if part_is_complete(")
        .expect("download must verify a complete part");
    let storage = src
        .find("ensure_storage_for_download(&updates_dir")
        .expect("storage pre-flight");
    let range = src.find("request.header(\"Range\"").expect("range request");
    assert!(
        call < storage && call < range,
        "complete-part verification must precede the storage pre-flight and any Range request"
    );
}

#[tokio::test]
async fn sha256_file_reports_a_read_failure_instead_of_a_short_digest() {
    // A directory cannot be hashed: opening or reading it fails. The old
    // `while let Ok(n) = read(...)` loop treated that error as EOF, returned
    // the digest of whatever had been hashed (the empty digest for a first-read
    // failure), and the download path then deleted the resumable `.part` file
    // under a "Checksum mismatch" error. The helper must surface the failure.
    let dir = tempfile::tempdir().expect("temp dir");
    let result = sha256_file(dir.path()).await;
    let error = result.expect_err("a directory must not produce a digest");
    let message = error.to_string();
    assert!(
        message.contains("Verify open error") || message.contains("Verify read error"),
        "expected a verification error, got: {message}"
    );
}

#[test]
fn the_download_path_propagates_checksum_read_errors() {
    // Source pin: a deleted `?` or a reverted loop would compile and pass every
    // other test, so pin the call site and the absence of the old swallow.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter()
            .any(|line| line.contains("let computed_digest = sha256_file(&part_path).await?;")),
        "the download path no longer propagates the checksum read error"
    );
    assert!(
        !live
            .iter()
            .any(|line| line.contains("while let Ok(n) = verify_file.read")),
        "the verify loop swallows read errors again, deleting resumable .part files as checksum mismatches"
    );
}

#[test]
fn content_range_total_is_parsed_from_the_last_slash_segment() {
    assert_eq!(parse_content_range_total("bytes 100-199/200"), Some(200));
    assert_eq!(
        parse_content_range_total("bytes 0-4/104857600"),
        Some(104_857_600)
    );
    assert_eq!(parse_content_range_total("BYTES 1-2/3"), Some(3));
    assert_eq!(parse_content_range_total("bytes 1-2/*"), None);
    assert_eq!(parse_content_range_total("items 1-2/3"), None);
    assert_eq!(parse_content_range_total("bytes 1-2"), None);
    assert_eq!(parse_content_range_total(""), None);
}

#[test]
fn a_resumed_download_without_content_length_uses_the_content_range_total() {
    // A resumed 206 can omit Content-Length (chunked, or a decoded gzip body).
    // The old initial_offset + unwrap_or(0) formula then reported the bytes
    // already on disk as the WHOLE total, so the progress bar sat at 100% with
    // zero seconds remaining before a single new byte arrived.
    assert_eq!(
        response_total_bytes(true, 1_000, None, Some("bytes 1000-1999/2000"), 2_000),
        2_000,
        "the Content-Range total must beat the missing Content-Length sum"
    );
    // Without the header (or with a malformed one), the old fallback remains:
    assert_eq!(
        response_total_bytes(true, 1_000, Some(1_000), None, 2_000),
        2_000
    );
    assert_eq!(
        response_total_bytes(true, 1_000, Some(1_000), Some("junk"), 2_000),
        2_000
    );
    // A fresh 200 response has no offset to add:
    assert_eq!(
        response_total_bytes(false, 0, Some(5_000), None, 5_000),
        5_000
    );
    assert_eq!(
        response_total_bytes(false, 0, None, Some("bytes 0-9/10"), 0),
        0
    );
}

#[test]
fn a_resumed_total_saturates_instead_of_overflowing_on_an_absurd_content_length() {
    // A hostile or broken server can answer a resume with a Content-Length
    // near u64::MAX. Plain `initial_offset + content_length` then panics in
    // debug builds and wraps to a small total in release, where
    // download_ended_early reads the partial as already complete and the
    // checksum path deletes the resumable .part file. The saturating sum
    // lands past the download cap, so the manifest size stands in as the
    // total: no panic, no wrap, and a body short of the manifest size
    // still reads as ended early rather than finished.
    for content_length in [u64::MAX, u64::MAX - 1_000, u64::MAX - 1_001] {
        assert_eq!(
            response_total_bytes(true, 1_000, Some(content_length), None, 2_000),
            2_000
        );
    }
    assert_eq!(
        response_total_bytes(true, u64::MAX, Some(1), None, 2_000),
        2_000
    );
    // The fallback must also stay unevaluated when Content-Range carries a
    // usable total: unwrap_or evaluated the overflowing sum eagerly, so a
    // valid range header did not save the download from the panic/wrap.
    assert_eq!(
        response_total_bytes(
            true,
            1_000,
            Some(u64::MAX),
            Some("bytes 1000-1999/2000"),
            2_000
        ),
        2_000,
        "a valid Content-Range total wins without touching the fallback sum"
    );
    // A Content-Range total past u64::MAX does not parse; it falls back to
    // the same saturating sum rather than wrapping or being guessed at.
    assert_eq!(
        parse_content_range_total("bytes 1000-1999/18446744073709551616"),
        None
    );
    assert_eq!(
        response_total_bytes(
            true,
            1_000,
            Some(u64::MAX),
            Some("bytes 1000-1999/18446744073709551616"),
            2_000
        ),
        2_000
    );
    // And the substituted total still guards a genuinely short body.
    let total = response_total_bytes(true, 1_000, Some(u64::MAX), None, 2_000);
    assert!(download_ended_early(1_000, total));
    assert!(!download_ended_early(2_000, total));
}

#[test]
fn an_absurd_advertised_total_must_not_trap_a_complete_download() {
    // A server that persistently advertises an impossible length while
    // delivering the whole APK: the byte cap means the received count can
    // never reach that total, so download_ended_early keeps the complete
    // .part, the next attempt resumes past its end, the server answers
    // 416, the good partial is discarded, and the cycle repeats without
    // the checksum ever running. The manifest size stands in instead, so
    // a complete body reaches the checksum and a truncated one still
    // keeps its resumable partial.
    let total = response_total_bytes(false, 0, Some(u64::MAX), None, 27_000_000);
    assert_eq!(total, 27_000_000);
    assert!(!download_ended_early(27_000_000, total));
    assert!(download_ended_early(26_999_999, total));
    // One byte past the manifest size is already impossible.
    assert_eq!(
        response_total_bytes(false, 0, Some(2_001), None, 2_000),
        2_000
    );
    // A resumed Content-Range total past the cap is replaced the same way.
    assert_eq!(
        response_total_bytes(
            true,
            1_000,
            None,
            Some("bytes 1000-1999/18446744073709551615"),
            2_000
        ),
        2_000
    );
    // With no plausible manifest size the total is unknown (0), never the
    // hard ceiling: clamping to 512 MiB would trap a 27 MB APK the same
    // way, while 0 leaves the checksum as the arbiter.
    for expected in [0, u64::MAX] {
        let total = response_total_bytes(false, 0, Some(u64::MAX), None, expected);
        assert_eq!(total, 0);
        assert!(!download_ended_early(27_000_000, total));
    }
    assert_eq!(
        response_total_bytes(false, 0, Some(MAX_APK_DOWNLOAD_BYTES + 1), None, 0),
        0
    );
    // Advertised totals at or under the cap are trusted as before, even
    // when they disagree with the manifest size or the offset on disk:
    // the server is describing the representation it is sending, and the
    // checksum still verifies the finished file.
    assert_eq!(
        response_total_bytes(false, 0, Some(MAX_APK_DOWNLOAD_BYTES), None, 0),
        MAX_APK_DOWNLOAD_BYTES
    );
    assert_eq!(
        response_total_bytes(false, 0, Some(1_999), None, 2_000),
        1_999
    );
    let total = response_total_bytes(true, 1_000, None, Some("bytes 1000-1499/500"), 2_000);
    assert_eq!(total, 500);
    assert!(!download_ended_early(1_000, total));
}

#[test]
fn a_download_total_never_reports_above_the_known_total() {
    // A server that sends more bytes than its own Content-Range claimed must
    // not drive the rendered progress bar past 100%.
    let total = response_total_bytes(true, 100, Some(50), Some("bytes 100-149/150"), 150);
    assert_eq!(total, 150);
    let percentage = ((200_f64 / total as f64) * 100.0).min(100.0);
    assert_eq!(percentage, 100.0);
}

#[test]
fn the_download_command_takes_its_total_from_the_content_range_helper() {
    // The unit tests above prove the helper; this pin proves the command
    // actually calls it. Deleting the call site would compile and leave every
    // helper test green while the resumed-206 progress bug returned.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter()
            .any(|line| line.contains("response_total_bytes(")),
        "start_apk_download must derive total_bytes through response_total_bytes"
    );
    assert!(
        live.iter()
            .any(|line| line.contains("reqwest::header::CONTENT_RANGE")),
        "the download must read the Content-Range header"
    );
    assert!(
        live.iter()
            .all(|line| line.trim() != "initial_offset + content_length"),
        "the old missing-header formula must not sit in the command"
    );
}

#[test]
fn content_range_start_is_parsed_before_the_dash() {
    assert_eq!(
        parse_content_range_start("bytes 1000-1999/2000"),
        Some(1000)
    );
    assert_eq!(parse_content_range_start("BYTES 0-9/10"), Some(0));
    assert_eq!(parse_content_range_start("bytes */2000"), None);
    assert_eq!(parse_content_range_start("items 1-2/3"), None);
    assert_eq!(parse_content_range_start("bytes 1-2"), None);
    assert_eq!(parse_content_range_start(""), None);
}

#[test]
fn a_resumed_download_refuses_a_206_from_a_different_offset() {
    // A 206 that starts somewhere other than the offset we asked for is not a
    // continuation of the partial file: appending it shifts the whole body and
    // guarantees a checksum failure. A matching start (or a missing/malformed
    // header, for servers that send none) still resumes.
    assert!(resume_matches_requested_offset(
        Some("bytes 1000-1999/2000"),
        1000
    ));
    assert!(!resume_matches_requested_offset(
        Some("bytes 0-999/2000"),
        1000
    ));
    assert!(!resume_matches_requested_offset(
        Some("bytes 500-1499/2000"),
        1000
    ));
    assert!(resume_matches_requested_offset(None, 1000));
    assert!(resume_matches_requested_offset(Some("junk"), 1000));
}

#[test]
fn the_download_command_checks_the_resumed_range_start_against_its_offset() {
    // Unit tests above prove resume_matches_requested_offset; this pin proves
    // the resumed arm of start_apk_download actually calls it. Deleting the
    // check would compile and leave every helper test green while an offset-
    // shifted 206 was appended and failed at the checksum.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(
        live.iter()
            .any(|line| line.contains("resume_matches_requested_offset(")),
        "the resumed arm must compare the 206 Content-Range start with initial_offset"
    );
    assert!(
        live.iter()
            .any(|line| line.contains("does not continue the download")),
        "an offset-shifted 206 must be refused, not appended"
    );
}

#[test]
fn a_clean_stream_that_ends_short_is_not_a_finished_download() {
    // A body that ends without a socket error but short of the length the
    // response header promised is an incomplete transfer, not a complete APK.
    assert!(download_ended_early(99, 100));
    assert!(download_ended_early(0, 1));
    // The exact length, and a server that sent more than promised, are not
    // "early" -- the checksum stays the arbiter for those.
    assert!(!download_ended_early(100, 100));
    assert!(!download_ended_early(101, 100));
    // No advertised length (total 0) means there is nothing to compare with;
    // the checksum is the only arbiter, and the old behaviour must remain.
    assert!(!download_ended_early(0, 0));
    assert!(!download_ended_early(10, 0));
}

#[test]
fn download_storage_requirement_is_twice_the_apk_plus_headroom() {
    // Plan 5.2: available cache partition must be >= (APK_SIZE * 2) + 100 MB.
    assert_eq!(required_storage_bytes(0), None);
    assert_eq!(
        required_storage_bytes(25 * 1024 * 1024),
        Some(2 * 25 * 1024 * 1024 + 100 * 1024 * 1024)
    );
    // An absurd manifest value saturates rather than wrapping to a tiny floor.
    assert_eq!(required_storage_bytes(u64::MAX), Some(u64::MAX));
}

#[test]
fn a_low_storage_volume_is_refused_with_typed_shortfall() {
    let apk = 25 * 1024 * 1024;
    let required = required_storage_bytes(apk).unwrap();
    assert!(check_download_storage(required, apk).is_ok());
    assert!(check_download_storage(required + 1, apk).is_ok());

    let err = check_download_storage(required - 1, apk)
        .expect_err("one byte short of the requirement must be refused");
    match err {
        AppError::InsufficientStorage {
            required_mb,
            available_mb,
        } => {
            assert_eq!(required_mb, required.div_ceil(1024 * 1024));
            assert_eq!(available_mb, (required - 1) / (1024 * 1024));
            assert!(available_mb < required_mb);
        }
        other => panic!("expected InsufficientStorage, got {other:?}"),
    }
}

#[test]
fn a_manifest_without_a_size_never_blocks_on_storage() {
    // size_bytes is Option in the manifest; a missing (or zero) value means
    // there is no advertised requirement to pre-flight against, so the
    // download proceeds and the transfer is the arbiter.
    assert!(required_storage_bytes(0).is_none());
    assert!(check_download_storage(0, 0).is_ok());
}

#[test]
fn the_download_command_preflights_storage_before_touching_the_partial_or_http() {
    // The helpers above prove the arithmetic; this pin proves
    // start_apk_download actually calls them, after the already-verified-target
    // early return (a copy on disk needs no new space) and before any request
    // opens or truncates the .part file.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let verified = live
        .iter()
        .position(|line| line.contains("if target_path.exists()"));
    let preflight = live.iter().position(|line| {
        line.contains("ensure_storage_for_download(&updates_dir, expected_size_bytes)")
    });
    let client = live
        .iter()
        .position(|line| line.contains("let client = build_download_client(DOWNLOAD_READ_TIMEOUT"));
    assert!(
        verified.is_some(),
        "the verified-target early return is gone"
    );
    assert!(
        preflight.is_some(),
        "start_apk_download must run the storage pre-flight"
    );
    assert!(client.is_some(), "the bounded download client call is gone");
    assert!(
        verified.unwrap() < preflight.unwrap() && preflight.unwrap() < client.unwrap(),
        "storage pre-flight must sit after the verified-target return and before the HTTP client"
    );
    assert!(
        live.iter()
            .any(|line| line.contains("platform_instance_guard::get_disk_space")),
        "the pre-flight must measure the real volume via platform_instance_guard"
    );
}

#[test]
fn the_download_command_refuses_an_early_eof_before_hashing_it() {
    // The unit test above proves the helper; this pin proves the command calls
    // it and at the right place. An early clean EOF used to fall through to
    // the checksum mismatch branch, which DELETES the .part file -- throwing
    // away every received byte and forcing a 100 MB restart. The guard must
    // sit between the chunk loop and the digest.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let guard = live
        .iter()
        .position(|line| line.contains("if download_ended_early(received_bytes, total_bytes)"));
    let hash = live
        .iter()
        .position(|line| line.contains("let computed_digest = sha256_file(&part_path).await?;"));
    assert!(
        guard.is_some(),
        "start_apk_download must check for a body shorter than its advertised length"
    );
    assert!(hash.is_some(), "the checksum call must still exist");
    assert!(
        guard.unwrap() < hash.unwrap(),
        "the early-EOF guard must run before the checksum, whose mismatch branch deletes the resumable .part"
    );
    assert!(
        live.iter().any(|line| line
            .contains("Download ended early after {received_bytes} of {total_bytes} bytes")),
        "the early-EOF error must name the received and advertised lengths"
    );
}

#[test]
fn backup_storage_requirement_adds_fifty_mib_headroom() {
    // Matches the bridge backup/restore pre-flight: live database size plus a
    // 50 MiB margin. A huge size saturates instead of wrapping to a tiny floor.
    assert_eq!(required_backup_storage_bytes(0), 50 * 1024 * 1024);
    assert_eq!(
        required_backup_storage_bytes(200 * 1024 * 1024),
        250 * 1024 * 1024
    );
    assert_eq!(required_backup_storage_bytes(u64::MAX), u64::MAX);
}

#[test]
fn a_low_storage_volume_refuses_the_pre_update_backup_with_typed_shortfall() {
    let db = 200 * 1024 * 1024;
    let required = required_backup_storage_bytes(db);
    assert!(check_backup_storage(required, db).is_ok());
    assert!(check_backup_storage(required + 1, db).is_ok());

    let err = check_backup_storage(required - 1, db)
        .expect_err("one byte short of the snapshot requirement must be refused");
    match err {
        AppError::InsufficientStorage {
            required_mb,
            available_mb,
        } => {
            assert_eq!(required_mb, required.div_ceil(1024 * 1024));
            assert_eq!(available_mb, (required - 1) / (1024 * 1024));
            assert!(available_mb < required_mb);
        }
        other => panic!("expected InsufficientStorage, got {other:?}"),
    }
}

#[test]
fn the_live_database_size_comes_from_sqlite_page_counters() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("vault.db");
    let conn = rusqlite::Connection::open(&path).expect("open db");
    conn.execute_batch("PRAGMA page_size = 4096; CREATE TABLE t (x); INSERT INTO t VALUES (1);")
        .expect("seed db");
    let size = current_database_size_bytes(&conn);
    assert!(
        size >= 4096 && size.is_multiple_of(4096),
        "page_count * page_size must be a positive page multiple, got {size}"
    );
}

#[test]
fn the_prepare_command_preflights_backup_storage_before_vacuum() {
    // The download pre-flight only covers the download phase; the vault can
    // grow before install. The snapshot pre-flight must run before VACUUM INTO
    // and after the managed-path guard, with the connection lock released
    // around the filesystem probe (BR-C4).
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let guard = live
        .iter()
        .position(|line| line.contains("if !is_managed_apk_path(&path, &updates_dir).await"));
    let reusable = live
        .iter()
        .position(|line| line.contains("if !existing_snapshot_is_reusable(&backup_target)"));
    let preflight = live
        .iter()
        .position(|line| line.contains("ensure_storage_for_backup(&backup_dir, db_size_bytes)?;"));
    let vacuum = live.iter().position(|line| line.contains("VACUUM INTO ?1"));
    assert!(guard.is_some(), "the managed-APK guard is gone");
    assert!(reusable.is_some(), "the reusable-snapshot skip is gone");
    assert!(
        preflight.is_some(),
        "prepare_and_launch_update must pre-flight backup storage"
    );
    assert!(vacuum.is_some(), "the VACUUM INTO call is gone");
    assert!(
        guard.unwrap() < reusable.unwrap()
            && reusable.unwrap() < preflight.unwrap()
            && preflight.unwrap() < vacuum.unwrap(),
        "backup storage pre-flight must run after the path guard and before VACUUM INTO"
    );
    assert!(
        live.iter()
            .any(|line| line.contains("current_database_size_bytes(&conn)")),
        "the pre-flight must size the live database through SQLite's page counters"
    );
}

// ── Update source trust boundary ───────────────────────────────────
//
// The manifest carries BOTH the APK url and the sha256 the download is
// verified against, so the hash only proves the bytes match the manifest.
// If either hop may ride plain HTTP, a network attacker rewrites both and
// the checksum happily verifies the attacker APK. decide_update must not
// offer an asset whose url is not HTTPS (loopback excepted for local dev)
// or whose digest is not a SHA-256 hex string at all.

#[test]
fn decide_update_refuses_a_plain_http_asset_url() {
    let result = decide_update(
        manifest_at("0.0.42", None, Some("http://example.com/a.apk")),
        "0.0.41",
        "android-arm64-v8a",
    );
    assert!(
        !result.update_available,
        "an http asset must not be offered"
    );
    assert!(result.download_url.is_none());
    assert!(result.sha256.is_none());
    assert!(
        result.release_without_asset,
        "a newer release with no installable asset must not read as up to date"
    );
}

#[test]
fn decide_update_refuses_a_malformed_asset_digest() {
    let mut manifest = manifest_at("0.0.42", None, Some("https://example.com/a.apk"));
    manifest
        .platforms
        .get_mut("android-arm64-v8a")
        .expect("asset")
        .sha256 = "not-a-digest".to_string();
    let result = decide_update(manifest, "0.0.41", "android-arm64-v8a");
    assert!(
        !result.update_available,
        "a malformed digest must not be offered"
    );
    assert!(result.download_url.is_none());
    assert!(result.release_without_asset);
}

#[test]
fn decide_update_refuses_a_blank_asset_url() {
    let result = decide_update(
        manifest_at("0.0.42", None, Some("  ")),
        "0.0.41",
        "android-arm64-v8a",
    );
    assert!(!result.update_available);
    assert!(result.download_url.is_none());
}

#[test]
fn both_update_commands_validate_their_source_before_fetching() {
    // Source pin: the pure helpers above prove the rule, this proves the
    // commands actually call them before any network/filesystem work, and
    // that both clients carry the redirect policy (an HTTPS fetch that
    // redirects to HTTP is an HTTP fetch).
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let pos = |needle: &str| {
        live.iter()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    assert!(
        pos("validate_update_url(manifest_url") < pos(".get(manifest_url)"),
        "manifest URL must be validated before the fetch"
    );
    assert!(
        pos("validate_update_url(&url") < pos("app_cache_dir()"),
        "download URL must be validated before filesystem work"
    );
    assert!(
        pos("validate_expected_sha256(&expected_sha256)?;") < pos("app_cache_dir()"),
        "digest must be validated before it can delete a verified APK"
    );
    assert_eq!(
        live.iter()
            .filter(|line| line.contains(".redirect(update_redirect_policy())"))
            .count(),
        2,
        "manifest and download clients must both refuse redirect downgrades"
    );
}

#[test]
fn the_download_stream_is_capped_at_the_expected_size() {
    // The storage pre-flight trusts the manifest size, but nothing bounded
    // the stream itself: a server (or a rewritten manifest pointing at one)
    // could send bytes forever and fill the cache volume, because the
    // checksum only runs after the stream ends. The cap must be checked
    // per chunk, before the chunk is written.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let cap = live
        .iter()
        .position(|line| line.contains("download_exceeded_expected("));
    let write = live
        .iter()
        .position(|line| line.contains("file.write_all(&chunk)"));
    assert!(
        cap.is_some(),
        "the download loop must cap the stream at the expected size"
    );
    assert!(write.is_some());
    assert!(
        cap.unwrap() < write.unwrap(),
        "the cap must refuse the chunk before it is written"
    );
    // The refused partial is unlinked only after the handle shuts down:
    // an open handle blocks the remove on Windows.
    let loop_cap = live
        .iter()
        .position(|line| line.contains("download_exceeded_expected(received_bytes, chunk.len()"));
    let after_cap = &live[loop_cap.unwrap()..];
    let shutdown = after_cap
        .iter()
        .position(|line| line.contains("file.shutdown()"));
    let remove = after_cap
        .iter()
        .position(|line| line.contains("remove_file(&part_path)"));
    assert!(shutdown.is_some(), "the cap branch must close the handle");
    assert!(remove.is_some());
    assert!(
        shutdown.unwrap() < remove.unwrap(),
        "the handle must shut down before the partial is removed"
    );
}

#[test]
fn an_unknown_expected_size_still_caps_the_download_stream() {
    // The renderer passes fileSizeBytes ?? 0, so an expected size of 0 means
    // "unknown", not "unlimited" -- but download_exceeded_expected treats 0
    // as no cap at all, and the storage pre-flight is skipped for 0 too. A
    // hostile or compromised manifest server could therefore stream bytes
    // forever and fill the tablet cache before the checksum ever runs. The
    // stream must fall back to a hard ceiling, and an absurd advertised
    // size must not raise the cap past that ceiling either.
    assert_eq!(download_cap_bytes(0), MAX_APK_DOWNLOAD_BYTES);
    assert_eq!(download_cap_bytes(1024), 1024);
    assert_eq!(download_cap_bytes(u64::MAX), MAX_APK_DOWNLOAD_BYTES);
    assert!(download_exceeded_expected(
        MAX_APK_DOWNLOAD_BYTES,
        1,
        download_cap_bytes(0)
    ));
    assert!(!download_exceeded_expected(
        MAX_APK_DOWNLOAD_BYTES - 1,
        1,
        download_cap_bytes(0)
    ));
    // The helper only matters if the command actually caps with it: the
    // oversized-partial check, the per-chunk check and the advertised-total
    // check must all go through download_cap_bytes, never the raw
    // renderer-supplied size.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert_eq!(
        live.iter()
            .filter(|line| line.contains("download_cap_bytes(expected_size_bytes)"))
            .count(),
        3,
        "partial, per-chunk and advertised-total caps must use the hard-ceiling cap"
    );
    assert!(
        !live
            .iter()
            .any(|line| line.contains("download_exceeded_expected(")
                && line.contains(", expected_size_bytes)")),
        "no cap check may use the raw expected size, where 0 means unlimited"
    );
}

#[test]
fn a_partially_malformed_version_never_shifts_its_components() {
    // parse_version used to DROP a component it could not parse and compare
    // the rest shifted one place left: "0.x.2" read as [0, 2], which is
    // newer than the running 0.1.0, so a malformed manifest offered what
    // is at best an unknown build as an update; and a floor of "0.x.40"
    // read as [0, 40], flagging every 0.0.x device below-minimum even
    // though an unparseable floor is documented to fail open. A version
    // with any malformed component is unparseable as a whole: it offers
    // no update and enforces no floor.
    assert!(!is_version_newer("0.1.0", "0.x.2"));
    assert!(!is_version_newer("0.0.41", "0..42"));
    assert!(!is_version_newer("0.0.41", "0.0.42-beta"));
    assert!(!is_version_newer("0.0.41", "0.0.4294967296"));
    assert!(!is_version_newer("0.0.41", "0.0.+42"));
    assert!(!is_below_min_supported("0.0.39", Some("0.x.40")));
    assert!(!is_below_min_supported("0.0.39", Some("0..40")));
    // The well-formed spellings the manifest generator emits still parse,
    // including the optional v prefix and stray outer whitespace.
    assert!(is_version_newer("0.0.41", " v0.0.42 "));
    assert!(is_below_min_supported("0.0.39", Some("v0.0.40")));
    // And the decision the renderer acts on: a malformed release version
    // is not an available update, however installable its asset looks.
    let result = decide_update(
        manifest_at("0.x.2", None, Some("https://example.com/a.apk")),
        "0.1.0",
        "android-arm64-v8a",
    );
    assert!(!result.update_available);
    assert!(!result.release_without_asset);
}

#[test]
fn a_trailing_zero_component_does_not_make_a_version_newer() {
    // Vec ordering ranks a longer prefix above its prefix, so comparing the
    // parsed components directly read "0.0.44.0" as newer than the running
    // "0.0.44": a manifest spelled with a trailing zero offered the build
    // already installed, and installing it could never clear the offer.
    // The same spelling as a floor flagged the current build below-minimum.
    // Trailing zero components name the same version, whichever side of the
    // comparison carries them; a trailing non-zero component is still newer.
    assert!(!is_version_newer("0.0.44", "0.0.44.0"));
    assert!(!is_version_newer("0.0.44.0", "0.0.44"));
    assert!(!is_version_newer("1", "1.0.0"));
    assert!(!is_version_newer("1.0.0", "1"));
    assert!(is_version_newer("0.0.44", "0.0.44.1"));
    assert!(!is_below_min_supported("0.0.44", Some("0.0.44.0")));
    assert!(is_below_min_supported("0.0.44", Some("0.0.44.1")));
    // And the decision the renderer acts on: the same release spelled with a
    // trailing zero is not an available update.
    let result = decide_update(
        manifest_at("0.0.44.0", None, Some("https://example.com/a.apk")),
        "0.0.44",
        "android-arm64-v8a",
    );
    assert!(!result.update_available);
    assert!(!result.release_without_asset);
}

#[test]
fn update_clients_do_not_honour_env_proxy() {
    // Both update URLs are validated before the fetch (HTTPS, or loopback
    // HTTP for a dev server), but reqwest's default client also honours
    // HTTP_PROXY/HTTPS_PROXY from the environment: the validated request
    // is then handed to a proxy the URL never named. For the loopback-HTTP
    // manifest that proxy receives the request in cleartext and can answer
    // with a manifest of its own -- and because the manifest carries both
    // the APK url and the sha256 it is verified against, a rewritten
    // manifest verifies the attacker's APK. For HTTPS the proxy still
    // learns the update host/timing and can stall or refuse the update.
    // The image-download and sync clients set `no_proxy` for the same
    // reason; the updater clients must too. Behavioural proof would need
    // mutating process env, which races parallel tests building clients,
    // and reqwest does not expose its proxy config at runtime, so the
    // property is pinned on the source like the redirect-policy count.
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert_eq!(
        live.iter()
            .filter(|line| line.contains(".no_proxy()"))
            .count(),
        2,
        "manifest and download clients must both refuse env/system proxies"
    );
}

// ── Manifest body cap ───────────────────────────────────────────────
//
// check_app_update read the manifest with response.json().await: reqwest
// buffers the WHOLE body before parsing, so nothing bounded how much a
// hostile or compromised manifest server (or the loopback-HTTP dev
// endpoint) could make the tablet hold in memory inside the 10 s
// timeout. A real latest-android.json is a few KiB -- version, notes,
// one asset per ABI -- so the body is capped well above any legitimate
// manifest and refused past it, declared or streamed.

/// Serve exactly one raw HTTP response (head + body as given), return port.
async fn serve_raw_response(response: Vec<u8>) -> u16 {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind a local listener");
    let port = listener.local_addr().expect("local addr").port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await;
        let _ = socket.write_all(&response).await;
        let _ = socket.shutdown().await;
    });
    port
}

async fn fetch_manifest_from(port: u16) -> Result<AndroidUpdateManifest, AppError> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("build the client");
    let response = client
        .get(format!("http://127.0.0.1:{port}/latest-android.json"))
        .send()
        .await
        .expect("the head arrives");
    read_manifest(response).await
}

fn manifest_json_with_notes(notes_len: usize) -> String {
    format!(
        "{{\"version\":\"0.0.42\",\"notes\":\"{}\",\"platforms\":{{}}}}",
        "x".repeat(notes_len)
    )
}

#[tokio::test]
async fn an_oversized_declared_manifest_is_refused_before_reading() {
    // The server declares a body past the cap and then sends nothing: the
    // refusal must come from the declared length alone, not from trying
    // to buffer the body and failing some other way.
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        MAX_MANIFEST_BYTES + 1
    );
    let port = serve_raw_response(head.into_bytes()).await;
    let error = fetch_manifest_from(port)
        .await
        .expect_err("a manifest declaring more than the cap must be refused");
    assert!(
        error.to_string().contains("exceeds"),
        "the refusal must name the size cap, got: {error}"
    );
}

#[tokio::test]
async fn an_oversized_streamed_manifest_is_refused_without_a_declared_length() {
    // Chunked transfer declares no length, so only the streaming cap can
    // stop this: one byte past the cap, delivered as a valid manifest
    // shape, must refuse on size rather than parse (or buffer) whole.
    let body = manifest_json_with_notes(MAX_MANIFEST_BYTES as usize);
    assert!(body.len() as u64 > MAX_MANIFEST_BYTES);
    let mut response =
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n"
            .to_vec();
    response.extend_from_slice(format!("{:x}\r\n", body.len()).as_bytes());
    response.extend_from_slice(body.as_bytes());
    response.extend_from_slice(b"\r\n0\r\n\r\n");
    let port = serve_raw_response(response).await;
    let error = fetch_manifest_from(port)
        .await
        .expect_err("a streamed manifest past the cap must be refused");
    assert!(
        error.to_string().contains("exceeds"),
        "the refusal must name the size cap, got: {error}"
    );
}

#[tokio::test]
async fn a_manifest_at_the_cap_still_parses() {
    // The cap must not refuse a legitimate manifest: a body of exactly
    // MAX_MANIFEST_BYTES (notes padded to fill it) parses whole.
    let overhead = manifest_json_with_notes(0).len();
    let body = manifest_json_with_notes(MAX_MANIFEST_BYTES as usize - overhead);
    assert_eq!(body.len() as u64, MAX_MANIFEST_BYTES);
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let port = serve_raw_response(response.into_bytes()).await;
    let manifest = fetch_manifest_from(port)
        .await
        .expect("a manifest at the cap is legitimate");
    assert_eq!(manifest.version, "0.0.42");
}

#[test]
fn a_custom_manifest_url_needs_settings_edit_not_just_read() {
    // Provenance: check_app_update accepted a caller-named manifest under
    // SETTINGS_READ alone, then returned that manifest's APK URL and
    // SHA-256 as an available update. A read-only session could point the
    // tablet at an attacker manifest (and make it fetch any HTTPS host);
    // the digest an EDIT user later trusted came from the same manifest,
    // so it verified nothing. Naming a non-default manifest is the same
    // authority as downloading/installing from it: SETTINGS_EDIT. The
    // default manifest stays SETTINGS_READ, and blank/default spellings
    // are not custom. Behavioural session test is impractical here (the
    // command needs AppState + network), so the classifier is tested
    // directly and the door wiring is source-pinned, as elsewhere in
    // this file.
    assert_eq!(non_default_manifest(None), None);
    assert_eq!(non_default_manifest(Some("")), None);
    assert_eq!(non_default_manifest(Some("   ")), None);
    assert_eq!(non_default_manifest(Some(DEFAULT_MANIFEST_URL)), None);
    let padded_default = format!("  {DEFAULT_MANIFEST_URL}  ");
    assert_eq!(non_default_manifest(Some(&padded_default)), None);
    assert_eq!(
        non_default_manifest(Some("  https://cdn.example.com/latest.json  ")),
        Some("https://cdn.example.com/latest.json")
    );

    let src = include_str!("updater.rs");
    let live = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let start = live
        .find("pub async fn check_app_update(")
        .expect("check_app_update must exist");
    let end = live[start..]
        .find("fn range_response_plan")
        .map(|offset| start + offset)
        .expect("range_response_plan must follow check_app_update");
    let door = &live[start..end];
    let read_gate = door
        .find("permissions::SETTINGS_READ")
        .expect("the default manifest check keeps its SETTINGS_READ gate");
    let edit_gate = door
        .find("permissions::SETTINGS_EDIT")
        .expect("a custom manifest must additionally require SETTINGS_EDIT");
    let fetch = door
        .find(".get(manifest_url)")
        .expect("the manifest fetch must exist");
    assert!(
        door.contains("non_default_manifest(custom_manifest_url.as_deref())"),
        "the EDIT gate must key off the tested classifier, not a second spelling of the rule"
    );
    assert!(
        read_gate < edit_gate && edit_gate < fetch,
        "both gates must run before any manifest fetch"
    );
}

#[test]
fn download_and_install_doors_require_settings_edit_not_read() {
    // Provenance audit: start_apk_download takes a renderer-supplied URL
    // AND digest, so a self-consistent attacker pair verifies nothing by
    // itself; what makes that acceptable is that naming the pair needs
    // the same authority as naming a custom manifest or installing --
    // SETTINGS_EDIT, never the SETTINGS_READ that suffices for the
    // default-manifest check. prepare_and_launch_update is the install
    // door and carries the same gate. The registration census counts a
    // door as gated for ANY permission, so downgrading either gate to
    // SETTINGS_READ would stay green without this pin. Behavioural
    // session tests are impractical here (AppState + network/filesystem),
    // so the door wiring is source-pinned, as elsewhere in this file.
    let src = include_str!("updater.rs");
    let live = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let door = |start_needle: &str, end_needle: Option<&str>| {
        let start = live.find(start_needle).expect("door must exist");
        let end = end_needle
            .map(|needle| {
                live[start..]
                    .find(needle)
                    .map(|offset| start + offset)
                    .expect("door end must exist")
            })
            .unwrap_or(live.len());
        &live[start..end]
    };
    let download = door(
        "pub async fn start_apk_download(",
        Some("const PRE_UPDATE_BACKUP_PREFIX"),
    );
    let edit_gate = download
        .find("permissions::SETTINGS_EDIT")
        .expect("start_apk_download must require SETTINGS_EDIT");
    assert!(
        !download.contains("permissions::SETTINGS_READ"),
        "SETTINGS_READ must not suffice to name an APK URL and digest"
    );
    let validate = download
        .find("validate_update_url(&url")
        .expect("the download URL validation must exist");
    assert!(
        edit_gate < validate,
        "the EDIT gate must run before any URL/digest handling"
    );

    let install = door("pub async fn prepare_and_launch_update(", None);
    let edit_gate = install
        .find("permissions::SETTINGS_EDIT")
        .expect("prepare_and_launch_update must require SETTINGS_EDIT");
    assert!(
        !install.contains("permissions::SETTINGS_READ"),
        "SETTINGS_READ must not suffice to install an APK"
    );
    let managed = install
        .find("is_managed_apk_path(&path, &updates_dir)")
        .expect("the managed-path confinement must exist");
    assert!(
        edit_gate < managed,
        "the EDIT gate must run before the install path is acted on"
    );
}
// ── The manifest door and the storage pre-flights (round 36) ─────────
//
// check_app_update is the one updater door that needs no AppHandle: it takes a
// session, an optional manifest URL and the state. A loopback HTTP socket is
// therefore enough to drive its whole body, and the two storage pre-flights are
// pure functions over a directory.

mod doors {
    use super::*;

    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use kasirmu_test_support::tempdir;
    use platform_core::StoreDatabaseManager;

    const OWNER: &str = "tok-updater-owner";
    const VIEWER: &str = "tok-updater-viewer";
    const STORE: &str = "store-up";

    fn updater_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
        let dir = tempdir();
        let conn = migrations::fresh_db();
        migrations::seed_provisioned_baseline(&conn);
        {
            let store = kasirmu_core::Store::new(&conn);
            store.seed_default_roles().unwrap();
            conn.execute_batch(
                "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                    ('role-updater-viewer', 'Updater Viewer', '[\"reports:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-up', 'up-owner', 'hash', 'Updater Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('user-up-viewer', 'up-viewer', 'hash', 'Viewer', 'role-updater-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
        }
        let mut state = AppState::for_test_with_conn(conn);
        state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
        {
            let mut sessions = state.session_store.write().unwrap();
            for (token, user, role) in [
                (OWNER, "user-up", "role-owner"),
                (VIEWER, "user-up-viewer", "role-updater-viewer"),
            ] {
                sessions.insert(
                    token.to_string(),
                    SessionContext::new(
                        user.to_string(),
                        role.to_string(),
                        "term-up".to_string(),
                        STORE.to_string(),
                        "inst-up".to_string(),
                        "store-pos".to_string(),
                        None,
                        0,
                    ),
                );
            }
        }
        let app = tauri::test::mock_builder()
            .manage(state)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        (app, dir)
    }

    async fn manifest_server(body: String) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        port
    }

    /// A complete manifest body. The version is spliced in by the caller so the
    /// same fixture serves the newer and the equal-release cases.
    fn manifest_json(version: &str) -> String {
        let mut body = String::from(
            r#"{"version":"__V__","release_date":"2026-12-28","notes":"round 36","platforms":{"android-arm64-v8a":{"url":"https://example.test/kasir-arm64.apk","sha256":"1111111111111111111111111111111111111111111111111111111111111111","size_bytes":123456},"android-universal":{"url":"https://example.test/kasir-universal.apk","sha256":"2222222222222222222222222222222222222222222222222222222222222222","size_bytes":234567}}}"#,
        );
        body = body.replace("__V__", version);
        body
    }

    #[tokio::test]
    async fn the_manifest_door_reports_a_newer_release_from_a_loopback_server() {
        let (app, _dir) = updater_state();
        let state = app.state::<AppState>();
        let port = manifest_server(manifest_json("9.9.9")).await;
        let url = format!("http://127.0.0.1:{port}/latest-android.json");

        let result = check_app_update(OWNER.to_string(), Some(url), state.clone())
            .await
            .expect("the manifest is served");
        assert!(
            result.update_available,
            "9.9.9 is newer than the crate version"
        );
        assert_eq!(result.latest_version, "9.9.9");
        assert_eq!(result.release_notes.as_deref(), Some("round 36"));
        assert_eq!(
            result.current_version,
            env!("CARGO_PKG_VERSION"),
            "the door reports the running build"
        );
    }

    #[tokio::test]
    async fn a_custom_manifest_needs_the_edit_grant_and_a_trusted_url() {
        let (app, _dir) = updater_state();
        let state = app.state::<AppState>();

        // A reports:view session may ask about the DEFAULT manifest, but a
        // caller-supplied URL is an edit-granted action.
        let viewer_custom = check_app_update(
            VIEWER.to_string(),
            Some("http://127.0.0.1:1/latest.json".into()),
            state.clone(),
        )
        .await;
        assert!(
            matches!(viewer_custom, Err(AppError::PermissionDenied(_))),
            "custom manifests need settings:edit: {viewer_custom:?}"
        );

        // A plain-HTTP host that is not loopback is refused before any request.
        let insecure = check_app_update(
            OWNER.to_string(),
            Some("http://example.test/latest-android.json".into()),
            state.clone(),
        )
        .await;
        assert!(
            matches!(insecure, Err(AppError::Invalid(_))),
            "a non-loopback HTTP manifest is refused: {insecure:?}"
        );

        let missing_session =
            check_app_update("tok-not-a-session".into(), None, state.clone()).await;
        assert!(
            matches!(missing_session, Err(AppError::InvalidSession)),
            "an unknown token refuses"
        );
    }

    #[tokio::test]
    async fn a_manifest_server_error_is_refused_before_parsing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (app, _dir) = updater_state();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = [0u8; 512];
            let _ = socket.read(&mut request).await;
            let body = "upstream unavailable";
            let response = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        let url = format!("http://127.0.0.1:{port}/latest-android.json");
        let result = check_app_update(OWNER.to_string(), Some(url), app.state::<AppState>()).await;
        assert!(
            matches!(result, Err(AppError::Internal(ref message)) if message.contains("HTTP 503")),
            "a non-success response must be refused: {result:?}"
        );
    }
    #[tokio::test]
    async fn a_manifest_not_found_is_refused_before_parsing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (app, _dir) = updater_state();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = [0u8; 512];
            let _ = socket.read(&mut request).await;
            let body = "missing";
            let response = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        let url = format!("http://127.0.0.1:{port}/latest-android.json");
        let result = check_app_update(OWNER.to_string(), Some(url), app.state::<AppState>()).await;
        assert!(
            matches!(result, Err(AppError::Internal(ref message)) if message.contains("HTTP 404")),
            "a missing manifest must be refused: {result:?}"
        );
    }

    #[tokio::test]
    async fn an_oversized_manifest_is_refused_before_json_parsing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (app, _dir) = updater_state();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = [0u8; 512];
            let _ = socket.read(&mut request).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_MANIFEST_BYTES + 1
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        let url = format!("http://127.0.0.1:{port}/latest-android.json");
        let result = check_app_update(OWNER.to_string(), Some(url), app.state::<AppState>()).await;
        assert!(
            matches!(result, Err(AppError::Internal(ref message)) if message.contains("Manifest exceeds")),
            "oversized manifest must be refused: {result:?}"
        );
    }
    #[tokio::test]
    async fn a_manifest_that_is_not_json_is_refused() {
        let (app, _dir) = updater_state();
        let state = app.state::<AppState>();
        let port = manifest_server("not-json-at-all".into()).await;
        let url = format!("http://127.0.0.1:{port}/latest-android.json");

        let result = check_app_update(OWNER.to_string(), Some(url), state.clone()).await;
        assert!(
            result.is_err(),
            "a body that is not a manifest must not read as up-to-date: {result:?}"
        );
    }

    #[tokio::test]
    async fn both_storage_pre_flights_name_the_shortfall() {
        let dir = tempdir();
        let path = dir.path().to_path_buf();

        // An APK far larger than any runner's free space: 2 * size + headroom
        // cannot fit, so the download pre-flight refuses with MiB figures.
        let huge = u64::MAX / 4;
        let refused = ensure_storage_for_download(&path, huge);
        match refused {
            Err(AppError::InsufficientStorage {
                required_mb,
                available_mb,
            }) => assert!(
                required_mb > available_mb,
                "the refusal must name a real shortfall ({required_mb} needed, {available_mb} free)"
            ),
            other => panic!("expected an insufficient-storage refusal, got {other:?}"),
        }

        // Zero bytes means "size unknown": the pre-flight stands aside.
        ensure_storage_for_download(&path, 0).expect("an unknown size is not a refusal");
        ensure_storage_for_backup(&path, 0).expect("an unknown db size is not a refusal");

        let backup = ensure_storage_for_backup(&path, u64::MAX / 4);
        assert!(
            matches!(backup, Err(AppError::InsufficientStorage { .. })),
            "the backup pre-flight refuses an impossible snapshot: {backup:?}"
        );

        // The probe answers for a path that does not exist yet (statvfs walks
        // to the parent volume on APFS and on Linux alike), so a pre-flight
        // before mkdir still checks the real volume.
        let absent = path.join("no-such-dir");
        assert!(
            probe_available_bytes(&absent).is_some(),
            "an absent leaf must still probe its volume"
        );
        ensure_storage_for_download(&absent, 1024).expect("1 KiB fits any runner");
    }
}

#[test]
fn the_download_door_claims_the_single_download_slot_before_touching_files() {
    // Two concurrent calls for the same version share one `.part` path:
    // both read its length, both append/truncate it, and either can rename
    // or delete the other's partial mid-stream. A call for a DIFFERENT
    // version is no safer -- its success prune deletes every other owned
    // APK and `.part`, including the one still being written. The door
    // must therefore claim the single download slot before it creates,
    // reads, truncates, renames or prunes anything in the updates dir.
    // Behavioural session tests are impractical here (AppHandle + network),
    // so the wiring is source-pinned, as elsewhere in this file; the claim
    // itself is behaviour-tested below.
    let src = include_str!("updater.rs");
    let live = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let start = live
        .find("pub async fn start_apk_download(")
        .expect("download door must exist");
    let end = live[start..]
        .find("const PRE_UPDATE_BACKUP_PREFIX")
        .map(|offset| start + offset)
        .expect("download door end must exist");
    let door = &live[start..end];
    let claim = door
        .find("claim_apk_download()")
        .expect("start_apk_download must claim the single download slot");
    let first_touch = door
        .find("tokio::fs::create_dir_all")
        .expect("the updates-dir creation must exist");
    assert!(
        claim < first_touch,
        "the download claim must be taken before the updates directory is touched"
    );
}

#[test]
fn a_second_apk_download_cannot_claim_the_slot_until_the_first_releases_it() {
    // The claim is the whole concurrency fix, so pin its contract directly:
    // exactly one holder at a time, and dropping the holder (every exit
    // path of the door, cancellation included) frees the slot -- a claim
    // that never released would brick the updater until restart, and one
    // that admitted two holders would reopen the shared-`.part` race.
    let first = claim_apk_download().expect("the first download claims the slot");
    assert!(
        claim_apk_download().is_none(),
        "a second concurrent download must be refused, not share the .part file"
    );
    drop(first); // skipcq: RS-E1011 -- ApkDownloadClaim is not Copy (it implements Drop); early drop releases the download slot
    assert!(
        claim_apk_download().is_some(),
        "releasing the claim must let the next download start"
    );
}

// ── Launch re-verifies the digest the download proved ───────────────
// prepare_and_launch_update confined the path to the updates directory
// but never re-checked the bytes: any non-empty managed-name file --
// swapped, corrupted, or planted after (or instead of) a verified
// download -- was snapshotted for, marked as the rollback point and
// reported ready to install. The download now records the verified
// name+digest pair and launch refuses anything that does not still
// match it, before the backup or markers move.

#[test]
fn record_verified_apk_rejects_an_untrusted_name_or_digest() {
    let mut conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
    kasirmu_core::migrations::run(&mut conn).expect("apply migrations");

    conn.execute_batch("DROP TABLE settings;")
        .expect("drop settings table");
    let error = record_verified_apk(
        &conn,
        "kasirmu-0.0.42-android-arm64-v8a.apk",
        &"a".repeat(64),
    )
    .expect_err("a settings write failure must not record a verified download");
    assert!(
        error.to_string().contains("Record verified APK"),
        "the database failure must retain its context, got: {error}"
    );

    kasirmu_core::migrations::run(&mut conn).expect("restore settings schema");
    for (name, digest) in [
        ("other-app.apk", "a".repeat(64)),
        ("kasirmu-0.0.42.apk", "not-a-sha".to_string()),
    ] {
        let error = record_verified_apk(&conn, name, &digest)
            .expect_err("only a managed name and a hexadecimal digest may be recorded");
        assert!(
            error
                .to_string()
                .contains("Refusing to record an unverified APK"),
            "got: {error}"
        );
        assert!(
            verified_apk_record(&conn).is_none(),
            "a rejected record must not leave a launch voucher behind"
        );
    }
}

#[tokio::test]
async fn launch_refuses_an_apk_whose_bytes_no_longer_match_the_verified_digest() {
    let root = tempfile::tempdir().expect("temp dir");
    let updates = root.path().join("updates");
    std::fs::create_dir_all(&updates).expect("create updates dir");
    let name = "kasirmu-0.0.42-android-arm64-v8a.apk";
    let apk = updates.join(name);
    std::fs::write(&apk, b"verified apk bytes").expect("seed apk");
    let digest = sha256_file(&apk).await.expect("hash apk");

    let mut conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
    kasirmu_core::migrations::run(&mut conn).expect("apply migrations");

    // No verified download on record: a managed name alone is not proof.
    let error = require_verified_apk(&apk, verified_apk_record(&conn))
        .await
        .expect_err("an unrecorded apk must not launch");
    assert!(
        error.to_string().contains("download it again"),
        "got: {error}"
    );

    record_verified_apk(&conn, name, &digest).expect("record verified apk");
    require_verified_apk(&apk, verified_apk_record(&conn))
        .await
        .expect("the verified bytes launch");

    // A managed name whose file disappeared cannot be hashed and must refuse
    // through the same verification error, before any install work starts.
    std::fs::remove_file(&apk).expect("remove the vanished apk");
    let missing_error = require_verified_apk(&apk, verified_apk_record(&conn))
        .await
        .expect_err("a vanished verified APK must not launch");
    assert!(missing_error.to_string().contains("download it again"));

    // Restore the fixture, then test same-name corruption.
    std::fs::write(&apk, b"verified apk bytes").expect("restore apk");
    // Same name, different bytes (swap/corruption after verification).
    std::fs::write(&apk, b"swapped apk bytes!").expect("swap apk");
    require_verified_apk(&apk, verified_apk_record(&conn))
        .await
        .expect_err("swapped bytes must not launch");

    // A record naming a different download does not vouch for this one.
    std::fs::write(&apk, b"verified apk bytes").expect("restore apk");
    record_verified_apk(&conn, "kasirmu-0.0.43-android-arm64-v8a.apk", &digest)
        .expect("record other apk");
    require_verified_apk(&apk, verified_apk_record(&conn))
        .await
        .expect_err("another download's record must not launch this file");

    // A garbled record reads as no record, never as a pass.
    conn.execute(
        "UPDATE settings SET value = 'not-a-record' WHERE key = ?1",
        rusqlite::params![SETTING_VERIFIED_APK],
    )
    .expect("garble record");
    assert!(verified_apk_record(&conn).is_none());
}

#[test]
fn every_download_exit_records_and_launch_reverifies() {
    let src = include_str!("updater.rs");
    let live: Vec<&str> = src
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let records = live
        .iter()
        .filter(|line| line.contains("record_verified_apk(&conn"))
        .count();
    assert_eq!(
        records, 3,
        "all three verified download exits (already-verified, complete part, fresh) must record"
    );
    let launch = live
        .iter()
        .position(|line| line.contains("require_verified_apk(&path"))
        .expect("prepare_and_launch_update must re-verify the digest");
    let backup = live
        .iter()
        .position(|line| line.contains("let backup_dir"))
        .expect("backup dir line must exist");
    assert!(launch < backup, "re-verification must precede the backup");
}
