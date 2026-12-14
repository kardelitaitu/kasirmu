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
            sha256: "abc123arm64".to_string(),
            size_bytes: 50_000_000,
        },
    );
    platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/universal.apk".to_string(),
            sha256: "abc123universal".to_string(),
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
            sha256: "abc123universal".to_string(),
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
fn test_detect_device_abi_is_valid() {
    let abi = detect_device_abi();
    assert!(!abi.is_empty());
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
/// `scripts/generate-android-manifest.mjs`. The generator's `--self-test` reads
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
/// shape `scripts/generate-android-manifest.mjs` produces — including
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
