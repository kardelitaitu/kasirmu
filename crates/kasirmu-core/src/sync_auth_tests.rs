//! Test suite for `sync_auth.rs` — cloud sync authentication surface.
//!
//! Focus areas:
//! - URL derivation logic
//! - Response parsing for token, plan, and registration results
//! - Health probe classification
//! - Settings persistence for API keys and URLs
//!
//! Note: Functions behind `#[cfg(feature = "sync-http")]` cannot be
//! directly tested without the feature flag. This module tests the
//! synchronous helpers and the non-feature-gated stubs.
//!
//! Environment variable tests are avoided to prevent unsafe code in tests.

use super::*;
use crate::migrations;
use crate::settings::Settings;

// ── URL Derivation ───────────────────────────────────────────────────

#[test]
fn should_derive_sync_url_returns_true_for_none() {
    assert!(should_derive_sync_url(None));
}

#[test]
fn should_derive_sync_url_returns_true_for_empty_string() {
    assert!(should_derive_sync_url(Some("")));
}

#[test]
fn should_derive_sync_url_returns_true_for_whitespace() {
    assert!(should_derive_sync_url(Some("   ")));
}

#[test]
fn should_derive_sync_url_returns_false_for_valid_url() {
    assert!(!should_derive_sync_url(Some("https://sync.kasir.mu")));
}

// ── Response Type Serialization ──────────────────────────────────────

#[test]
fn token_result_serialization() {
    let result = TokenResult {
        ok: true,
        token: Some("test-token".to_string()),
        status: "ok".to_string(),
        expires_at: Some("2026-12-24T10:00:00Z".to_string()),
    };
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"ok\":true"));
    assert!(json.contains("\"token\":\"test-token\""));
    assert!(json.contains("\"status\":\"ok\""));
    assert!(json.contains("\"expiresAt\":\"2026-12-24T10:00:00Z\""));
}

#[test]
fn token_result_failed_serialization() {
    let result = TokenResult {
        ok: false,
        token: None,
        status: "Failed to build HTTP client: error".to_string(),
        expires_at: None,
    };
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"ok\":false"));
    assert!(json.contains("\"token\":null"));
}

#[test]
fn tenant_plan_result_serialization() {
    let result = TenantPlanResult {
        ok: true,
        plan: Some("pro".to_string()),
        status: "ok".to_string(),
    };
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"ok\":true"));
    assert!(json.contains("\"plan\":\"pro\""));
}

#[test]
fn tenant_plan_result_failed_serialization() {
    let result = TenantPlanResult {
        ok: false,
        plan: None,
        status: "Server returned 404".to_string(),
    };
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"ok\":false"));
    assert!(json.contains("\"plan\":null"));
}

#[test]
fn terminal_registration_result_serialization() {
    let result = TerminalRegistrationResult {
        ok: true,
        terminal_id: Some("terminal-123".to_string()),
        device_secret: Some("secret-key".to_string()),
        status: "registered".to_string(),
    };
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"ok\":true"));
    assert!(json.contains("\"terminalId\":\"terminal-123\""));
    assert!(json.contains("\"deviceSecret\":\"secret-key\""));
}

#[test]
fn terminal_registration_result_failed_serialization() {
    let result = TerminalRegistrationResult {
        ok: false,
        terminal_id: None,
        device_secret: None,
        status: "Server returned 400".to_string(),
    };
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"ok\":false"));
    assert!(json.contains("\"terminalId\":null"));
    assert!(json.contains("\"deviceSecret\":null"));
}

// ── SyncAuthHealth ──────────────────────────────────────────────────

#[test]
fn sync_auth_health_serialization() {
    // Test all variants can be serialized
    // Note: SyncAuthHealth has Serialize but not Deserialize derive,
    // so we only test serialization
    assert_eq!(
        serde_json::to_string(&SyncAuthHealth::Unauthenticated).unwrap(),
        "\"unauthenticated\""
    );
    assert_eq!(
        serde_json::to_string(&SyncAuthHealth::Authorized).unwrap(),
        "\"authorized\""
    );
    assert_eq!(
        serde_json::to_string(&SyncAuthHealth::Rejected).unwrap(),
        "\"rejected\""
    );
    assert_eq!(
        serde_json::to_string(&SyncAuthHealth::Unknown).unwrap(),
        "\"unknown\""
    );
}

// ── persist_refreshed_api_key ──────────────────────────────────────

#[test]
fn persist_refreshed_api_key_writes_to_settings() {
    let conn = migrations::fresh_db();
    let api_key = "test-api-key-12345";

    let result = persist_refreshed_api_key(&conn, api_key);
    assert!(result.is_ok());

    // Verify it was written by reading it back
    let stored = Settings::get_sync_api_key(&conn).unwrap();
    assert_eq!(stored, Some(api_key.to_string()));
}

#[test]
fn persist_refreshed_api_key_overwrites_existing() {
    let conn = migrations::fresh_db();

    // Set initial key
    persist_refreshed_api_key(&conn, "old-key").unwrap();

    // Overwrite with new key
    let new_key = "new-api-key-67890";
    persist_refreshed_api_key(&conn, new_key).unwrap();

    // Verify it was overwritten
    let stored = Settings::get_sync_api_key(&conn).unwrap();
    assert_eq!(stored, Some(new_key.to_string()));
}

/// A garbled refreshed key (blank, or whitespace/control-bearing) is
/// not a usable credential: no later cycle can present it, and a
/// blank value would let a retry ride unauthenticated. Persisting
/// one must refuse by name and leave the stored key untouched,
/// exactly as the platform-sync refresh door already does.
#[test]
fn persist_refreshed_api_key_refuses_a_garbled_key_and_keeps_the_stored_one() {
    let conn = migrations::fresh_db();
    persist_refreshed_api_key(&conn, "stored-key").unwrap();

    for garbled in [
        "",
        "   ",
        "fresh key",
        "fresh\tkey",
        " fresh-key",
        "fresh-key\n",
        "fresh\u{7}key",
    ] {
        let err = persist_refreshed_api_key(&conn, garbled)
            .expect_err("a garbled refreshed key must be refused");
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "sync_api_key",
                    ..
                }
            ),
            "refusal must name sync_api_key for {garbled:?}: {err:?}"
        );
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap().as_deref(),
            Some("stored-key"),
            "a garbled refreshed key {garbled:?} must not overwrite the stored key"
        );
    }
}

/// A mint that answers 200 with a garbled token value has not minted
/// a usable credential: `request_refresh_token` must report no fresh
/// key (so the bridge neither persists it nor retries on it), while
/// a well-formed minted token still comes back.
#[cfg(feature = "sync-http")]
#[tokio::test]
async fn request_refresh_token_refuses_a_garbled_minted_token() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    for minted in ["", "   ", "fresh key", "fresh\tkey", " fresh-key"] {
        let body = serde_json::json!({ "token": { "token": minted } }).to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 8192];
            let _ = stream.read(&mut buffer).unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let result = request_refresh_token(
            &format!("http://127.0.0.1:{port}"),
            Some(("term-1", "term-secret")),
        )
        .await;
        server.join().unwrap();
        assert_eq!(
            result, None,
            "a garbled minted token {minted:?} must not be handed back as a fresh key"
        );
    }

    let body = serde_json::json!({ "token": { "token": "fresh-key" } }).to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let _ = stream.read(&mut buffer).unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    });
    let result = request_refresh_token(
        &format!("http://127.0.0.1:{port}"),
        Some(("term-1", "term-secret")),
    )
    .await;
    server.join().unwrap();
    assert_eq!(result.as_deref(), Some("fresh-key"));
}

// ── request_refresh_token ──────────────────────────────────────────

#[tokio::test]
async fn request_refresh_token_with_no_credentials() {
    // When no credentials are provided, should return None
    let result = request_refresh_token("https://sync.kasir.mu", None).await;
    assert_eq!(result, None);
}

// ── URL Trimming ────────────────────────────────────────────────────

#[test]
fn url_trimming_helper() {
    // The functions use trim_end_matches('/') internally
    assert_eq!(
        "https://sync.kasir.mu/".trim_end_matches('/'),
        "https://sync.kasir.mu"
    );
    assert_eq!(
        "https://sync.kasir.mu".trim_end_matches('/'),
        "https://sync.kasir.mu"
    );
    assert_eq!(
        "https://sync.kasir.mu///".trim_end_matches('/'),
        "https://sync.kasir.mu"
    );
}

// ── derive_sync_url_if_unset ────────────────────────────────────────

#[test]
fn derive_sync_url_if_unset_writes_when_unset() {
    let conn = migrations::fresh_db();
    let origin = "https://app.kasir.mu";

    // Initially no URL is set
    let initial = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(initial, None);

    // Should write and return true
    let result = derive_sync_url_if_unset(&conn, origin).unwrap();
    assert!(result);

    // Verify it was written
    let stored = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(stored, Some(origin.to_string()));
}

#[test]
fn derive_sync_url_if_unset_no_op_when_already_set() {
    let conn = migrations::fresh_db();

    // Set a URL first
    Settings::set_sync_server_url(&conn, "https://existing.kasir.mu").unwrap();

    // Should not write and return false
    let result = derive_sync_url_if_unset(&conn, "https://app.kasir.mu").unwrap();
    assert!(!result);

    // Verify it was NOT overwritten
    let stored = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(stored, Some("https://existing.kasir.mu".to_string()));
}

#[test]
fn derive_sync_url_if_unset_trims_origin() {
    let conn = migrations::fresh_db();
    let origin = "  https://app.kasir.mu  ";

    derive_sync_url_if_unset(&conn, origin).unwrap();

    let stored = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(stored, Some("https://app.kasir.mu".to_string()));
}

#[test]
fn derive_sync_url_if_unset_rejects_empty_origin() {
    let conn = migrations::fresh_db();

    let result = derive_sync_url_if_unset(&conn, "").unwrap();
    assert!(!result);

    let stored = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(stored, None);
}

#[test]
fn derive_sync_url_if_unset_rejects_whitespace_origin() {
    let conn = migrations::fresh_db();

    let result = derive_sync_url_if_unset(&conn, "   ").unwrap();
    assert!(!result);

    let stored = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(stored, None);
}

// ── Idempotency ─────────────────────────────────────────────────────

#[test]
fn derive_sync_url_if_unset_is_idempotent() {
    let conn = migrations::fresh_db();
    let origin = "https://app.kasir.mu";

    // First call writes
    let first = derive_sync_url_if_unset(&conn, origin).unwrap();
    assert!(first);

    // Second call with same origin does not write
    let second = derive_sync_url_if_unset(&conn, origin).unwrap();
    assert!(!second);

    // URL is still set
    let stored = Settings::get_sync_server_url(&conn).unwrap();
    assert_eq!(stored, Some(origin.to_string()));
}

// ── probe_sync_auth stub behavior ────────────────────────────────────

#[tokio::test]
async fn probe_sync_auth_with_no_key() {
    // When no API key is provided, should return Unauthenticated
    let result = probe_sync_auth("https://sync.kasir.mu", None).await;
    assert_eq!(result, SyncAuthHealth::Unauthenticated);
}

#[tokio::test]
async fn probe_sync_auth_with_empty_key() {
    // When API key is empty string, should return Unauthenticated
    let result = probe_sync_auth("https://sync.kasir.mu", Some("")).await;
    assert_eq!(result, SyncAuthHealth::Unauthenticated);
}

// ── probe_sync_connection stub behavior ───────────────────────────────

#[tokio::test]
async fn probe_sync_connection_with_no_key() {
    // When no API key, auth should be None
    let result = probe_sync_connection("https://sync.kasir.mu", None).await;
    assert!(result.auth.is_none());
}

#[tokio::test]
async fn probe_sync_connection_with_empty_key() {
    // When empty key, auth should be None
    let result = probe_sync_connection("https://sync.kasir.mu", Some("")).await;
    assert!(result.auth.is_none());
}

// ── Bounded response bodies (parser hardening) ──────────────────────

/// A token response past the small-response cap (1 MiB) must fail the
/// mint, not buffer unboundedly: a JWT is a few hundred bytes.
#[cfg(feature = "sync-http")]
#[tokio::test]
async fn oversized_token_response_is_refused() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let token = "t".repeat(1024 * 1024 + 100);
    let body = format!(r#"{{"token":{{"token":"{token}"}}}}"#);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let _ = stream.read(&mut buffer).unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    });
    let result = request_token(&format!("http://127.0.0.1:{port}"), None).await;
    server.join().unwrap();
    assert!(
        !result.ok,
        "oversized token body must not mint: {}",
        result.status
    );
    assert!(result.token.is_none());
}
