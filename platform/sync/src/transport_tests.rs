//! Unit tests for the sync transport (`transport.rs`): wire DTO serde
//! round-trips (push outcomes, pull request/response), RUST-05
//! fail-closed `try_new` construction, health-check timeout, 401
//! classification (P1/P4 token_expired vs invalid_token), 403
//! plan_required terminal, ADR #11 server_migrated redirect parsing,
//! 410 anchor-expiry mapping, and the snapshot user wire format pin
//! (ADR #35 D6). Extracted from the inline `mod tests` in `transport.rs`
//! (F-018).

use super::*;

// ADR #35 D6 / spec 0049 residency: the sync wire format for users
// carries only the operational fields — profile columns (national id,
// monthly pay, tax id, emergency contact, etc.) must never travel over
// the sync channel. Adding one here breaks the pin deliberately.
#[test]
fn snapshot_user_wire_format_has_no_profile_fields() {
    let user = SnapshotUser {
        id: "u-1".into(),
        username: "alice".into(),
        display_name: "Alice".into(),
        role_id: "role-staff".into(),
        is_active: true,
        created_at: Some("2026-01-01T00:00:00Z".into()),
        updated_at: Some("2026-01-01T00:00:00Z".into()),
    };
    let json = serde_json::to_value(&user).unwrap();
    let obj = json.as_object().expect("snapshot user is a JSON object");
    let keys: Vec<&String> = obj.keys().collect();
    for banned in [
        "national_id",
        "national_id_hash",
        "monthly_take_home_minor",
        "tax_id",
        "email",
        "phone",
        "date_of_birth",
        "emergency_contact_name",
        "emergency_contact_phone",
        "notes",
        "address",
        "hire_date",
    ] {
        assert!(
            !keys.contains(&&banned.to_string()),
            "sensitive/profile field {banned} must never sync"
        );
    }
}

#[test]
fn transport_construction() {
    let transport = SyncTransport::new("http://localhost:3099", None);
    assert_eq!(transport.base_url, "http://localhost:3099");
}

#[test]
fn transport_strips_trailing_slash() {
    let transport = SyncTransport::new("http://localhost:3099/", None);
    assert_eq!(transport.base_url, "http://localhost:3099");
}

/// A stored URL with surrounding whitespace (pasted, or saved before the
/// storage boundary started trimming) used to reach `format!("{base}/api/...")`
/// untouched: every request then failed to parse, so the daemon retried a
/// malformed host forever while the Settings screen called it configured.
#[test]
fn transport_trims_surrounding_whitespace() {
    let transport = SyncTransport::new("  http://localhost:3099  ", None);
    assert_eq!(transport.base_url, "http://localhost:3099");
    assert_eq!(
        format!("{}/api/sync/push", transport.base_url),
        "http://localhost:3099/api/sync/push"
    );
}

#[test]
fn transport_with_api_key() {
    let transport = SyncTransport::new("http://localhost:3099", Some("sk-test"));
    assert_eq!(transport.base_url, "http://localhost:3099");
}

// ── parse_server_migrated (ADR #11) ─────────────────────────────

#[test]
fn parse_server_migrated_detects_redirect() {
    let body = r#"{"error":"server_migrated","new_url":"https://new.example.com"}"#;
    assert_eq!(
        super::parse_server_migrated(body),
        Some("https://new.example.com".into())
    );
}

#[test]
fn parse_server_migrated_ignores_other_errors() {
    assert_eq!(super::parse_server_migrated(r#"{"error":"timeout"}"#), None);
    assert_eq!(super::parse_server_migrated(r#"{"status":"ok"}"#), None);
    assert_eq!(super::parse_server_migrated("not json"), None);
}

/// ADR #11: a redirect naming no server is not a redirect. Blank (or
/// whitespace) `new_url` must not parse, or the caller persists "" as the sync
/// server and the daemon silently stops syncing forever.
#[test]
fn parse_server_migrated_rejects_a_blank_new_url() {
    assert_eq!(
        super::parse_server_migrated(r#"{"error":"server_migrated","new_url":""}"#),
        None
    );
    assert_eq!(
        super::parse_server_migrated(r#"{"error":"server_migrated","new_url":"   "}"#),
        None
    );
}

#[test]
fn parse_server_migrated_requires_new_url() {
    // Missing new_url field — should return None.
    assert_eq!(
        super::parse_server_migrated(r#"{"error":"server_migrated"}"#),
        None
    );
}

#[test]
fn parse_server_migrated_empty_string() {
    assert_eq!(super::parse_server_migrated(""), None);
}

#[test]
fn parse_server_migrated_null_new_url() {
    // new_url is present but null — should return None.
    assert_eq!(
        super::parse_server_migrated(r#"{"error":"server_migrated","new_url":null}"#),
        None
    );
}

#[test]
fn parse_server_migrated_extra_fields_ok() {
    // Extra fields should not interfere with detection.
    let body = r#"{"error":"server_migrated","new_url":"https://x.com","extra":true}"#;
    assert_eq!(
        super::parse_server_migrated(body),
        Some("https://x.com".into())
    );
}

// ── PushOutcome serde + Debug ────────────────────────────────────

#[test]
fn push_outcome_accepted_debug() {
    let outcome = PushOutcome::Accepted;
    let debug = format!("{outcome:?}");
    assert!(debug.contains("Accepted"));
}

#[test]
fn push_outcome_accepted_json() {
    let json = serde_json::to_value(PushOutcome::Accepted).unwrap();
    assert_eq!(json["outcome"], "accepted");
}

#[test]
fn push_outcome_rejected_debug_and_json() {
    let outcome = PushOutcome::Rejected {
        reason: "duplicate id".into(),
    };
    let debug = format!("{outcome:?}");
    assert!(debug.contains("Rejected"));
    assert!(debug.contains("duplicate id"));

    let json = serde_json::to_value(&outcome).unwrap();
    assert_eq!(json["outcome"], "rejected");
    assert_eq!(json["reason"], "duplicate id");
}

#[test]
fn push_outcome_conflict_roundtrip() {
    let item = OfflineQueueItem::new("void_sale", "{}");
    let outcome = PushOutcome::Conflict(item.clone());
    let json = serde_json::to_string(&outcome).unwrap();
    let rt: PushOutcome = serde_json::from_str(&json).unwrap();
    match rt {
        PushOutcome::Conflict(rt_item) => {
            assert_eq!(rt_item.id, item.id);
            assert_eq!(rt_item.action, item.action);
        }
        _ => panic!("expected Conflict variant"),
    }
}

#[test]
fn push_outcome_all_variants_serde_roundtrip() {
    let outcomes = vec![
        PushOutcome::Accepted,
        PushOutcome::Rejected {
            reason: "test".into(),
        },
        PushOutcome::Conflict(OfflineQueueItem::new("void", "{}")),
    ];
    for outcome in &outcomes {
        let json = serde_json::to_string(outcome).unwrap();
        let rt: PushOutcome = serde_json::from_str(&json).unwrap();
        let rt_json = serde_json::to_string(&rt).unwrap();
        assert_eq!(json, rt_json);
    }
}

/// Wire-shape pin for the push-outcome contract (spec 0047 §3, guard 5).
///
/// PushOutcome is an INTERNALLY tagged enum —
/// `#[serde(tag = "outcome", rename_all = "snake_case")]` — so every variant
/// travels as a JSON object carrying the discriminator, and the Conflict
/// newtype payload (a whole OfflineQueueItem) is serde-flattened next to that
/// tag instead of nested under a "Conflict" key.
///
/// This is the shape the published OpenAPI document must describe. The
/// cloud-server side asserts the document against serde_json::to_value of
/// these same variants
/// (openapi_tests.rs::push_outcome_documented_schema_matches_serde_wire_shape),
/// so a tag change here fails a test on both sides of the wire instead of
/// quietly rotting the contract. The println! lines surface under --nocapture
/// and print the wire truth for a human auditing the document.
#[test]
fn push_outcome_serialises_as_internally_tagged_flat_object() {
    let accepted = serde_json::to_value(PushOutcome::Accepted).unwrap();
    assert_eq!(
        accepted,
        serde_json::json!({ "outcome": "accepted" }),
        "Accepted must be a flat object carrying the tag and nothing else"
    );

    let rejected = serde_json::to_value(PushOutcome::Rejected {
        reason: "duplicate id: 0190".into(),
    })
    .unwrap();
    assert_eq!(
        rejected,
        serde_json::json!({ "outcome": "rejected", "reason": "duplicate id: 0190" }),
        "Rejected must carry the tag plus a flat 'reason' string"
    );

    let item = OfflineQueueItem::new("void_sale", "{}");
    let conflict = serde_json::to_value(PushOutcome::Conflict(item.clone())).unwrap();
    let conflict_obj = conflict
        .as_object()
        .expect("Conflict must serialise as an object, never a bare string or a wrapped value");
    assert_eq!(conflict_obj["outcome"], "conflict");
    assert!(
        !conflict_obj.contains_key("Conflict"),
        "an externally tagged Conflict would nest the payload under a 'Conflict' key"
    );

    // Every field of the server item sits beside the tag, unchanged.
    let item_obj = serde_json::to_value(&item).unwrap();
    let item_obj = item_obj.as_object().unwrap();
    for (key, value) in item_obj {
        assert_eq!(
            conflict_obj.get(key),
            Some(value),
            "Conflict payload field `{key}` must be flattened next to the tag"
        );
    }
    let mut added: Vec<&str> = conflict_obj
        .keys()
        .map(String::as_str)
        .filter(|k| !item_obj.contains_key(*k))
        .collect();
    added.sort_unstable();
    assert_eq!(
        added,
        vec!["outcome"],
        "the tag is the only key a Conflict adds to the item payload"
    );

    println!("push-outcome wire truth  accepted = {accepted}");
    println!("push-outcome wire truth  conflict  = {conflict}");
    println!("push-outcome wire truth  rejected  = {rejected}");
}

// ── PushResponse tests ───────────────────────────────────────────

#[test]
fn push_response_debug() {
    let resp = PushResponse { results: vec![] };
    let debug = format!("{resp:?}");
    assert!(debug.contains("results"));
}

#[test]
fn push_response_json_field_names() {
    let resp = PushResponse { results: vec![] };
    let json = serde_json::to_value(&resp).unwrap();
    assert!(json.as_object().unwrap().contains_key("results"));
}

#[test]
fn push_response_serde_roundtrip() {
    let resp = PushResponse {
        results: vec![
            PushOutcome::Accepted,
            PushOutcome::Rejected {
                reason: "dup".into(),
            },
        ],
    };
    let json = serde_json::to_string(&resp).unwrap();
    let rt: PushResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(rt.results.len(), 2);
}

// ── PullRequest tests ────────────────────────────────────────────

#[test]
fn pull_request_debug() {
    let req = PullRequest {
        since: None,
        cursor: None,
    };
    let debug = format!("{req:?}");
    assert!(debug.contains("since"));
}

#[test]
fn pull_request_json_some_since() {
    let req = PullRequest {
        since: Some("2026-01-01T00:00:00Z".into()),
        cursor: None,
    };
    let json = serde_json::to_value(&req).unwrap();
    assert_eq!(json["since"], "2026-01-01T00:00:00Z");
}

#[test]
fn pull_request_json_none_since() {
    let req = PullRequest {
        since: None,
        cursor: None,
    };
    let json = serde_json::to_value(&req).unwrap();
    assert!(json["since"].is_null());
}

#[test]
fn pull_request_serde_roundtrip() {
    let req = PullRequest {
        since: Some("2026-01-01T00:00:00Z".into()),
        cursor: None,
    };
    let json = serde_json::to_string(&req).unwrap();
    let rt: PullRequest = serde_json::from_str(&json).unwrap();
    assert_eq!(rt.since, Some("2026-01-01T00:00:00Z".into()));
}

// ── PullResponse tests ───────────────────────────────────────────

#[test]
fn pull_response_debug() {
    let resp = PullResponse {
        items: vec![],
        next_cursor: None,
    };
    let debug = format!("{resp:?}");
    assert!(debug.contains("items"));
}

#[test]
fn pull_response_json_field_names() {
    let resp = PullResponse {
        items: vec![],
        next_cursor: None,
    };
    let json = serde_json::to_value(&resp).unwrap();
    assert!(json.as_object().unwrap().contains_key("items"));
}

#[test]
fn pull_response_serde_roundtrip() {
    let item = OfflineQueueItem::new("complete_sale", "{}");
    let resp = PullResponse {
        items: vec![item.clone()],
        next_cursor: None,
    };
    let json = serde_json::to_string(&resp).unwrap();
    let rt: PullResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(rt.items.len(), 1);
    assert_eq!(rt.items[0].id, item.id);
}

// ── Clone tests ──────────────────────────────────────────────────

#[test]
fn push_outcome_clone() {
    let outcome = PushOutcome::Rejected {
        reason: "test".into(),
    };
    let cloned = outcome.clone();
    let json1 = serde_json::to_string(&outcome).unwrap();
    let json2 = serde_json::to_string(&cloned).unwrap();
    assert_eq!(json1, json2);
}

#[test]
fn pull_request_clone() {
    let req = PullRequest {
        since: Some("2026-01-01".into()),
        cursor: None,
    };
    let cloned = req.clone();
    assert_eq!(cloned.since, req.since);
}

// ── ADR #11: Transport integration tests ──────────────────

use crate::test_helpers::spawn_redirect_server;

#[tokio::test]
async fn push_items_returns_server_migrated_on_redirect() {
    let new_url = "https://migrated.example.com";
    let server_url = spawn_redirect_server(new_url).await;
    let transport = SyncTransport::new(&server_url, None);

    let item = OfflineQueueItem::new("test_action", r#"{"key":"val"}"#);
    let result = transport.push_items(&[item]).await;

    match result {
        Err(SyncError::ServerMigrated { new_url: url }) => {
            assert_eq!(url, new_url, "ServerMigrated should carry the new_url");
        }
        other => panic!("expected SyncError::ServerMigrated, got {other:?}"),
    }
}

#[tokio::test]
async fn pull_updates_returns_server_migrated_on_redirect() {
    let new_url = "https://pull-migrated.example.com";
    let server_url = spawn_redirect_server(new_url).await;
    let transport = SyncTransport::new(&server_url, None);

    let result = transport.pull_updates(None, None).await;

    match result {
        Err(SyncError::ServerMigrated { new_url: url }) => {
            assert_eq!(url, new_url, "ServerMigrated should carry the new_url");
        }
        other => panic!("expected SyncError::ServerMigrated, got {other:?}"),
    }
}

#[tokio::test]
async fn fetch_snapshot_returns_server_migrated_on_redirect() {
    let new_url = "https://snapshot-migrated.example.com";
    let server_url = spawn_redirect_server(new_url).await;
    let transport = SyncTransport::new(&server_url, None);

    let result = transport.fetch_snapshot().await;

    match result {
        Err(SyncError::ServerMigrated { new_url: url }) => {
            assert_eq!(url, new_url, "ServerMigrated should carry the new_url");
        }
        other => panic!("expected SyncError::ServerMigrated, got {other:?}"),
    }
}

// ── SyncSnapshotResponse tests ──────────────────────────────

/// Build a typed snapshot response (RUST-04) with valid rows.
fn typed_response() -> SyncSnapshotResponse {
    SyncSnapshotResponse {
        version: 1,
        products: vec![SnapshotProduct {
            id: "p-1".into(),
            sku: "ITEM-1".into(),
            name: "Item One".into(),
            price_minor: 100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..SnapshotProduct::default()
        }],
        tax_rates: vec![SnapshotTaxRate {
            id: "t-1".into(),
            name: "Tax One".into(),
            rate_bps: 1000,
            is_default: false,
            is_inclusive: false,
            created_at: None,
            updated_at: None,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
            rounding_mode: String::default(),
        }],
        users: vec![SnapshotUser {
            id: "u-1".into(),
            username: "admin".into(),
            display_name: "Admin".into(),
            role_id: "r-1".into(),
            is_active: true,
            created_at: None,
            updated_at: None,
        }],
    }
}

#[test]
fn sync_snapshot_response_debug() {
    let resp = typed_response();
    let debug = format!("{resp:?}");
    assert!(debug.contains("products"));
    assert!(debug.contains("tax_rates"));
    assert!(debug.contains("users"));
}

#[test]
fn sync_snapshot_response_serde_roundtrip() {
    let resp = typed_response();
    let json = serde_json::to_string(&resp).unwrap();
    let rt: SyncSnapshotResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(rt.products.len(), 1);
    assert_eq!(rt.tax_rates.len(), 1);
    assert_eq!(rt.users.len(), 1);
    assert_eq!(rt.version, 1);
}

#[test]
fn sync_snapshot_response_defaults_version_to_one_when_absent() {
    // RUST-04: legacy servers omit `version`; it must default to 1.
    let wire = r#"{"products":[],"tax_rates":[],"users":[]}"#;
    let rt: SyncSnapshotResponse = serde_json::from_str(wire).unwrap();
    assert_eq!(rt.version, 1, "missing version defaults to schema v1");
}

#[test]
fn sync_snapshot_response_rejects_missing_required_product_fields() {
    // RUST-04: missing required fields fail deserialization at the
    // transport boundary instead of importing with defaults.
    let wire = r#"{"products":[{"name":"No Sku"}],"tax_rates":[],"users":[]}"#;
    let result: Result<SyncSnapshotResponse, _> = serde_json::from_str(wire);
    assert!(
        result.is_err(),
        "product missing sku must fail deserialization"
    );
}

#[test]
fn sync_snapshot_response_rejects_missing_required_user_fields() {
    let wire = r#"{"products":[],"tax_rates":[],"users":[{"username":"x"}]}"#;
    let result: Result<SyncSnapshotResponse, _> = serde_json::from_str(wire);
    assert!(
        result.is_err(),
        "user missing display_name/role_id must fail"
    );
}

#[test]
fn sync_snapshot_response_clone() {
    let resp = typed_response();
    let cloned = resp.clone();
    let json1 = serde_json::to_string(&resp).unwrap();
    let json2 = serde_json::to_string(&cloned).unwrap();
    assert_eq!(json1, json2);
}

// ── classify_transport_error tests ──────────────────────────────

#[test]
fn classify_transport_error_timeout() {
    // Simulate a timeout by creating a request that times out.
    // We test the classification logic by checking the message pattern.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let err = rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(1))
            .build()
            .unwrap();
        client
            .get("http://127.0.0.1:1/timeout")
            .send()
            .await
            .unwrap_err()
    });
    let msg = super::classify_transport_error(&err, "http://example.com", 30);
    assert!(
        msg.contains("timed out") || msg.contains("timeout"),
        "expected timeout message, got: {msg}"
    );
}

#[test]
fn classify_transport_error_connection_refused() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let err = rt.block_on(async {
        // Disable system proxy so it doesn't intercept 127.0.0.1:1 and
        // return HTTP 403 instead of the raw TCP connection refused error.
        // Use a very short client timeout so the test fails fast.
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_millis(50))
            .build()
            .unwrap();
        client
            .get("http://127.0.0.1:1/refused")
            .send()
            .await
            .unwrap_err()
    });
    let msg = super::classify_transport_error(&err, "http://127.0.0.1:1", 30);
    assert!(
        msg.contains("cloud server not running")
            || msg.contains("cannot connect")
            || msg.contains("timed out"),
        "expected connection error message, got: {msg}"
    );
}

#[test]
fn classify_transport_error_includes_url() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let err = rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(50))
            .build()
            .unwrap();
        client
            .get("http://192.0.2.1:9999/test")
            .send()
            .await
            .unwrap_err()
    });
    let url = "http://192.0.2.1:9999";
    let msg = super::classify_transport_error(&err, url, 30);
    // The error message should either contain the URL or describe the issue.
    assert!(!msg.is_empty(), "error message should not be empty");
    assert!(
        msg.contains(url)
            || msg.contains("timed out")
            || msg.contains("cannot connect")
            || msg.contains("cloud server not running"),
        "expected descriptive error message, got: {msg}"
    );
}

#[test]
fn classify_transport_error_non_empty() {
    // All classification branches should produce non-empty messages.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let err = rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(50))
            .build()
            .unwrap();
        client
            .get("http://127.0.0.1:1/test")
            .send()
            .await
            .unwrap_err()
    });
    let msg = super::classify_transport_error(&err, "http://test.example.com", 30);
    assert!(!msg.is_empty(), "classification should produce a message");
}

// ── health_check integration test ───────────────────────────────

// ── RUST-05: fail-closed auth/timeout guarantees ────────────────

/// Spawn a push endpoint that records the Authorization header it
/// received, so tests can assert the transport never silently drops
/// the configured bearer token (RUST-05).
async fn spawn_push_server_capturing_auth()
-> (String, std::sync::Arc<std::sync::Mutex<Option<String>>>) {
    use axum::{Router, routing::post};
    use std::sync::{Arc, Mutex};

    let seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let seen_clone = Arc::clone(&seen);

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(
        axum::extract::State(seen): axum::extract::State<Arc<Mutex<Option<String>>>>,
        request: axum::extract::Request,
    ) -> (axum::http::StatusCode, axum::Json<PushResponse>) {
        let auth = request
            .headers()
            .get(reqwest::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_owned());
        *seen.lock().unwrap() = auth;
        let body = axum::body::to_bytes(request.into_body(), 1024 * 1024)
            .await
            .unwrap_or_default();
        let item_count = serde_json::from_slice::<Vec<serde_json::Value>>(&body)
            .map(|v| v.len())
            .unwrap_or(0);
        (
            axum::http::StatusCode::OK,
            axum::Json(PushResponse {
                results: vec![PushOutcome::Accepted; item_count],
            }),
        )
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .with_state(seen_clone);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), seen)
}

#[tokio::test]
async fn push_items_sends_bearer_token_when_api_key_configured() {
    let (server_url, seen) = spawn_push_server_capturing_auth().await;
    let transport = SyncTransport::new(&server_url, Some("sk-test-123"));

    let item = OfflineQueueItem::new("complete_sale", r#"{"id":1}"#);
    transport.push_items(&[item]).await.unwrap();

    let captured = seen.lock().unwrap().clone();
    assert_eq!(
        captured.as_deref(),
        Some("Bearer sk-test-123"),
        "the configured bearer token must reach the server (RUST-05)"
    );
}
/// G3.5: every sync request stamps the client app version and the sync
/// envelope version, so the server can see which builds still talk to
/// `(app-version, sync-version)` as the push handler last read them.
type SeenVersions = std::sync::Arc<std::sync::Mutex<Option<(Option<String>, Option<String>)>>>;

/// it. (Floor enforcement — a 426 that blocks sync, never selling — is
/// deferred; this pins only that the stamp is sent, and that the sync
/// version header cannot drift from `SYNC_ENVELOPE_VERSION`.)
#[tokio::test]
async fn push_items_stamps_app_and_sync_versions() {
    use axum::{Router, routing::post};
    use std::sync::{Arc, Mutex};

    let seen: SeenVersions = Arc::new(Mutex::new(None));
    let seen_clone = Arc::clone(&seen);
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(
        axum::extract::State(seen): axum::extract::State<SeenVersions>,
        request: axum::extract::Request,
    ) -> (axum::http::StatusCode, axum::Json<PushResponse>) {
        let app_version = request
            .headers()
            .get("x-kasirmu-app-version")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_owned());
        let sync_version = request
            .headers()
            .get("x-kasirmu-sync-version")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_owned());
        *seen.lock().unwrap() = Some((app_version, sync_version));
        let body = axum::body::to_bytes(request.into_body(), 1024 * 1024)
            .await
            .unwrap_or_default();
        let item_count = serde_json::from_slice::<Vec<serde_json::Value>>(&body)
            .map(|v| v.len())
            .unwrap_or(0);
        (
            axum::http::StatusCode::OK,
            axum::Json(PushResponse {
                results: vec![PushOutcome::Accepted; item_count],
            }),
        )
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .with_state(seen_clone);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let transport = SyncTransport::new(&format!("http://localhost:{port}"), None);
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":1}"#);
    transport.push_items(&[item]).await.unwrap();

    let (app_version, sync_version) = seen.lock().unwrap().clone().unwrap();
    assert_eq!(
        app_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION")),
        "the app version stamp must reach the server"
    );
    assert_eq!(
        sync_version.as_deref(),
        Some(
            kasirmu_core::offline::SYNC_ENVELOPE_VERSION
                .to_string()
                .as_str()
        ),
        "the sync version stamp must match the envelope version constant"
    );
}
#[tokio::test]
async fn push_items_maps_bare_401_to_auth_expired() {
    use axum::{Router, http::StatusCode, routing::post};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn reject_push() -> StatusCode {
        StatusCode::UNAUTHORIZED
    }

    let app = Router::new().route("/api/sync/push", post(reject_push));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("stale-token"));
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":3}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();

    assert!(
        matches!(err, SyncError::AuthExpired),
        "a bare 401 must surface as AuthExpired (backward compat), got: {err:?}"
    );
}

#[tokio::test]
async fn push_items_maps_structured_invalid_token_401() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn reject_push() -> impl IntoResponse {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "invalid_token"})),
        )
    }

    let app = Router::new().route("/api/sync/push", post(reject_push));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("bad-token"));
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":4}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();

    assert!(
        matches!(err, SyncError::AuthInvalid),
        "an explicit invalid_token 401 must surface as AuthInvalid, got: {err:?}"
    );
}

#[tokio::test]
async fn push_items_maps_403_plan_required() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn reject_push() -> impl IntoResponse {
        (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error": "plan_required"})),
        )
    }

    let app = Router::new().route("/api/sync/push", post(reject_push));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let transport = SyncTransport::new(
        &format!("http://localhost:{port}"),
        Some("free-tenant-token"),
    );
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":5}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();

    assert!(
        matches!(err, SyncError::PlanRequired),
        "a 403 plan_required must surface as PlanRequired (ADR sync-plan-gating), got: {err:?}"
    );
}

#[tokio::test]
async fn push_items_without_api_key_sends_no_auth_header() {
    let (server_url, seen) = spawn_push_server_capturing_auth().await;
    let transport = SyncTransport::new(&server_url, None);

    let item = OfflineQueueItem::new("complete_sale", r#"{"id":2}"#);
    transport.push_items(&[item]).await.unwrap();

    let captured = seen.lock().unwrap().clone();
    assert_eq!(
        captured, None,
        "no Authorization header may be sent when no API key is configured"
    );
}

#[tokio::test]
async fn health_check_succeeds_with_healthy_server() {
    let server_url =
        crate::test_helpers::spawn_redirect_server("https://migrated.example.com").await;
    let transport = SyncTransport::new(&server_url, None);

    let result = transport.health_check().await;
    assert!(
        result.is_ok(),
        "health check should succeed: {:?}",
        result.err()
    );
}

#[tokio::test]
async fn health_check_fails_when_server_returns_error() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn sick_health() -> impl IntoResponse {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"status": "error"})),
        )
    }

    let app = Router::new().route("/api/health", get(sick_health));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let server_url = format!("http://localhost:{port}");
    let transport = SyncTransport::new(&server_url, None);

    let result = transport.health_check().await;
    assert!(result.is_err(), "health check should fail on 500");
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("500") || err.contains("Internal Server Error"),
        "error should mention status code, got: {err}"
    );
}

#[tokio::test]
async fn health_check_timeout_reports_its_own_deadline_not_the_sync_one() {
    use axum::{Router, routing::get};

    // Regression pin (2026-09-13): the health probe runs on a 5-second
    // client, but its timeout message used to hardcode the sync client's
    // "30s" — a 6x misreport that sends whoever reads the log tuning the
    // wrong knob. A server that accepts but never answers forces a
    // genuine timeout (no connect-refused race), so the classified
    // message can be asserted directly.
    async fn hang() -> &'static str {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        "late"
    }

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/api/health", get(hang));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let transport = SyncTransport::new(&format!("http://localhost:{port}"), None);
    let err = transport
        .health_check()
        .await
        .expect_err("a hanging server must time the health check out");
    let msg = err.to_string();
    assert!(
        msg.contains("after 5s"),
        "health-check timeouts must report the 5s deadline that actually applied, got: {msg}"
    );
    assert!(
        !msg.contains("30s"),
        "the health probe's message must not claim the sync client's 30s deadline, got: {msg}"
    );
}

// ── SnapshotTaxRate wire shape (tax scoping) ─────────────────────

#[test]
fn snapshot_tax_rate_accepts_a_payload_without_the_scope_keys() {
    // The back-compat ruling, pinned at the wire: a server predating
    // 20260921 sends seven keys, not eleven. That must deserialize — to the
    // tenant-global shape — rather than fail the whole snapshot.
    // SEVEN keys, as the pre-20260921 wire actually carried: the four omitted
    // ones are the SCOPE/WINDOW keys this test is about. `is_default` and
    // `is_inclusive` are baseline columns (`20260813_init.sql:885,888`) and were
    // always sent, so leaving them out would test a shape no server produced.
    let legacy = r#"{"id":"t-1","name":"Tax One","rate_bps":1000,
                     "is_default":false,"is_inclusive":false}"#;
    let rate: SnapshotTaxRate = serde_json::from_str(legacy).unwrap();
    assert_eq!(rate.id, "t-1");
    assert_eq!(rate.rate_bps, 1000);
    assert_eq!(rate.legal_entity_id, None);
    assert_eq!(rate.location_id, None);
    assert_eq!(rate.effective_from, None);
    assert_eq!(rate.effective_to, None);
}

#[test]
fn snapshot_tax_rate_round_trips_scope_and_window_verbatim() {
    // Values are carried, not re-derived: the exclusive-end rule lives in
    // kasirmu_core::db::tax and must not be restated per transport.
    let json = r#"{"id":"t-2","name":"Jakarta","rate_bps":1100,
                   "is_default":false,"is_inclusive":false,
                   "legal_entity_id":null,"location_id":"loc-jkt",
                   "effective_from":"2026-01-01","effective_to":"2027-01-01"}"#;
    let rate: SnapshotTaxRate = serde_json::from_str(json).unwrap();
    assert_eq!(rate.legal_entity_id, None, "explicit null stays None");
    assert_eq!(rate.location_id.as_deref(), Some("loc-jkt"));
    assert_eq!(rate.effective_from.as_deref(), Some("2026-01-01"));
    assert_eq!(rate.effective_to.as_deref(), Some("2027-01-01"));

    let back = serde_json::to_value(&rate).unwrap();
    assert_eq!(back["location_id"], "loc-jkt");
    assert_eq!(back["effective_to"], "2027-01-01");
    assert_eq!(
        back["legal_entity_id"],
        serde_json::Value::Null,
        "an unscoped-by-entity row serializes as null, which the branch reads back as None"
    );
}

/// SYNC-LEGACY-SNAPSHOT-VERSION-01: absence means v1, not "whatever this binary is".
///
/// `default_snapshot_version` returned `SNAPSHOT_SCHEMA_VERSION`, which is 1 today — so
/// the bug was invisible and the doc comment ("treat them as schema v1") was true only by
/// coincidence. The moment the constant is bumped, an unversioned legacy payload is
/// labelled with the new version and imported by code paths whose new fields default
/// silently, which is exactly what the newer-peer refusal in `lib.rs` is meant to stop.
#[test]
fn an_unversioned_snapshot_is_treated_as_v1_not_as_the_current_schema() {
    let snapshot: SyncSnapshotResponse = serde_json::from_value(serde_json::json!({
        "products": [],
        "tax_rates": [],
        "users": []
    }))
    .expect("a legacy snapshot without a version field must deserialize");

    assert_eq!(
        snapshot.version, LEGACY_SNAPSHOT_SCHEMA_VERSION,
        "an absent version means the FIRST schema, whatever SNAPSHOT_SCHEMA_VERSION is"
    );
    assert_eq!(LEGACY_SNAPSHOT_SCHEMA_VERSION, 1);
    assert_eq!(
        default_snapshot_version(),
        LEGACY_SNAPSHOT_SCHEMA_VERSION,
        "the serde default must follow the legacy constant, not the current one"
    );
}

/// 401 classification decides the recovery path: expired invites a
/// refresh, invalid means the credential itself is wrong. An unknown
/// 401 body defaults to expired (the recoverable reading).
#[test]
fn classify_auth_401_matrix() {
    assert!(matches!(
        super::classify_auth_401(r#"{"error":"token_expired"}"#),
        crate::SyncError::AuthExpired
    ));
    assert!(matches!(
        super::classify_auth_401(r#"{"error":"invalid_token"}"#),
        crate::SyncError::AuthInvalid
    ));
    assert!(matches!(
        super::classify_auth_401(r#"{"error":"missing_token"}"#),
        crate::SyncError::AuthInvalid
    ));
    assert!(matches!(
        super::classify_auth_401(""),
        crate::SyncError::AuthExpired
    ));
}

/// Structured error codes decide 401/403 classification; prose in a
/// `message` field must not override the code the server actually
/// sent. Substring matching classified `invalid_admin_key` as
/// expired (refresh overwriting a wrong credential), let a message
/// mentioning token_expired flip an invalid_token verdict, and let
/// prose plan_required make an unrelated 403 terminal.
#[test]
fn structured_error_code_decides_auth_and_plan_classification() {
    // A structured code that is not token_expired is a credential
    // problem, not stale auth: no refresh may overwrite it.
    assert!(matches!(
        super::classify_auth_401(r#"{"error":"invalid_admin_key"}"#),
        crate::SyncError::AuthInvalid
    ));
    // The code wins over prose mentioning another code.
    assert!(matches!(
        super::classify_auth_401(
            r#"{"error":"invalid_token","message":"token_expired: please re-login"}"#
        ),
        crate::SyncError::AuthInvalid
    ));
    assert!(matches!(
        super::classify_auth_401(r#"{"error":"token_expired","message":"invalid_token rejected"}"#),
        crate::SyncError::AuthExpired
    ));
    // 403: only the structured plan_required code is terminal.
    assert!(super::is_plan_required(r#"{"error":"plan_required"}"#));
    assert!(!super::is_plan_required(
        r#"{"error":"forbidden","message":"plan_required for this feature"}"#
    ));
    // Legacy non-JSON bodies keep the substring reading (older
    // servers / proxies), so existing recovery behaviour stands.
    assert!(matches!(
        super::classify_auth_401("token_expired"),
        crate::SyncError::AuthExpired
    ));
    assert!(super::is_plan_required("plan_required"));
}

/// RUST-05 fail-closed: a CONFIGURED api key that cannot become a
/// bearer header must refuse construction, never silently build an
/// unauthenticated client. The old `if let Ok(val)` dropped a key
/// carrying a control character (pasted with a newline, corrupted
/// store) and every push then rode without auth into a 401 loop
/// that reads as a server problem. An empty configured key is the
/// same shape: `Bearer ` is not a credential. `None` stays the
/// deliberate unauthenticated local-server configuration.
#[test]
fn try_new_refuses_a_configured_api_key_it_cannot_send() {
    for key in ["", "   ", "sk-test\n", "sk\ttest"] {
        let err = SyncTransport::try_new("http://localhost:3099", Some(key))
            .err()
            .unwrap_or_else(|| panic!("configured key {key:?} must refuse, not drop auth"));
        assert!(
            matches!(err, crate::SyncError::Config(_)),
            "key {key:?}: expected Config refusal, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("sk"),
            "the refusal must never echo the credential"
        );
    }
    assert!(SyncTransport::try_new("http://localhost:3099", None).is_ok());
    assert!(SyncTransport::try_new("http://localhost:3099", Some("sk-test")).is_ok());
}

/// ADR #11: the redirect target is PERSISTED as `sync_server_url`
/// and the bearer key is sent to whatever it holds, so a target
/// that is not an absolute http(s) base URL must not parse as a
/// migration. Blank was already refused; garbage, relative,
/// non-http, hostless, credential-bearing, and query/fragment
/// targets were accepted verbatim and overwrote a working server
/// with an address every later request fails against.
#[test]
fn parse_server_migrated_rejects_a_target_that_is_not_a_base_url() {
    for target in [
        "garbage",
        "/api/sync",
        "ftp://new.example.com",
        "https://",
        "https://user:pass@new.example.com",
        "https://new.example.com?x=1",
        "https://new.example.com#frag",
        "https://new example.com",
    ] {
        let body = serde_json::json!({"error": "server_migrated", "new_url": target}).to_string();
        assert_eq!(
            super::parse_server_migrated(&body),
            None,
            "target {target:?} must not overwrite the configured server"
        );
    }
    // A real base URL still migrates, canonicalised the way
    // try_new will read it back.
    let body = r#"{"error":"server_migrated","new_url":"  https://new.example.com/  "}"#;
    assert_eq!(
        super::parse_server_migrated(body),
        Some("https://new.example.com".into())
    );
    let body = r#"{"error":"server_migrated","new_url":"http://localhost:3099"}"#;
    assert_eq!(
        super::parse_server_migrated(body),
        Some("http://localhost:3099".into())
    );
}

/// The configured server URL gets the same base-URL gate as a
/// migration target: `try_new` used to accept any string, so a
/// garbage stored URL constructed happily and every request then
/// failed to parse — a transport-error loop that reads as the
/// server being down while Settings calls it configured.
/// Construction refuses as Config instead, without echoing a
/// credential-bearing URL into the error.
#[test]
fn try_new_refuses_a_server_url_that_is_not_a_base_url() {
    for url in [
        "",
        "   ",
        "garbage",
        "localhost:3099",
        "ftp://sync.example.com",
        "https://user:pass@sync.example.com",
        "https://sync.example.com?x=1",
    ] {
        let err = SyncTransport::try_new(url, None)
            .err()
            .unwrap_or_else(|| panic!("server_url {url:?} must refuse construction"));
        assert!(
            matches!(err, crate::SyncError::Config(_)),
            "url {url:?}: expected Config refusal, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("pass"),
            "the refusal must never echo URL credentials"
        );
    }
    let transport = SyncTransport::try_new("  https://sync.example.com/  ", None).unwrap();
    assert_eq!(transport.base_url, "https://sync.example.com");
}

/// Spawn a push endpoint that records the request bodies it received,
/// so stamping tests can assert what actually went on the wire.
async fn spawn_push_server_capturing_bodies() -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
) {
    use axum::{Router, routing::post};
    use std::sync::{Arc, Mutex};

    let seen: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen);
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(
        axum::extract::State(seen): axum::extract::State<
            std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        >,
        request: axum::extract::Request,
    ) -> (axum::http::StatusCode, axum::Json<PushResponse>) {
        let body = axum::body::to_bytes(request.into_body(), 1024 * 1024)
            .await
            .unwrap_or_default();
        let items: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap_or_default();
        let item_count = items.len();
        seen.lock().unwrap().extend(items);
        (
            axum::http::StatusCode::OK,
            axum::Json(PushResponse {
                results: vec![PushOutcome::Accepted; item_count],
            }),
        )
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .with_state(seen_clone);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://localhost:{port}"), seen)
}

fn stamped_counters(items: &[serde_json::Value], terminal: &str) -> Vec<u64> {
    items
        .iter()
        .map(|item| {
            let payload: serde_json::Value =
                serde_json::from_str(item["payload"].as_str().unwrap()).unwrap();
            payload["_vector"][terminal].as_u64().unwrap()
        })
        .collect()
}

/// Counter stamping must saturate at u64::MAX, never wrap. The wire
/// payload already saturated, but the atomic itself wrapped MAX -> 0,
/// so `last_stamped_counter()` reported 0 and the daemon persisted
/// that rewind — after restart every push reads stale forever. A
/// restored/corrupt clock row can seed MAX (`parse_counter` accepts
/// it), so the ceiling is reachable without 2^64 pushes. Saturation
/// matches LamportClock::tick and VersionVector::increment.
#[tokio::test]
async fn push_stamping_saturates_at_u64_max_without_wrapping() {
    let (server_url, seen) = spawn_push_server_capturing_bodies().await;
    let transport =
        SyncTransport::new(&server_url, None).with_vector_stamping("term-max", u64::MAX - 1);
    let items = [
        OfflineQueueItem::new("complete_sale", r#"{"id":1}"#),
        OfflineQueueItem::new("complete_sale", r#"{"id":2}"#),
    ];
    transport.push_items(&items).await.unwrap();

    assert_eq!(
        stamped_counters(&seen.lock().unwrap(), "term-max"),
        vec![u64::MAX, u64::MAX],
        "both items stamp the ceiling, never a wrapped small value"
    );
    assert_eq!(
        transport.last_stamped_counter(),
        Some(u64::MAX),
        "the persisted counter must saturate, not rewind to 0"
    );

    // Normal path guard: an ordinary seed still advances per item.
    let (server_url, seen) = spawn_push_server_capturing_bodies().await;
    let transport = SyncTransport::new(&server_url, None).with_vector_stamping("term-1", 40);
    transport.push_items(&items).await.unwrap();
    assert_eq!(
        stamped_counters(&seen.lock().unwrap(), "term-1"),
        vec![41, 42]
    );
    assert_eq!(transport.last_stamped_counter(), Some(42));
}

#[tokio::test]
async fn push_items_maps_426_upgrade_required() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn reject_push() -> impl IntoResponse {
        (
            StatusCode::UPGRADE_REQUIRED,
            Json(serde_json::json!({"error": "upgrade_required", "min_app_version": "0.1.0"})),
        )
    }

    let app = Router::new().route("/api/sync/push", post(reject_push));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":6}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();

    assert!(
        matches!(&err, SyncError::UpgradeRequired { min_app_version: Some(v) } if v == "0.1.0"),
        "a 426 must surface as UpgradeRequired with the floor, got: {err:?}"
    );
    assert!(
        err.to_string().contains("sync paused"),
        "clear paused state: {err}"
    );
}

/// Scripted-transport exhaustion must fail loudly, never answer as
/// an empty success: an unscripted push returning `Ok([])` would
/// read as a drained batch, an unscripted pull as a clean page,
/// and an unscripted snapshot as an empty import. The calls are
/// still recorded, so the scenario can see what the daemon asked.
#[tokio::test]
async fn scripted_transport_exhaustion_fails_loudly_and_records_calls() {
    let (transport, script) = SyncTransport::scripted(vec![], vec![]);

    let item = OfflineQueueItem::new("complete_sale", r#"{"id":7}"#);
    let item_id = item.id.clone();
    let err = transport.push_items(&[item]).await.unwrap_err();
    assert!(
        matches!(&err, SyncError::Transport(msg) if msg.contains("no push result scripted")),
        "unscripted push must refuse, got: {err:?}"
    );
    assert_eq!(script.pushed_ids(), vec![item_id]);

    let err = transport
        .pull_updates(Some("2026-01-01T00:00:00Z"), Some("cursor-1"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, SyncError::Transport(msg) if msg.contains("no pull page scripted")),
        "unscripted pull must refuse, got: {err:?}"
    );
    assert_eq!(
        script.pull_calls(),
        vec![(
            Some("2026-01-01T00:00:00Z".to_owned()),
            Some("cursor-1".to_owned())
        )]
    );

    let err = transport.fetch_snapshot().await.unwrap_err();
    assert!(
        matches!(&err, SyncError::Transport(msg) if msg.contains("no snapshot scripted")),
        "unscripted snapshot must refuse, got: {err:?}"
    );
    assert_eq!(script.snapshot_calls(), 1);
}

/// Degraded server answers fail closed on every transport verb: a
/// generic 500 and a 200 with a non-JSON body must both surface as
/// Transport errors naming the verb — never as an empty push
/// outcome set, an empty pull page, or an empty snapshot import,
/// each of which a caller could mistake for a clean cycle.
#[tokio::test]
async fn transport_degraded_answers_fail_closed_on_every_verb() {
    use axum::{Router, extract::State, routing::any};

    for mode in ["server-error", "garbled-success"] {
        let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        async fn handle(State(mode): State<&'static str>) -> axum::response::Response {
            use axum::response::IntoResponse;
            match mode {
                "server-error" => {
                    (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom").into_response()
                }
                _ => (axum::http::StatusCode::OK, "not json").into_response(),
            }
        }
        let app = Router::new().fallback(any(handle)).with_state(mode);
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
        let item = OfflineQueueItem::new("complete_sale", r#"{"id":8}"#);

        let err = transport.push_items(&[item]).await.unwrap_err();
        assert!(
            matches!(&err, SyncError::Transport(msg) if msg.contains("push")),
            "{mode}: push must fail closed naming the verb, got: {err:?}"
        );
        let err = transport.pull_updates(None, None).await.unwrap_err();
        assert!(
            matches!(&err, SyncError::Transport(msg) if msg.contains("pull")),
            "{mode}: pull must fail closed naming the verb, got: {err:?}"
        );
        let err = transport.fetch_snapshot().await.unwrap_err();
        assert!(
            matches!(&err, SyncError::Transport(msg) if msg.contains("snapshot")),
            "{mode}: snapshot must fail closed naming the verb, got: {err:?}"
        );
    }
}

/// A structured body whose `error` value is not a string is still
/// a structured answer — a garbled one. It must fail closed
/// (AuthInvalid, never plan-terminal) instead of falling back to
/// the legacy substring reading, where prose in `message` could
/// invite a credential refresh or make an unrelated 403 terminal:
/// the exact misclassification the structured-code rule removed.
#[test]
fn structured_non_string_error_code_fails_closed() {
    for body in [
        r#"{"error":123,"message":"token_expired"}"#,
        r#"{"error":null,"message":"token_expired"}"#,
        r#"{"error":{"code":"token_expired"}}"#,
    ] {
        assert!(
            matches!(super::classify_auth_401(body), SyncError::AuthInvalid),
            "body {body}: unreadable structured code must not invite refresh"
        );
    }
    for body in [
        r#"{"error":123,"message":"plan_required"}"#,
        r#"{"error":null,"message":"plan_required"}"#,
    ] {
        assert!(
            !super::is_plan_required(body),
            "body {body}: unreadable structured code must not be plan-terminal"
        );
    }
}

// ── Bounded response bodies (parser hardening) ──────────────────────
//
// The transport must not buffer an unbounded ack/error/pull/snapshot
// body: caps are per endpoint (push ack + error 1 MiB, pull page and
// snapshot 64 MiB — see kasirmu_core::sync_client cap rationale), and
// they bind the DECOMPRESSED stream, so a gzip bomb is refused too.

#[test]
fn response_caps_match_the_endpoint_contract() {
    use kasirmu_core::sync_client::{
        SYNC_ERROR_BODY_MAX_BYTES, SYNC_PULL_PAGE_MAX_BYTES, SYNC_PUSH_ACK_MAX_BYTES,
        SYNC_SNAPSHOT_MAX_BYTES,
    };
    assert_eq!(SYNC_PUSH_ACK_MAX_BYTES, 1024 * 1024);
    assert_eq!(SYNC_ERROR_BODY_MAX_BYTES, 1024 * 1024);
    // Generous by design: a 500-item pull page from an older server
    // with no page byte budget, and a whole-catalog snapshot, must not
    // be refused at legitimate sizes.
    assert_eq!(SYNC_PULL_PAGE_MAX_BYTES, 64 * 1024 * 1024);
    assert_eq!(SYNC_SNAPSHOT_MAX_BYTES, 64 * 1024 * 1024);
}

#[tokio::test]
async fn push_ack_over_the_cap_is_refused_not_buffered() {
    use axum::{Router, routing::post};
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    async fn ack() -> String {
        let reason = "x".repeat(1024 * 1024 + 100);
        format!(r#"{{"results":[{{"outcome":"rejected","reason":"{reason}"}}]}}"#)
    }
    let app = Router::new().route("/api/sync/push", post(ack));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":9}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();
    assert!(
        matches!(&err, SyncError::Transport(msg) if msg.contains("push") && msg.contains("cap")),
        "oversized ack must be refused naming push + cap, got: {err:?}"
    );
}

#[tokio::test]
async fn gzip_bomb_push_ack_is_refused_on_decompressed_size() {
    use axum::{Router, routing::post};
    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    async fn ack() -> axum::response::Response {
        use axum::response::IntoResponse;
        (
            [(axum::http::header::CONTENT_ENCODING, "gzip")],
            hex_decode(GZIP_ACK_HEX),
        )
            .into_response()
    }
    let app = Router::new().route("/api/sync/push", post(ack));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":10}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();
    assert!(
        matches!(&err, SyncError::Transport(msg) if msg.contains("cap")),
        "gzip bomb ack must be refused on decompressed size, got: {err:?}"
    );
}

/// Gzip of `{"results":[{"outcome":"rejected","reason":"x"*1048676}]}`.
const GZIP_ACK_HEX: &str = "1f8b0800000000000203edc8b10980301440c15d7eed04ae2216a269440d980882b8bb5943b8ab1eef8933956bab25fae1897cd539ef29fa76d734d7b444d7722af968ef0600000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000f88178c7f70377a5e97a94001000";

#[tokio::test]
async fn oversized_error_body_is_taken_capped_not_buffered_whole() {
    use axum::{Router, http::StatusCode, routing::post};
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    async fn boom() -> (StatusCode, String) {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "x".repeat(2 * 1024 * 1024),
        )
    }
    let app = Router::new().route("/api/sync/push", post(boom));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let item = OfflineQueueItem::new("complete_sale", r#"{"id":11}"#);
    let err = transport.push_items(&[item]).await.unwrap_err();
    match err {
        SyncError::Transport(msg) => assert!(
            msg.len() <= 1024 * 1024 + 128,
            "error diagnostic must carry at most the 1 MiB capped body, got {} bytes",
            msg.len()
        ),
        other => panic!("expected Transport error, got: {other:?}"),
    }
}

/// The pull and snapshot legs carry the same terminal classifications
/// as push (403 plan_required, 426 upgrade_required), but only the
/// push arms were pinned. A regression collapsing either leg to a
/// generic Transport error would make the daemon retry a terminal
/// verdict forever — hammering a plan-gated tenant, or never pausing
/// for the upgrade floor — instead of surfacing the paused state.
#[tokio::test]
async fn pull_and_snapshot_map_terminal_plan_and_upgrade_verdicts() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    async fn upgrade() -> impl IntoResponse {
        (
            StatusCode::UPGRADE_REQUIRED,
            Json(serde_json::json!({"error": "upgrade_required", "min_app_version": "0.2.0"})),
        )
    }
    async fn plan() -> impl IntoResponse {
        (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error": "plan_required"})),
        )
    }

    // Pull: 426 is terminal UpgradeRequired carrying the floor.
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/api/sync/pull", post(upgrade));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let err = transport.pull_updates(None, None).await.unwrap_err();
    assert!(
        matches!(&err, SyncError::UpgradeRequired { min_app_version: Some(v) } if v == "0.2.0"),
        "a pull 426 must surface as UpgradeRequired with the floor, got: {err:?}"
    );

    // Snapshot: 403 plan_required is terminal PlanRequired.
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/api/sync/snapshot", axum::routing::get(plan));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let err = transport.fetch_snapshot().await.unwrap_err();
    assert!(
        matches!(err, SyncError::PlanRequired),
        "a snapshot 403 plan_required must surface as PlanRequired, got: {err:?}"
    );

    // Snapshot: 426 is terminal UpgradeRequired carrying the floor.
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/api/sync/snapshot", axum::routing::get(upgrade));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
    let err = transport.fetch_snapshot().await.unwrap_err();
    assert!(
        matches!(&err, SyncError::UpgradeRequired { min_app_version: Some(v) } if v == "0.2.0"),
        "a snapshot 426 must surface as UpgradeRequired with the floor, got: {err:?}"
    );
}

/// The pull and snapshot legs carry the same 401 classification as
/// push (token_expired refreshes, invalid_token is a config problem
/// a refresh must not mask), and pull carries the terminal 403
/// plan gate — but only the push arms were pinned at the wire. A
/// regression collapsing any of these legs to a generic Transport
/// error would either wedge the daemon on an expired key forever,
/// mint over a broken credential, or retry a plan-gated tenant
/// every cycle instead of surfacing the paused state.
#[tokio::test]
async fn pull_and_snapshot_map_auth_and_plan_verdicts() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    // (path, is_post, status, error code, expected classification)
    let cases: &[(&str, bool, StatusCode, &str, &str)] = &[
        (
            "/api/sync/pull",
            true,
            StatusCode::UNAUTHORIZED,
            "token_expired",
            "auth_expired",
        ),
        (
            "/api/sync/pull",
            true,
            StatusCode::UNAUTHORIZED,
            "invalid_token",
            "auth_invalid",
        ),
        (
            "/api/sync/pull",
            true,
            StatusCode::FORBIDDEN,
            "plan_required",
            "plan_required",
        ),
        (
            "/api/sync/snapshot",
            false,
            StatusCode::UNAUTHORIZED,
            "token_expired",
            "auth_expired",
        ),
        (
            "/api/sync/snapshot",
            false,
            StatusCode::UNAUTHORIZED,
            "invalid_token",
            "auth_invalid",
        ),
    ];

    for (path, is_post, status, code, expected) in cases {
        let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (status, code) = (*status, *code);
        let handler = move || async move {
            (status, Json(serde_json::json!({ "error": code }))).into_response()
        };
        let app = if *is_post {
            Router::new().route(path, post(handler))
        } else {
            Router::new().route(path, axum::routing::get(handler))
        };
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let transport = SyncTransport::new(&format!("http://localhost:{port}"), Some("tok"));
        let err = if *is_post {
            transport.pull_updates(None, None).await.unwrap_err()
        } else {
            transport.fetch_snapshot().await.unwrap_err()
        };
        let matches_expected = match *expected {
            "auth_expired" => matches!(err, SyncError::AuthExpired),
            "auth_invalid" => matches!(err, SyncError::AuthInvalid),
            _ => matches!(err, SyncError::PlanRequired),
        };
        assert!(
            matches_expected,
            "{path} answering {status} {code} must surface as {expected}, got: {err:?}"
        );
    }
}

// ── Snapshot baseline booleans are required, never defaulted ─────

#[test]
fn snapshot_product_without_track_serial_or_is_active_refuses() {
    // Both are baseline columns (`20260813_init.sql:450,457`) and both
    // producers always emit them, so absence is a drifted payload, not a
    // legacy one. Defaulting invented plausible values the import then
    // overwrites with: `is_active = true` resurrects a retired product
    // as sellable, `track_serial = false` silently drops serial
    // tracking. Same ruling as SnapshotTaxRate::is_default/is_inclusive.
    for (label, json) in [
        (
            "missing track_serial",
            r#"{"id":"p-1","sku":"SKU-1","name":"Widget","price_minor":100,
                "currency":"IDR","is_active":false}"#,
        ),
        (
            "missing is_active",
            r#"{"id":"p-1","sku":"SKU-1","name":"Widget","price_minor":100,
                "currency":"IDR","track_serial":true}"#,
        ),
    ] {
        assert!(
            serde_json::from_str::<SnapshotProduct>(json).is_err(),
            "{label} must refuse instead of defaulting"
        );
    }
    // Explicit values still parse verbatim — refusal is about absence.
    let product: SnapshotProduct = serde_json::from_str(
        r#"{"id":"p-1","sku":"SKU-1","name":"Widget","price_minor":100,
            "currency":"IDR","track_serial":true,"is_active":false}"#,
    )
    .unwrap();
    assert!(product.track_serial);
    assert!(!product.is_active);
}

#[test]
fn snapshot_user_without_is_active_refuses() {
    // Baseline column (`20260813_init.sql:978`), always emitted by both
    // producers. Defaulting to `false` locks an active operator out on
    // import, which overwrites the stored flag.
    let json = r#"{"id":"u-1","username":"alice","display_name":"Alice",
                   "role_id":"role-staff"}"#;
    assert!(
        serde_json::from_str::<SnapshotUser>(json).is_err(),
        "missing is_active must refuse instead of defaulting to inactive"
    );
    let user: SnapshotUser = serde_json::from_str(
        r#"{"id":"u-1","username":"alice","display_name":"Alice",
            "role_id":"role-staff","is_active":true}"#,
    )
    .unwrap();
    assert!(user.is_active);
}

/// Both transport clients (sync + health) refuse redirects: the
/// sync client carries the bearer token in default headers, and a
/// followed 3xx would re-aim push/pull bodies at another origin.
/// Pinned on source because reqwest exposes no redirect config at
/// runtime; server migration is a 421 JSON signal, never a 3xx.
#[test]
fn transport_clients_refuse_redirects_and_proxies() {
    let src = include_str!("transport.rs");
    assert_eq!(
        src.matches(".redirect(reqwest::redirect::Policy::none())")
            .count(),
        2,
        "transport and health clients must both refuse redirects"
    );
    assert_eq!(
        src.matches(".no_proxy()").count(),
        2,
        "transport and health clients must both refuse env/system proxies"
    );
    assert!(
        !src.contains("reqwest::Client::new()"),
        "no plain Client::new() may appear in the transport"
    );
}

#[test]
fn snapshot_boolean_number_refuses_by_field_name() {
    // Boolean B: an older/corrupt peer sending 2/-1 for a boolean
    // column refuses naming the field, never reaching the schema
    // CHECK as an unnamed constraint error at write time.
    for (label, json, field) in [
        (
            "product is_active 2",
            r#"{"id":"p-1","sku":"SKU-1","name":"Widget","price_minor":100,
                "currency":"IDR","track_serial":true,"is_active":2}"#,
            "is_active",
        ),
        (
            "product track_serial -1",
            r#"{"id":"p-1","sku":"SKU-1","name":"Widget","price_minor":100,
                "currency":"IDR","track_serial":-1,"is_active":true}"#,
            "track_serial",
        ),
        (
            "tax is_default 2",
            r#"{"id":"t-1","name":"VAT","rate_bps":1100,
                "is_default":2,"is_inclusive":false}"#,
            "is_default",
        ),
        (
            "tax is_inclusive -1",
            r#"{"id":"t-1","name":"VAT","rate_bps":1100,
                "is_default":true,"is_inclusive":-1}"#,
            "is_inclusive",
        ),
        (
            "user is_active 2",
            r#"{"id":"u-1","username":"alice","display_name":"Alice",
                "role_id":"role-staff","is_active":2}"#,
            "is_active",
        ),
    ] {
        let err = match label {
            l if l.starts_with("product") => {
                serde_json::from_str::<SnapshotProduct>(json).unwrap_err()
            }
            l if l.starts_with("tax") => serde_json::from_str::<SnapshotTaxRate>(json).unwrap_err(),
            _ => serde_json::from_str::<SnapshotUser>(json).unwrap_err(),
        }
        .to_string();
        assert!(
            err.contains(&format!("{field}: expected boolean")),
            "{label} must refuse naming {field}, got: {err}"
        );
    }
}
