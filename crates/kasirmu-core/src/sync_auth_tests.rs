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

// ── Garbled 200 payloads at the remaining auth doors ─────────────────
//
// `request_refresh_token`/`persist_refreshed_api_key` already refuse a
// blank or whitespace/control-bearing minted key. The doors below fed
// the same stored settings without that gate: the bridge stores
// `request_token_client_credentials`' token straight into
// `sync_api_key` when `ok`, persists a registration's device secret as
// the pairing (re-registration ROTATES the secret server-side, so a
// garbled reply bricks the pairing), and renders `fetch_tenant_plan`'s
// plan verbatim. A 200 carrying a garbled payload is not a success at
// any of them.

/// One-shot HTTP server: answers each queued `(status_line, body)` in
/// order and returns the base URL plus a handle yielding the raw
/// requests it received.
#[cfg(feature = "sync-http")]
fn scripted_server(
    responses: Vec<(&'static str, String)>,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for (status_line, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 8192];
            let read = stream.read(&mut buffer).unwrap();
            requests.push(String::from_utf8_lossy(&buffer[..read]).into_owned());
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
        requests
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn mint_doors_refuse_a_garbled_token_in_a_200() {
    for garbled in ["", "   ", "fresh key", "fresh\tkey", " fresh-key"] {
        let body = serde_json::json!({ "token": { "token": garbled } }).to_string();

        let (url, server) = scripted_server(vec![("200 OK", body.clone())]);
        let result = request_token(&url, Some("admin-key")).await;
        server.join().unwrap();
        assert!(
            !result.ok && result.token.is_none(),
            "request_token must not report a garbled minted token {garbled:?} as obtained: {}",
            result.status
        );

        let (url, server) = scripted_server(vec![("200 OK", body)]);
        let result = request_token_client_credentials(&url, "term-1", "term-secret").await;
        server.join().unwrap();
        assert!(
            !result.ok && result.token.is_none(),
            "client-credentials mint must not report a garbled token {garbled:?} as obtained: {}",
            result.status
        );
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn mint_doors_report_a_well_formed_token_and_send_their_credentials() {
    let body = serde_json::json!({
        "token": { "token": "fresh-key", "expires_at": "2027-01-01T00:00:00Z" }
    })
    .to_string();
    let (url, server) = scripted_server(vec![("200 OK", body.clone())]);
    let result = request_token(&url, Some("admin-key")).await;
    let requests = server.join().unwrap();
    assert!(
        result.ok,
        "well-formed mint must succeed: {}",
        result.status
    );
    assert_eq!(result.token.as_deref(), Some("fresh-key"));
    assert_eq!(result.expires_at.as_deref(), Some("2027-01-01T00:00:00Z"));
    assert!(
        requests[0]
            .to_ascii_lowercase()
            .contains("x-admin-key: admin-key"),
        "admin key must ride as X-Admin-Key: {}",
        requests[0]
    );
    // ADR-87 D9 Stage A: a scopeless mint now defaults to the
    // dashboard preset, so this operator sync credential must opt
    // into legacy explicitly or image push / topology / memo sync
    // lose their write reach on the unpaired fallback.
    assert!(
        requests[0].contains("\"full_access\":true"),
        "unpaired sync mint must carry full_access:true: {}",
        requests[0]
    );

    let (url, server) = scripted_server(vec![("200 OK", body)]);
    let result = request_token_client_credentials(&url, "term-1", "term-secret").await;
    let requests = server.join().unwrap();
    assert!(
        result.ok,
        "well-formed mint must succeed: {}",
        result.status
    );
    assert_eq!(result.token.as_deref(), Some("fresh-key"));
    assert!(
        requests[0].contains("\"client_id\":\"term-1\"")
            && requests[0].contains("\"client_secret\":\"term-secret\""),
        "client credentials must ride in the mint body: {}",
        requests[0]
    );

    // A refused mint surfaces the server status, never a token.
    let (url, server) = scripted_server(vec![(
        "401 Unauthorized",
        r#"{"error":"invalid_admin_key"}"#.to_string(),
    )]);
    let result = request_token(&url, None).await;
    server.join().unwrap();
    assert!(!result.ok && result.token.is_none());
    assert!(
        result.status.contains("401"),
        "refusal must name the server status: {}",
        result.status
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn register_terminal_refuses_garbled_credentials_in_a_200() {
    for (terminal_id, device_secret) in [
        ("", "device-secret"),
        ("   ", "device-secret"),
        ("term 1", "device-secret"),
        ("term-1", ""),
        ("term-1", "   "),
        ("term-1", "device secret"),
        ("term-1", "device-secret\n"),
    ] {
        let body = serde_json::json!({
            "terminal_id": terminal_id,
            "device_secret": device_secret,
        })
        .to_string();
        let (url, server) = scripted_server(vec![("200 OK", body)]);
        let result = register_terminal(&url, Some("admin-key"), "term-1", "till").await;
        server.join().unwrap();
        assert!(
            !result.ok && result.terminal_id.is_none() && result.device_secret.is_none(),
            "garbled registration ({terminal_id:?}, {device_secret:?}) must not be \
             reported as a pairing: {}",
            result.status
        );
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn register_terminal_reports_well_formed_credentials_and_refusals() {
    let body = serde_json::json!({
        "terminal_id": "term-1",
        "device_secret": "device-secret",
    })
    .to_string();
    let (url, server) = scripted_server(vec![("200 OK", body)]);
    let result = register_terminal(&url, Some("admin-key"), "term-1", "till").await;
    let requests = server.join().unwrap();
    assert!(
        result.ok,
        "well-formed registration must succeed: {}",
        result.status
    );
    assert_eq!(result.terminal_id.as_deref(), Some("term-1"));
    assert_eq!(result.device_secret.as_deref(), Some("device-secret"));
    assert!(
        requests[0]
            .to_ascii_lowercase()
            .contains("x-admin-key: admin-key"),
        "admin key must ride as X-Admin-Key: {}",
        requests[0]
    );

    let (url, server) = scripted_server(vec![(
        "403 Forbidden",
        r#"{"error":"admin_key_required"}"#.to_string(),
    )]);
    let result = register_terminal(&url, None, "term-1", "till").await;
    server.join().unwrap();
    assert!(!result.ok && result.device_secret.is_none());
    assert!(
        result.status.contains("403"),
        "refusal must name the server status: {}",
        result.status
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn fetch_tenant_plan_refuses_a_plan_outside_the_published_enum() {
    // The API spec publishes exactly `free` | `pro`. Anything else in a
    // 200 is a garbled answer, not a plan the UI may render or gate on.
    for garbled in ["", "   ", "enterprise", "PRO", " pro", "pro "] {
        let body = serde_json::json!({ "plan": garbled }).to_string();
        let (url, server) = scripted_server(vec![("200 OK", body)]);
        let result = fetch_tenant_plan(&url, "stored-key").await;
        server.join().unwrap();
        assert!(
            !result.ok && result.plan.is_none(),
            "plan {garbled:?} is outside the published enum and must not be reported: {}",
            result.status
        );
    }

    for plan in ["free", "pro"] {
        let body = serde_json::json!({ "plan": plan }).to_string();
        let (url, server) = scripted_server(vec![("200 OK", body)]);
        let result = fetch_tenant_plan(&url, "stored-key").await;
        let requests = server.join().unwrap();
        assert!(
            result.ok,
            "published plan {plan:?} must read: {}",
            result.status
        );
        assert_eq!(result.plan.as_deref(), Some(plan));
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer stored-key"),
            "plan read must carry the stored key as bearer: {}",
            requests[0]
        );
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn probe_sync_auth_classifies_refusal_unreachable_and_authorized() {
    // 401/403: the credential was refused.
    for status_line in ["401 Unauthorized", "403 Forbidden"] {
        let (url, server) = scripted_server(vec![(status_line, "{}".to_string())]);
        let result = probe_sync_auth(&url, Some("stored-key")).await;
        server.join().unwrap();
        assert_eq!(
            result,
            SyncAuthHealth::Rejected,
            "{status_line} must classify as Rejected"
        );
    }

    // A server error proves nothing about the credential.
    let (url, server) = scripted_server(vec![("500 Internal Server Error", "{}".to_string())]);
    let result = probe_sync_auth(&url, Some("stored-key")).await;
    server.join().unwrap();
    assert_eq!(result, SyncAuthHealth::Unknown);

    // A published plan in a 200 proves the credential was accepted.
    let (url, server) = scripted_server(vec![(
        "200 OK",
        serde_json::json!({ "plan": "pro" }).to_string(),
    )]);
    let result = probe_sync_auth(&url, Some("stored-key")).await;
    server.join().unwrap();
    assert_eq!(result, SyncAuthHealth::Authorized);

    // A whitespace-only stored key is no credential at all — the same
    // verdict as an absent key, without asking the server.
    let result = probe_sync_auth("http://127.0.0.1:1", Some("   ")).await;
    assert_eq!(result, SyncAuthHealth::Unauthenticated);

    // A transport failure whose URL merely contains the digits 401 is
    // not a refusal: nothing answered, so nothing refused the key.
    let result = probe_sync_auth("http://127.0.0.1:1/401", Some("stored-key")).await;
    assert_eq!(result, SyncAuthHealth::Unknown);

    // The composed probe likewise treats a whitespace-only key as no
    // credential to ask about, not as a rejected one.
    let result = probe_sync_connection("http://127.0.0.1:1", Some("   ")).await;
    assert!(result.auth.is_none());
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn ping_and_probe_connection_report_reachability_and_auth_separately() {
    let (url, server) = scripted_server(vec![("200 OK", "{}".to_string())]);
    let result = ping_server(&url).await;
    server.join().unwrap();
    assert!(result.ok && result.latency_ms.is_some() && result.auth.is_none());

    let (url, server) = scripted_server(vec![("503 Service Unavailable", "{}".to_string())]);
    let result = ping_server(&url).await;
    server.join().unwrap();
    assert!(!result.ok && result.status.contains("503"));

    // Reachable AND authorized: both halves present, neither dressed
    // as the other.
    let (url, server) = scripted_server(vec![
        ("200 OK", "{}".to_string()),
        ("200 OK", serde_json::json!({ "plan": "free" }).to_string()),
    ]);
    let result = probe_sync_connection(&url, Some("stored-key")).await;
    server.join().unwrap();
    assert!(
        result.ok,
        "ping half must report reachable: {}",
        result.status
    );
    assert_eq!(result.auth, Some(SyncAuthHealth::Authorized));
}

/// A 307 from the configured origin must not re-aim the token mint —
/// `X-Admin-Key` header and JSON body included — at a second origin.
/// reqwest follows redirects by default and strips only its known
/// sensitive headers cross-host; a custom admin-key header and the
/// 307-preserved body would otherwise reach whatever origin the
/// first server (or a cleartext downgrade in front of it) names.
#[cfg(feature = "sync-http")]
#[tokio::test]
async fn request_token_does_not_follow_redirect_to_second_origin() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    // Second origin: captures anything that reaches it, answering a
    // valid token payload so a followed redirect would read as success.
    let second = TcpListener::bind("127.0.0.1:0").unwrap();
    let second_port = second.local_addr().unwrap().port();
    second.set_nonblocking(true).unwrap();
    let second_server = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match second.accept() {
                Ok((mut stream, _)) => {
                    let mut buffer = [0_u8; 8192];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    let body = r#"{"token":{"token":"redirected-token"}}"#;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                    return Some(String::from_utf8_lossy(&buffer[..read]).into_owned());
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if std::time::Instant::now() >= deadline {
                        return None;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
    });

    // First origin: captures the mint request, answers 307 to origin two.
    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let first_port = first.local_addr().unwrap().port();
    let first_server = std::thread::spawn(move || {
        let (mut stream, _) = first.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let read = stream.read(&mut buffer).unwrap_or(0);
        let response = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{second_port}/api/v1/tokens\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(response.as_bytes());
        String::from_utf8_lossy(&buffer[..read]).into_owned()
    });

    let result = request_token(
        &format!("http://127.0.0.1:{first_port}"),
        Some("admin-key-for-redirect-test"),
    )
    .await;
    let first_request = first_server.join().unwrap();
    let second_request = second_server.join().unwrap();

    assert!(
        first_request.contains("admin-key-for-redirect-test"),
        "the mint must carry the admin key to the configured origin: {first_request:?}"
    );
    assert!(
        first_request.contains("pos-terminal"),
        "the mint must carry its body to the configured origin: {first_request:?}"
    );
    assert!(
        !result.ok,
        "a redirect answer is not a minted token: {result:?}"
    );
    assert!(
        result.status.contains("307"),
        "the refusal must surface the redirect status: {result:?}"
    );
    assert_eq!(
        second_request, None,
        "the second origin must receive neither X-Admin-Key nor body"
    );
}
