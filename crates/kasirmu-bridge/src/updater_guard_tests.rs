//! Unit tests for the shared self-update trust boundary.
//!
//! Moved from the tablet shell's updater tests when the guards were
//! extracted into the bridge; the shell keeps the decide-update refusals
//! and the source pins that prove its commands call these guards before
//! any network or filesystem work.

use super::*;

#[test]
fn update_urls_must_be_https_outside_loopback() {
    for trusted in [
        "https://github.com/kardelitaitu/kasirmu/releases/download/v1/a.apk",
        "https://example.com/a.apk?token=abc",
        "http://127.0.0.1:8080/a.apk",
        "http://localhost:8080/latest-android.json",
        "http://[::1]:8080/a.apk",
    ] {
        assert!(update_url_is_trusted(trusted), "{trusted} must be trusted");
        assert!(validate_update_url(trusted, "APK download").is_ok());
    }
    for refused in [
        "http://example.com/a.apk",
        "http://192.168.1.10/a.apk",
        "ftp://example.com/a.apk",
        "file:///data/local/tmp/a.apk",
        "https://user:pass@example.com/a.apk",
        "https://example.com/a.apk ",
        " https://example.com/a.apk",
        "",
        "not a url",
        "//example.com/a.apk",
    ] {
        assert!(
            !update_url_is_trusted(refused),
            "{refused:?} must be refused"
        );
        match validate_update_url(refused, "APK download") {
            Err(BridgeError::Invalid(message)) => assert_eq!(
                message,
                "Refusing APK download URL that is not HTTPS (loopback HTTP excepted)"
            ),
            other => panic!("expected Invalid for {refused:?}, got {other:?}"),
        }
    }
    let oversized = format!("https://example.com/{}.apk", "a".repeat(MAX_UPDATE_URL_LEN));
    assert!(
        !update_url_is_trusted(&oversized),
        "oversized URL must be refused"
    );
}

#[test]
fn expected_digest_must_be_sha256_hex() {
    assert!(sha256_hex_is_well_formed(&"a".repeat(64)));
    assert!(validate_expected_sha256(&"a".repeat(64)).is_ok());
    assert!(validate_expected_sha256(&"0123456789ABCDEF".repeat(4)).is_ok());
    for refused in [
        "",
        "abc",
        &"a".repeat(63),
        &"a".repeat(65),
        &"g".repeat(64),
        &"a".repeat(64).replace('a', " "),
    ] {
        assert!(!sha256_hex_is_well_formed(refused));
        match validate_expected_sha256(refused) {
            Err(BridgeError::Invalid(message)) => assert_eq!(
                message,
                "Refusing APK download without a SHA-256 hex digest"
            ),
            other => panic!("expected Invalid for digest {refused:?}, got {other:?}"),
        }
    }
}

#[test]
fn a_chunk_crossing_the_expected_size_refuses_the_download() {
    // Exactly at the bound is the finished APK; one byte past it is not.
    assert!(!download_exceeded_expected(900, 100, 1000));
    assert!(download_exceeded_expected(900, 101, 1000));
    assert!(download_exceeded_expected(1000, 1, 1000));
    assert!(!download_exceeded_expected(1000, 0, 1000));
    // A partial already longer than the APK is poisoned before any request.
    assert!(download_exceeded_expected(1001, 0, 1000));
    // No stated size: no bound to enforce, checksum stays the arbiter.
    assert!(!download_exceeded_expected(u64::MAX - 1, 100, 0));
    // Saturating, never wrapping back under the bound.
    assert!(download_exceeded_expected(u64::MAX - 1, 100, 1000));
}
