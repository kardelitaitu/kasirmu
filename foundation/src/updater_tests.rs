//! Tests for the pure update decision moved out of the tablet shell.
//!
//! The shell suite (`apps/mobile-tauri/src/commands/updater_tests.rs`) still
//! covers the same rules end to end through its wrapper, including the real
//! HTTPS-or-loopback trust predicate. These pin the foundation decision on
//! its own, with the trust verdict injected as a stub predicate.

use super::*;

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

fn https_only(url: &str) -> bool {
    url.starts_with("https://")
}

#[test]
fn version_comparison_is_strict_and_numeric() {
    assert!(is_version_newer("0.0.41", "0.0.42"));
    assert!(is_version_newer("0.0.9", "0.0.10"));
    assert!(is_version_newer("0.0.41", "v0.0.42"));
    assert!(!is_version_newer("0.0.41", "0.0.41"));
    assert!(!is_version_newer("0.0.41", "0.0.40"));
}

#[test]
fn below_min_supported_fails_open_on_unparseable_versions() {
    assert!(is_below_min_supported("0.0.39", Some("0.0.40")));
    assert!(!is_below_min_supported("0.0.40", Some("0.0.40")));
    assert!(!is_below_min_supported("0.0.39", None));
    assert!(!is_below_min_supported("0.0.39", Some("not-a-version")));
    assert!(!is_below_min_supported("dev-build", Some("0.0.40")));
}

#[test]
fn select_platform_asset_prefers_exact_abi_then_universal() {
    let mut platforms = HashMap::new();
    platforms.insert(
        "android-universal".to_string(),
        AndroidPlatformAsset {
            url: "https://example.com/universal.apk".to_string(),
            sha256: "b".repeat(64),
            size_bytes: 2048,
        },
    );
    let (key, _) = select_platform_asset(&platforms, "android-arm64-v8a").unwrap();
    assert_eq!(key, "android-universal");
    assert!(select_platform_asset(&HashMap::new(), "android-arm64-v8a").is_none());
}

#[test]
fn decide_update_offers_a_newer_trusted_asset() {
    let result = decide_update(
        manifest_at("0.0.42", Some("0.0.40"), Some("https://example.com/a.apk")),
        "0.0.39",
        "android-arm64-v8a",
        https_only,
    );
    assert!(result.update_available);
    assert!(result.below_min_supported);
    assert!(!result.release_without_asset);
    assert_eq!(
        result.download_url.as_deref(),
        Some("https://example.com/a.apk")
    );
}

#[test]
fn decide_update_refuses_an_asset_the_predicate_rejects() {
    let result = decide_update(
        manifest_at("0.0.42", None, Some("http://example.com/a.apk")),
        "0.0.41",
        "android-arm64-v8a",
        https_only,
    );
    assert!(!result.update_available);
    assert!(result.download_url.is_none());
    assert!(result.release_without_asset);
}

#[test]
fn decide_update_refuses_a_malformed_digest() {
    let mut manifest = manifest_at("0.0.42", None, Some("https://example.com/a.apk"));
    manifest
        .platforms
        .get_mut("android-arm64-v8a")
        .unwrap()
        .sha256 = "not-a-digest".to_string();
    let result = decide_update(manifest, "0.0.41", "android-arm64-v8a", https_only);
    assert!(!result.update_available);
    assert!(result.release_without_asset);
}

#[test]
fn sha256_hex_shape_is_exactly_64_hex_digits() {
    assert!(sha256_hex_is_well_formed(&"a".repeat(64)));
    assert!(sha256_hex_is_well_formed(&"0123456789abcdef".repeat(4)));
    assert!(!sha256_hex_is_well_formed(&"a".repeat(63)));
    assert!(!sha256_hex_is_well_formed(&"g".repeat(64)));
    assert!(!sha256_hex_is_well_formed(""));
}

#[test]
fn manifest_parses_with_optional_fields_absent() {
    let manifest: AndroidUpdateManifest = serde_json::from_str(
        r#"{"version":"0.0.42","platforms":{"android-arm64-v8a":{"url":"https://example.com/a.apk","sha256":"abc","size_bytes":1024}}}"#,
    )
    .unwrap();
    assert_eq!(manifest.version, "0.0.42");
    assert!(manifest.min_supported_version.is_none());
    assert_eq!(manifest.platforms["android-arm64-v8a"].size_bytes, 1024);
}

#[test]
fn content_range_parsing_reads_start_and_total() {
    assert_eq!(parse_content_range_total("bytes 100-199/500"), Some(500));
    assert_eq!(parse_content_range_start("bytes 100-199/500"), Some(100));
    assert_eq!(parse_content_range_total("bytes 100-199/*"), None);
    assert_eq!(parse_content_range_start("items 100-199/500"), None);
    assert_eq!(parse_content_range_total("garbage"), None);
}

#[test]
fn resume_must_continue_from_the_requested_offset() {
    assert!(resume_matches_requested_offset(
        Some("bytes 100-199/500"),
        100
    ));
    assert!(!resume_matches_requested_offset(
        Some("bytes 0-199/500"),
        100
    ));
    // Missing/malformed header stays lenient; the checksum still arbitrates.
    assert!(resume_matches_requested_offset(None, 100));
    assert!(resume_matches_requested_offset(Some("garbage"), 100));
}

#[test]
fn response_total_prefers_content_range_on_resume() {
    assert_eq!(
        response_total_bytes(true, 100, None, Some("bytes 100-199/500")),
        500
    );
    assert_eq!(response_total_bytes(true, 100, Some(400), None), 500);
    assert_eq!(response_total_bytes(false, 0, Some(500), None), 500);
    assert_eq!(response_total_bytes(false, 0, None, None), 0);
}

#[test]
fn download_bounds_only_bite_when_a_size_is_known() {
    assert!(download_ended_early(499, 500));
    assert!(!download_ended_early(500, 500));
    assert!(!download_ended_early(499, 0));
    assert!(download_exceeded_expected(499, 2, 500));
    assert!(!download_exceeded_expected(499, 1, 500));
    assert!(!download_exceeded_expected(u64::MAX, 1, 0));
    // Saturating add: a chunk crossing u64::MAX caps at the bound, not past it.
    assert!(!download_exceeded_expected(u64::MAX - 1, 2, u64::MAX));
}

#[test]
fn storage_requirements_saturate_instead_of_wrapping() {
    assert_eq!(required_storage_bytes(0), None);
    assert_eq!(
        required_storage_bytes(1024),
        Some(2048 + DOWNLOAD_STORAGE_HEADROOM_BYTES)
    );
    assert_eq!(required_storage_bytes(u64::MAX), Some(u64::MAX));
    assert_eq!(
        required_backup_storage_bytes(1024),
        1024 + PRE_UPDATE_BACKUP_HEADROOM_BYTES
    );
    assert_eq!(required_backup_storage_bytes(u64::MAX), u64::MAX);
}
