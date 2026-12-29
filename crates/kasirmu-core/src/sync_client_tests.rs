use super::*;
use crate::migrations;
use crate::settings::Settings;

/// The caller owns the connection, so this no longer `Box::leak`s a
/// database per test to manufacture a `'static` (O-T03).
fn setup(db: &rusqlite::Connection) -> Store<'_> {
    // O-T01: snapshot clone (~3 ms) rather than a 68-migration replay (~305 ms).
    Store::new(db)
}

/// A transport error is not a per-item verdict: the live async callers map it
/// through `undelivered_batch`, which reports the error without counting any
/// item as failed (so nothing is marked terminally `failed`).
#[test]
fn undelivered_batch_reports_error_without_failures() {
    let result = undelivered_batch(&SyncHttpError::Network("connection refused".into()));
    assert_eq!(result.synced, 0);
    assert_eq!(result.failed, 0, "a transport error is not a verdict");
    assert!(!result.plan_required);
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|e| e.contains("connection refused")),
        "the transport error must still be reported: {:?}",
        result.error
    );
}

#[test]
fn sync_config_from_settings_disabled() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let config = SyncConfig::from_settings(&store).unwrap();
    assert!(config.is_none());
}

/// ADR sync-plan-gating: fetch_tenant_plan reads the caller's own plan
/// (free/pro) from the non-gated self-serve endpoint.
#[cfg(feature = "sync-http")]
#[test]
fn fetch_tenant_plan_returns_plan_from_server() {
    use std::io::Write;
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_full_http_request(&mut stream);
        let body = r#"{"tenant_id":"tenant-a","plan":"pro"}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    });

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(fetch_tenant_plan(
        &format!("http://127.0.0.1:{port}"),
        "test-jwt",
    ));
    server.join().unwrap();

    assert!(result.ok);
    assert_eq!(result.plan.as_deref(), Some("pro"));
}

#[cfg(feature = "sync-http")]
#[test]
fn fetch_tenant_plan_reports_server_error() {
    use std::io::Write;
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_full_http_request(&mut stream);
        let body = r#"{"error":"invalid_token"}"#;
        let response = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    });

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(fetch_tenant_plan(
        &format!("http://127.0.0.1:{port}"),
        "bad-jwt",
    ));
    server.join().unwrap();

    assert!(!result.ok);
    assert_eq!(result.plan, None);
}

#[test]
fn sync_config_from_settings_enabled_with_url() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let conn = store.conn();
    Settings::set_sync_enabled(conn, true).unwrap();
    Settings::set_sync_server_url(conn, "http://sync.example.com").unwrap();

    let config = SyncConfig::from_settings(&store).unwrap();
    assert!(config.is_some());
    assert_eq!(config.unwrap().server_url, "http://sync.example.com");
}

#[test]
fn sync_config_from_settings_enabled_no_url() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let conn = store.conn();
    Settings::set_sync_enabled(conn, true).unwrap();
    // Don't set a URL
    let config = SyncConfig::from_settings(&store).unwrap();
    assert!(config.is_none(), "should be None when no URL is set");
}

#[test]
fn sync_config_from_settings_enabled_empty_url() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let conn = store.conn();
    Settings::set_sync_enabled(conn, true).unwrap();
    Settings::set_sync_server_url(conn, "").unwrap();

    let config = SyncConfig::from_settings(&store).unwrap();
    assert!(config.is_none(), "should be None when URL is empty");
}

#[test]
fn sync_config_from_settings_with_api_key() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let conn = store.conn();
    Settings::set_sync_enabled(conn, true).unwrap();
    Settings::set_sync_server_url(conn, "http://sync.example.com").unwrap();
    Settings::set_sync_api_key(conn, "sk-test-key").unwrap();

    let config = SyncConfig::from_settings(&store).unwrap().unwrap();
    assert_eq!(config.server_url, "http://sync.example.com");
    assert_eq!(config.api_key, Some("sk-test-key".into()));
}

/// Blank is unconfigured at the runtime door too: a whitespace-only
/// stored URL must not build a config the daemon/QRIS-auto then
/// attempt against garbage, and a whitespace-only key must not ride
/// as a bearer credential. A padded real key is preserved verbatim.
#[test]
fn sync_config_from_settings_whitespace_url_and_key_are_unconfigured() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let conn = store.conn();
    Settings::set_sync_enabled(conn, true).unwrap();
    Settings::set_sync_server_url(conn, "   ").unwrap();
    assert!(
        SyncConfig::from_settings(&store).unwrap().is_none(),
        "whitespace URL is unconfigured"
    );

    Settings::set_sync_server_url(conn, "http://sync.example.com").unwrap();
    Settings::set_sync_api_key(conn, " \t").unwrap();
    let config = SyncConfig::from_settings(&store).unwrap().unwrap();
    assert_eq!(config.api_key, None, "whitespace key is unconfigured");

    Settings::set_sync_api_key(conn, " sk-pad ").unwrap();
    let config = SyncConfig::from_settings(&store).unwrap().unwrap();
    assert_eq!(config.api_key.as_deref(), Some(" sk-pad "));
}

// ── SYNC-04: per-outcome application contract ───────────────
//
// `retry_offline_sync` and `sync_run` both delegate here. These tests
// pin that an item is marked synced ONLY on an accepted outcome, and
// marked failed (never falsely synced) on rejection or conflict.

#[test]
fn apply_sync_outcomes_accepted_marks_synced() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let items = [
        store
            .enqueue_offline("complete_sale", r#"{"id":1}"#)
            .unwrap(),
        store.enqueue_offline("void_sale", r#"{"id":2}"#).unwrap(),
    ];

    let outcomes = vec![PushOutcome::Accepted, PushOutcome::Accepted];
    let result = apply_sync_outcomes(&store, &items, &outcomes).unwrap();
    assert_eq!(result.synced, 2);
    assert_eq!(result.failed, 0);
    assert!(result.error.is_none());

    let all = store.list_all_offline().unwrap();
    assert!(
        all.iter()
            .all(|i| i.status == crate::offline::OfflineQueueStatus::Synced)
    );
}

#[test]
fn apply_sync_outcomes_rejected_marks_failed() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let items = [store
        .enqueue_offline("complete_sale", r#"{"id":1}"#)
        .unwrap()];

    let outcomes = vec![PushOutcome::Rejected {
        reason: "invalid action".into(),
    }];
    let result = apply_sync_outcomes(&store, &items, &outcomes).unwrap();
    assert_eq!(result.synced, 0);
    assert_eq!(result.failed, 1);
    assert_eq!(result.error.as_deref(), Some("invalid action"));

    let all = store.list_all_offline().unwrap();
    assert_eq!(all[0].status, crate::offline::OfflineQueueStatus::Failed);
    assert_eq!(all[0].last_error.as_deref(), Some("invalid action"));
}

#[test]
fn apply_sync_outcomes_duplicate_id_rejection_marks_synced() {
    // A `duplicate id:` Rejected means the server already holds this exact
    // item (crash between server-insert and local mark-synced, then re-push).
    // The mutation is safe on the server, so the item must become `synced`,
    // NOT a terminal `failed` (push-side failed items have no requeue path).
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let items = [store
        .enqueue_offline("complete_sale", r#"{"id":1}"#)
        .unwrap()];

    let outcomes = vec![PushOutcome::Rejected {
        reason: "duplicate id: some-uuid".into(),
    }];
    let result = apply_sync_outcomes(&store, &items, &outcomes).unwrap();
    assert_eq!(result.synced, 1, "duplicate-id replay counts as synced");
    assert_eq!(result.failed, 0);
    assert_eq!(result.error, None, "a replay is not an error");

    let all = store.list_all_offline().unwrap();
    assert_eq!(all[0].status, crate::offline::OfflineQueueStatus::Synced);
    // failed_count must stay 0 — the whole point is not polluting it.
    let summary = store.offline_queue_status_summary().unwrap();
    assert_eq!(summary.failed_count, 0);
    assert_eq!(summary.synced_count, 1);
}

#[test]
fn apply_sync_outcomes_genuine_rejection_still_marks_failed() {
    // Guard the boundary: a Rejected that merely CONTAINS "duplicate id" but
    // does not start with the exact prefix is still a genuine failure.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let items = [store
        .enqueue_offline("complete_sale", r#"{"id":1}"#)
        .unwrap()];

    let outcomes = vec![PushOutcome::Rejected {
        reason: "server error: duplicate id collision detected downstream".into(),
    }];
    let result = apply_sync_outcomes(&store, &items, &outcomes).unwrap();
    assert_eq!(result.failed, 1);
    assert_eq!(result.synced, 0);
    let all = store.list_all_offline().unwrap();
    assert_eq!(all[0].status, crate::offline::OfflineQueueStatus::Failed);
}

#[test]
fn apply_sync_outcomes_conflict_resolves_with_server_copy_wins() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let local = store
        .enqueue_offline("complete_sale", r#"{"id":1}"#)
        .unwrap();
    let items = [local.clone()];

    // A conflict outcome carries the server's copy of the item.
    let server_item = OfflineQueueItem {
        id: local.id.clone(),
        action: local.action.clone(),
        payload: r#"{"id":1,"remote":true}"#.into(),
        status: local.status,
        retry_count: local.retry_count,
        last_error: None,
        tenant_id: local.tenant_id.clone(),
        created_at: local.created_at.clone(),
        synced_at: None,
        priority: local.priority,
        origin_terminal_id: local.origin_terminal_id.clone(),
        sale_id: local.sale_id.clone(),
        v: 1,
    };
    let outcomes = vec![PushOutcome::Conflict(server_item)];
    let result = apply_sync_outcomes(&store, &items, &outcomes).unwrap();
    assert_eq!(result.synced, 1);
    assert_eq!(result.failed, 0);

    // The local item is marked *resolved* (server copy wins), not silently
    // dropped — OFF-11: the resolution marker is what the summary's
    // conflict_count query counts, so the UI sees real conflicts.
    let all = store.list_all_offline().unwrap();
    assert_eq!(all[0].status, crate::offline::OfflineQueueStatus::Synced);
    assert!(
        all[0]
            .last_error
            .as_deref()
            .unwrap_or_default()
            .starts_with("resolved: conflict"),
        "conflict resolution marker must be recorded, got {:?}",
        all[0].last_error
    );

    // The summary's conflict_count must now reflect the real path.
    let summary = store.offline_queue_status_summary().unwrap();
    assert_eq!(summary.conflict_count, 1);
    assert_eq!(summary.synced_count, 1);
}

#[test]
fn apply_sync_outcomes_truncates_on_outcome_len_mismatch() {
    // If the server returns fewer outcomes than pending items, `zip`
    // truncates. The unpaired items are neither marked synced nor failed (they
    // stay pending) — the retry caller must re-list them next cycle. This pins
    // that so a future refactor can't mark them synced without an outcome.
    //
    // The mismatch is ALSO reported through `result.error`. Leaving the tail
    // pending is the right local state, but a cycle that reports success with
    // an unacknowledged tail is how a stalled push hides from the operator.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let items = [
        store
            .enqueue_offline("complete_sale", r#"{"id":1}"#)
            .unwrap(),
        store
            .enqueue_offline("complete_sale", r#"{"id":2}"#)
            .unwrap(),
    ];
    let outcomes = vec![PushOutcome::Accepted]; // one outcome for two items
    let result = apply_sync_outcomes(&store, &items, &outcomes).unwrap();
    assert_eq!(result.synced, 1);
    assert_eq!(result.failed, 0);
    let err = result
        .error
        .as_deref()
        .expect("a short outcome vector must surface an error, not pass as success");
    assert!(
        err.contains("1 item(s) left unacknowledged"),
        "the error must name how many items were unacknowledged, got: {err}"
    );

    let all = store.list_all_offline().unwrap();
    // One synced, one still pending — never falsely synced.
    assert_eq!(
        all.iter()
            .filter(|i| i.status == crate::offline::OfflineQueueStatus::Synced)
            .count(),
        1
    );
    assert_eq!(
        all.iter()
            .filter(|i| i.status == crate::offline::OfflineQueueStatus::Pending)
            .count(),
        1
    );
}

// ── SYNC-06: snapshot credential-exposure contract ──────────
//
// The snapshot must NEVER carry `pin_hash`. These tests pin both
// directions: (1) the client rejects a snapshot that (incorrectly)
// includes the field, and (2) applying a valid snapshot writes a
// non-verifiable placeholder for new users while preserving any
// existing local credential hash on conflict.

#[test]
fn snapshot_user_without_pin_hash_deserializes() {
    // A snapshot user row with NO pin_hash field is the normal
    // contract and must deserialize cleanly.
    let json = r#"{
        "products": [],
        "tax_rates": [],
        "users": [{
            "id": "u1",
            "username": "alice",
            "display_name": "Alice",
            "role_id": "r-owner",
            "is_active": true
        }]
    }"#;
    let snap: Snapshot = serde_json::from_str(json).unwrap();
    assert_eq!(snap.users.len(), 1);
    assert_eq!(snap.users[0].username, "alice");
}

#[test]
fn snapshot_user_with_pin_hash_is_rejected() {
    // Defense in depth: a snapshot that (incorrectly) carries pin_hash
    // must fail loudly instead of silently importing credential
    // material into the local users table.
    let json = r#"{
        "products": [],
        "tax_rates": [],
        "users": [{
            "id": "u1",
            "username": "alice",
            "pin_hash": "SENSITIVE-HASH",
            "display_name": "Alice",
            "role_id": "r-owner",
            "is_active": true
        }]
    }"#;
    assert!(
        serde_json::from_str::<Snapshot>(json).is_err(),
        "snapshot with pin_hash must be rejected"
    );
}

#[test]
fn apply_snapshot_writes_placeholder_pin_hash_for_new_users() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    // Seed a role so the users FK is satisfied.
    store
        .conn()
        .execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-owner', 'Owner', '[]')",
            [],
        )
        .unwrap();

    let snap = Snapshot {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![SnapshotUser {
            id: Some("u1".into()),
            username: "alice".into(),
            display_name: "Alice".into(),
            role_id: "r-owner".into(),
            is_active: true,
            created_at: None,
            updated_at: None,
        }],
    };
    let result = apply_snapshot(&store, &snap).unwrap();
    assert_eq!(result.users_pulled, 1);

    let hash: String = store
        .conn()
        .query_row(
            "SELECT pin_hash FROM users WHERE username = 'alice'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hash, SNAPSHOT_PIN_HASH_PLACEHOLDER);
    assert_ne!(hash, "SENSITIVE-HASH", "never a real verifier");
}

#[test]
fn apply_snapshot_preserves_existing_local_pin_hash_on_conflict() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    store
        .conn()
        .execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-owner', 'Owner', '[]')",
            [],
        )
        .unwrap();
    // Pre-existing local user with a REAL credential hash.
    store
        .conn()
        .execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id)
             VALUES ('u-local', 'bob', 'REAL-LOCAL-HASH', 'Bob', 'r-owner')",
            [],
        )
        .unwrap();

    // Snapshot upserts the same username with a fresh remote id.
    let snap = Snapshot {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![SnapshotUser {
            id: Some("u-remote".into()),
            username: "bob".into(),
            display_name: "Bob Updated".into(),
            role_id: "r-owner".into(),
            is_active: true,
            created_at: None,
            updated_at: None,
        }],
    };
    apply_snapshot(&store, &snap).unwrap();

    // The conflict-update must NOT clobber the local credential hash.
    let hash: String = store
        .conn()
        .query_row(
            "SELECT pin_hash FROM users WHERE username = 'bob'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hash, "REAL-LOCAL-HASH");

    // ...but the non-secret metadata from the snapshot still lands.
    let name: String = store
        .conn()
        .query_row(
            "SELECT display_name FROM users WHERE username = 'bob'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Bob Updated");
}

#[test]
fn sync_attempt_result_debug() {
    let result = SyncAttemptResult {
        synced: 5,
        failed: 1,
        error: Some("network error".into()),
        plan_required: false,
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("synced: 5"));
    assert!(debug.contains("failed: 1"));
}

#[test]
fn sync_attempt_result_serde_roundtrip() {
    let result = SyncAttemptResult {
        synced: 10,
        failed: 2,
        error: Some("timeout".into()),
        plan_required: false,
    };
    let json = serde_json::to_string(&result).unwrap();
    let back: SyncAttemptResult = serde_json::from_str(&json).unwrap();
    assert_eq!(back.synced, 10);
    assert_eq!(back.failed, 2);
    assert_eq!(back.error, Some("timeout".into()));
}

#[test]
fn sync_attempt_result_no_error() {
    let result = SyncAttemptResult {
        synced: 0,
        failed: 0,
        error: None,
        plan_required: false,
    };
    assert!(result.error.is_none());
}

// ── classify_http_status (ADR sync-plan-gating) ───────────────

#[test]
fn classify_403_plan_required_is_plan_required() {
    let err = classify_http_status(403, r#"{"error":"plan_required"}"#);
    assert!(
        matches!(err, SyncHttpError::PlanRequired),
        "a 403 plan_required must classify as PlanRequired, got: {err:?}"
    );
}

#[test]
fn classify_bare_403_is_server_error_not_plan() {
    // A 403 without the plan_required body is a generic server error —
    // never invent a plan gate from the status alone.
    let err = classify_http_status(403, "Forbidden");
    assert!(matches!(err, SyncHttpError::Server { status: 403, .. }));
}

#[test]
fn classify_401_expired_and_invalid_unchanged() {
    assert!(matches!(
        classify_http_status(401, r#"{"error":"token_expired"}"#),
        SyncHttpError::AuthExpired
    ));
    assert!(matches!(
        classify_http_status(401, r#"{"error":"invalid_token"}"#),
        SyncHttpError::AuthInvalid
    ));
    assert!(matches!(
        classify_http_status(401, "bare 401"),
        SyncHttpError::AuthExpired
    ));
}

#[test]
fn classify_500_is_server_error() {
    let err = classify_http_status(500, "boom");
    assert!(matches!(err, SyncHttpError::Server { status: 500, .. }));
    if let SyncHttpError::Server { body, .. } = err {
        assert_eq!(body, "boom");
    }
}

// ── format_expiry tests ────────────────────────────────────

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_exactly_one_hour() {
    // Small buffer (+5s) accounts for sub-second drift between the
    // timestamp construction and format_expiry's internal now() call.
    let ts = (chrono::Utc::now() + chrono::Duration::hours(1) + chrono::Duration::seconds(5))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(format_expiry(&ts), "expires in 1 hour");
}

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_exactly_one_day() {
    let ts = (chrono::Utc::now() + chrono::Duration::days(1) + chrono::Duration::seconds(5))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(format_expiry(&ts), "expires in 1 day");
}

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_already_expired() {
    let ts = (chrono::Utc::now() - chrono::Duration::hours(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(format_expiry(&ts), "expired");
}

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_less_than_a_minute() {
    let ts = (chrono::Utc::now() + chrono::Duration::seconds(30))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(format_expiry(&ts), "expires in less than a minute");
}

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_ninety_minutes() {
    // Small buffer (+5s) prevents sub-second drift from pushing the
    // duration below 60 minutes (which would display as "59 minutes").
    let ts = (chrono::Utc::now() + chrono::Duration::minutes(90) + chrono::Duration::seconds(5))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(format_expiry(&ts), "expires in 1 hour");
}

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_twenty_five_hours() {
    let ts = (chrono::Utc::now() + chrono::Duration::hours(25) + chrono::Duration::seconds(5))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(format_expiry(&ts), "expires in 1 day");
}

#[cfg(feature = "sync-http")]
#[test]
fn format_expiry_unparseable_fallback() {
    assert_eq!(format_expiry("not-a-timestamp"), "expires not-a-timestamp");
}

// ── Scoped tax rates through the pull ────────────────────────────
//
// The wire shape is exercised by DESERIALIZING JSON rather than by building
// SnapshotTaxRate in Rust, because the contract under test is the payload:
// what an old server sends, what a new server sends, and what absence means.

fn seed_scope(store: &Store<'_>, entity: &str, location: &str) {
    store
        .conn()
        .execute(
            "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name) VALUES (?1, 'default', ?1)",
            rusqlite::params![entity],
        )
        .unwrap();
    store
        .conn()
        .execute(
            "INSERT OR IGNORE INTO locations (id, name) VALUES (?1, ?1)",
            rusqlite::params![location],
        )
        .unwrap();
}

fn pull(store: &Store<'_>, json: &str) -> PullResult {
    let snap: Snapshot = serde_json::from_str(json).expect("snapshot payload must deserialize");
    apply_snapshot(store, &snap).unwrap()
}

fn stored_scope(
    store: &Store<'_>,
    id: &str,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    store
        .conn()
        .query_row(
            "SELECT legal_entity_id, location_id, effective_from, effective_to \
             FROM tax_rates WHERE id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
}

#[test]
fn pull_lands_a_scoped_rate_and_the_branch_prices_only_its_location() {
    // THE test that closes the hazard: before the four columns travelled, this
    // payload arrived unscoped and the Jakarta rate answered for every
    // location. Now the scoped row applies where it belongs and nowhere else.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    seed_scope(&store, "ent-a", "loc-jkt");
    let result = pull(
        &store,
        r#"{"products": [], "users": [], "tax_rates": [
            {"id": "r-global", "name": "Global VAT", "rate_bps": 1000,
             "is_default": true, "is_inclusive": false},
            {"id": "r-jkt", "name": "Jakarta", "rate_bps": 1100,
             "is_default": false, "is_inclusive": false,
             "location_id": "loc-jkt", "effective_from": "2026-01-01", "effective_to": "2027-01-01"}
        ]}"#,
    );
    assert_eq!(result.tax_rates_pulled, 2);
    assert_eq!(
        stored_scope(&store, "r-jkt"),
        (
            None,
            Some("loc-jkt".into()),
            Some("2026-01-01".into()),
            Some("2027-01-01".into())
        ),
        "scope and window survive the wire verbatim"
    );

    let at_jkt = store
        .resolve_tax_rate_for_location("loc-jkt", Some("ent-a"), "2026-09-08")
        .unwrap()
        .unwrap();
    assert_eq!((at_jkt.id.as_str(), at_jkt.rate_bps), ("r-jkt", 1100));
    let at_elsewhere = store
        .resolve_tax_rate_for_location("loc-bali", Some("ent-a"), "2026-09-08")
        .unwrap()
        .unwrap();
    assert_eq!(
        (at_elsewhere.id.as_str(), at_elsewhere.rate_bps),
        ("r-global", 1000),
        "another location must NOT be priced by the pulled Jakarta rate"
    );

    // Boundary day: the exclusive effective_to survived the round trip, so the
    // successor (here, the global row) takes over on 2027-01-01.
    let after = store
        .resolve_tax_rate_for_location("loc-jkt", Some("ent-a"), "2027-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(
        after.id, "r-global",
        "window end is exclusive over the wire too"
    );
}

#[test]
fn pull_lands_a_legacy_payload_as_the_tenant_global_row() {
    // Back-compat direction, pinned: a payload with NO scope keys — every
    // server predating 20260921 — lands as the tenant-global legacy row, which
    // is what every such row already is. Absence is not an error and not
    // "unknown scope".
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    seed_scope(&store, "ent-a", "loc-a");
    let result = pull(
        &store,
        // Only the four SCOPE/WINDOW keys are absent -- that is this test's subject.
        // The flags are supplied because they are REQUIRED and always were present on
        // the wire (they are baseline columns, `20260813_init.sql:885,888`); omitting
        // them here would have tested the wrong absence.
        r#"{"products": [], "users": [], "tax_rates": [{"id": "r-old", "name": "Old shape", "rate_bps": 825, "is_default": true, "is_inclusive": false}]}"#,
    );
    assert_eq!(result.tax_rates_pulled, 1);
    assert_eq!(stored_scope(&store, "r-old"), (None, None, None, None));
    assert_eq!(
        store
            .resolve_tax_rate_for_location("loc-a", Some("ent-a"), "2026-09-08")
            .unwrap()
            .map(|r| r.id),
        Some("r-old".to_string()),
        "the legacy row is the tenant-global answer"
    );
}

#[test]
fn pull_refuses_a_scoped_rate_whose_target_is_absent_locally() {
    // Skipping, not flattening: writing NULL here would promote a rate meant
    // for one location to the tenant-global answer. The FK would reject the
    // write anyway, and unlike the products path this does NOT roll back the
    // whole pull — the deviation is documented on the helper in sync_pull.rs.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    seed_scope(&store, "ent-a", "loc-a");
    let result = pull(
        &store,
        r#"{"products": [], "users": [], "tax_rates": [
            {"id": "r-ghost", "name": "Ghost scope", "rate_bps": 1500,
             "is_default": false, "is_inclusive": false, "location_id": "loc-ghost"},
            {"id": "r-both", "name": "Ambiguous", "rate_bps": 1600,
             "is_default": false, "is_inclusive": false,
             "legal_entity_id": "ent-a", "location_id": "loc-a"},
            {"id": "r-ok", "name": "Fine", "rate_bps": 1000,
             "is_default": true, "is_inclusive": false}
        ]}"#,
    );
    assert_eq!(
        result.tax_rates_pulled, 1,
        "the unresolvable and ambiguous rows are refused, the good one lands"
    );
    for id in ["r-ghost", "r-both"] {
        let present: i64 = store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM tax_rates WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(present, 0, "{id} must not be stored at all");
    }
    assert_eq!(
        stored_scope(&store, "r-ok"),
        (None, None, None, None),
        "the surviving row is still the tenant-global answer"
    );
}

#[test]
fn pull_clears_a_stale_scope_when_the_server_row_is_unscoped() {
    // The ON CONFLICT assignments are unconditional, not COALESCE: a pull makes
    // the server authoritative, so a scope REMOVED at the hub must clear here.
    // COALESCE would keep a dead location scope alive forever.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    seed_scope(&store, "ent-a", "loc-a");
    store
        .conn()
        .execute(
            "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active, location_id) \
             VALUES ('r-x', 'Was scoped', 1100, 0, 0, 1, 'loc-a')",
            [],
        )
        .unwrap();
    assert_eq!(stored_scope(&store, "r-x").1, Some("loc-a".into()));

    pull(
        &store,
        // The subject is the SCOPE clearing; the flags are required and always
        // travelled (baseline columns), so they are supplied rather than omitted.
        r#"{"products": [], "users": [], "tax_rates": [{"id": "r-x", "name": "Now global", "rate_bps": 1100, "is_default": false, "is_inclusive": false}]}"#,
    );
    assert_eq!(
        stored_scope(&store, "r-x"),
        (None, None, None, None),
        "the hub dropped the scope, so the branch must too"
    );
}

// ── C51: the sync-http-disabled push stub must FAIL, not fake success ──

/// The disabled-HTTP push path returns an ERROR, never fake `Accepted`s.
///
/// This is the whole point of C51: the stub used to return
/// `Ok(vec![PushOutcome::Accepted; n])` for a batch it never sent. Every
/// outcome applier maps `Accepted` -> `mark_offline_synced`, so a build
/// without HTTP marked every queued mutation `synced` and destroyed it
/// locally, with nothing in the error, log or metric surface to tell it
/// apart from a real push.
///
/// HOW THIS IS TESTED WITHOUT DISABLING THE FEATURE: it cannot be tested by
/// flipping `--no-default-features`, because that configuration does not
/// compile this crate at all (`license_verification.rs` and `sync_auth.rs`
/// use reqwest ungated; verified: `cargo check -p kasirmu-core
/// --no-default-features` fails with `E0433: cannot find module or crate
/// `reqwest``). Both stub bodies therefore delegate to
/// `push_outcomes_without_http`, which is `#[cfg(any(not(feature =
/// "sync-http"), test))]` — the same function the disabled build calls,
/// compiled into the test build so its behaviour is pinned here. The
/// delegation is what makes the test meaningful: it exercises the shared
/// decision, not a copy of it.
#[test]
fn push_outcomes_without_http_fails_loudly() {
    let err = push_outcomes_without_http()
        .expect_err("a build without HTTP must NOT report a batch as accepted");
    assert!(
        matches!(err, SyncHttpError::Client(_)),
        "expected the disabled-feature Client error, got {err:?}"
    );
    assert!(
        err.to_string().contains("sync-http feature is disabled"),
        "the message must name the cause, got: {err}"
    );
}

/// The async push entry point shares the one disabled-capability decision.
///
/// This asserts the shared decision is an error and that the async entry
/// point's disabled form is a thin delegate, rather than reimplementing it.
#[test]
fn async_push_entry_point_shares_the_disabled_decision() {
    let err = push_outcomes_without_http().expect_err("the shared decision must be an error");
    assert!(matches!(err, SyncHttpError::Client(_)));

    // The async stub must delegate, not reimplement: a body that grew its own
    // `Ok(...)` would satisfy nothing here and reintroduce the fake success.
    let src = include_str!("sync_client.rs");
    // The disabled stub is the LAST declaration of this function in the file
    // (the feature-gated one comes first), so `last()` selects it.
    let stub = src
        .split("pub async fn send_items_to_server(")
        .last()
        .and_then(|rest| rest.split("// ── Memo cloud push").next())
        .expect("the disabled async stub must exist in sync_client.rs");
    assert!(
        stub.contains("push_outcomes_without_http()"),
        "the disabled async stub must delegate to the shared decision"
    );
    assert!(
        !stub.contains("PushOutcome::Accepted"),
        "the disabled stub must never construct a fake Accepted outcome"
    );
}

// ── C53: one disabled-capability rule, not six copies ────────────────
//
// The C51 extraction gave the push path a single decision
// (`push_outcomes_without_http`) and this pins the same property for its
// siblings. Six stubs carried the SAME literal message in their own bodies,
// so a change to the wording, the error type, or the advice given to an
// operator had to be made six times — and one would be missed. That is the
// copy-drift trap C51's delegation pin already exists to close; this widens
// it from one function to the whole disabled-capability family.

/// The shared decision must be an error that names the cause.
#[test]
fn the_disabled_capability_error_names_the_cause() {
    let err = sync_http_disabled_error();
    assert!(matches!(err, SyncHttpError::Client(_)));
    assert!(
        err.to_string().contains("sync-http feature is disabled"),
        "the message must name the cause, got: {err}"
    );
}

/// Every disabled sibling must DELEGATE to the one rule.
///
/// Asserted on the source text rather than by calling each stub, because the
/// stubs are feature-gated and a default test run cannot reach four of them —
/// the same reason C51's pin reads the file. A body that re-inlined its own
/// `SyncHttpError::Client("...".into())` would satisfy a behavioural test
/// (same message, same variant) while restoring exactly the drift this fixes,
/// so the assertion is on the SHAPE.
#[test]
fn every_disabled_sibling_delegates_to_the_one_rule() {
    let src = include_str!("sync_client.rs");
    let siblings = [
        "ack_memo_on_server",
        "fetch_active_memos_from_server",
        "qris_charge_on_server",
        "qris_status_from_server",
    ];
    for name in siblings {
        // The disabled stub is the LAST declaration (the feature-gated real
        // one comes first), matching the convention C51's pin established.
        let stub = src
            .split(&format!("pub async fn {name}("))
            .last()
            .unwrap_or_else(|| panic!("{name} must exist in sync_client.rs"));
        // Stop at the closing brace of the stub's own body, which sits at
        // column 0 (the function's items are indented). A plain "\n}" split
        // matched an earlier nested brace and truncated the body to nothing,
        // which made the failure message useless -- and, worse, would have
        // made a re-inlined literal in a LATER part of the body invisible.
        let body = stub.split("\n}").next().unwrap_or(stub);
        assert!(
            body.contains("sync_http_disabled_error()"),
            "{name}'s disabled stub must delegate to the shared rule, not \
             reimplement it; body was:\n{body}"
        );
        assert!(
            !body.contains("\"sync-http feature is disabled\".into()"),
            "{name}'s disabled stub must NOT inline the message literal"
        );
    }
}

/// The pull sibling must delegate too, and must use the shared VARIANT.
///
/// C53 flagged this one explicitly ("decide whether it should unify or stay
/// distinct, and say why"). It unified: it returned `SyncHttpError::Network`
/// where the other five returned `Client`, and a build with no HTTP is not a
/// network failure — nothing is attempted. No caller branches on the variant
/// (the only variant-naming match is `Err(AuthExpired)`; the rest is a
/// catch-all `e.to_string()`), so nothing is lost by agreeing, while the
/// message an operator sees now has ONE author.
#[test]
fn the_pull_stub_delegates_to_the_shared_rule_and_variant() {
    let src = include_str!("sync_pull.rs");
    let stub = src
        .split("pub async fn fetch_snapshot_from_server(")
        .last()
        .expect("the disabled pull stub must exist in sync_pull.rs");
    let body = stub.split("\n}").next().unwrap_or(stub);
    assert!(
        body.contains("sync_http_disabled_error()"),
        "the pull stub must delegate to the shared rule; body was:\n{body}"
    );
    assert!(
        !body.contains("SyncHttpError::Network"),
        "a disabled build must not report a NETWORK failure — no request is \
         attempted; body was:\n{body}"
    );
    assert!(
        !body.contains("cannot pull snapshot from server"),
        "the pull-only second phrasing must be gone, so the message has one author"
    );
}

// ── Derived sync URL (ADR #55: auth and sync are one origin) ─────────

#[test]
fn derive_requires_an_unset_url() {
    // The same invariant `should_auto_provision` encodes for the debug path:
    // an operator's value always wins, and "unconfigured" includes a blank
    // row, not just a missing one.
    assert!(should_derive_sync_url(None));
    assert!(should_derive_sync_url(Some("")));
    assert!(should_derive_sync_url(Some("   ")));
    assert!(!should_derive_sync_url(Some("https://license.kasir.mu")));
    assert!(!should_derive_sync_url(Some("http://localhost:3099")));
}

#[test]
fn derive_writes_the_origin_when_nothing_is_configured() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let wrote = derive_sync_url_if_unset(store.conn(), "https://license.kasir.mu").unwrap();
    assert!(
        wrote,
        "a fresh install has no URL, so the origin must be stored"
    );
    assert_eq!(
        Settings::get_sync_server_url(store.conn())
            .unwrap()
            .as_deref(),
        Some("https://license.kasir.mu")
    );
}

#[test]
fn derive_leaves_an_operator_url_untouched() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    Settings::set_sync_server_url(store.conn(), "https://shop.example.test").unwrap();

    let wrote = derive_sync_url_if_unset(store.conn(), "https://license.kasir.mu").unwrap();
    assert!(!wrote, "a configured URL must never be overwritten");
    assert_eq!(
        Settings::get_sync_server_url(store.conn())
            .unwrap()
            .as_deref(),
        Some("https://shop.example.test"),
        "the operator's value must survive derivation"
    );
}

#[test]
fn derive_is_idempotent() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    assert!(derive_sync_url_if_unset(store.conn(), "https://license.kasir.mu").unwrap());
    assert!(
        !derive_sync_url_if_unset(store.conn(), "https://license.kasir.mu").unwrap(),
        "a second call with the URL already stored must write nothing"
    );
}

#[test]
fn derive_refuses_an_empty_origin() {
    // An empty origin is unconfigured, not a value to store — writing it
    // would leave a blank URL that looks configured to a later reader.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    assert!(!derive_sync_url_if_unset(store.conn(), "").unwrap());
    assert!(!derive_sync_url_if_unset(store.conn(), "   ").unwrap());
    assert_eq!(Settings::get_sync_server_url(store.conn()).unwrap(), None);
}

#[test]
fn derived_url_alone_does_not_start_sync() {
    // The §4 trap, pinned as a test. Storing the URL must leave sync
    // disabled, because the status probe asks a PUBLIC endpoint: an install
    // with a URL and no working credential would draw a green pill while
    // every push 401'd. Derivation is safe only while it starts nothing.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    assert!(derive_sync_url_if_unset(store.conn(), "https://license.kasir.mu").unwrap());

    assert!(
        !Settings::is_sync_enabled(store.conn()).unwrap(),
        "derivation must not enable sync"
    );
    assert!(
        SyncConfig::from_settings(&store).unwrap().is_none(),
        "sync must still refuse to start: enabled is false even though a URL exists"
    );
}

#[test]
fn probe_auth_reports_unauthenticated_without_a_key() {
    // No stored credential means there is nothing to refuse, so the verdict
    // must be Unauthenticated and never Rejected — reporting a refusal that
    // never happened is the false-green lie in the other direction.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let health = rt.block_on(probe_sync_auth("https://license.kasir.mu", None));
    assert_eq!(health, SyncAuthHealth::Unauthenticated);
    let health = rt.block_on(probe_sync_auth("https://license.kasir.mu", Some("")));
    assert_eq!(health, SyncAuthHealth::Unauthenticated);
}
// ── Bounded response bodies (parser hardening) ──────────────────────
//
// A sync server (or a proxy/compromised peer in front of one) must not be
// able to make the client buffer an unbounded body: `resp.json()` /
// `resp.text()` read to EOF, and with gzip on, a small wire body can
// decompress without limit. The caps are per endpoint (push ack / error
// 1 MiB); these tests pin the refusal at the public surface.

/// Consume one whole HTTP request — headers plus the
/// `Content-Length` body, however the bytes are fragmented across
/// TCP segments — before the fake server responds.
///
/// A single `read()` is not enough: it may wake on a partial request
/// (headers only, body still in flight), and responding then closing
/// with unread request bytes in the receive buffer makes the kernel
/// send RST instead of FIN. The reset can discard the response
/// before the client reads it, so the test outcome depended on
/// segment timing under load (the `oversized_error_body...` flake:
/// `Network` where the canned 500 `Server` verdict was expected).
/// Reading to EOF instead would deadlock — the client holds the
/// connection open awaiting the response — so the request is framed
/// by its headers and `Content-Length` (absent means no body, e.g.
/// GET). Chunked request bodies are not framed here; reqwest sends
/// a known-length JSON body, and a future chunked caller must extend
/// this rather than fall back to a single read. If the client goes
/// away mid-request there is nothing to answer: return and let the
/// caller's write fail ignored, so the test's own assertion surfaces
/// the failure.
#[cfg(feature = "sync-http")]
fn read_full_http_request(stream: &mut std::net::TcpStream) {
    use std::io::Read;
    let mut received: Vec<u8> = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        if let Some(header_end) = received
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|position| position + 4)
        {
            let content_length = String::from_utf8_lossy(&received[..header_end])
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if received.len() >= header_end + content_length {
                return;
            }
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(read) => received.extend_from_slice(&chunk[..read]),
        }
    }
}

/// Serve one canned HTTP response on loopback; returns the base URL.
#[cfg(feature = "sync-http")]
fn serve_once_capped(
    status_line: &'static str,
    headers: &'static str,
    body: Vec<u8>,
) -> (String, std::thread::JoinHandle<()>) {
    use std::io::Write;
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_full_http_request(&mut stream);
        let head = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        // The capped client stops reading at its cap and drops the
        // connection, so this write may fail part-way; that is the
        // behaviour under test, not a server error.
        let _ = stream.write_all(&body);
        let _ = stream.shutdown(std::net::Shutdown::Write);
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[cfg(feature = "sync-http")]
fn capped_test_config(base: String) -> SyncConfig {
    SyncConfig {
        server_url: base,
        api_key: None,
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn push_ack_over_the_cap_is_refused_not_buffered() {
    // A syntactically valid ack whose single rejection reason pushes the
    // body past the 1 MiB push-ack cap (100 outcomes for a 64 KiB batch
    // cannot legitimately approach this).
    let reason = "x".repeat(1024 * 1024 + 100);
    let body =
        format!(r#"{{"results":[{{"outcome":"rejected","reason":"{reason}"}}]}}"#).into_bytes();
    let (base, server) = serve_once_capped("200 OK", "", body);
    let item = OfflineQueueItem::new("complete_sale", "{}");
    let err = send_items_to_server(&capped_test_config(base), &[item])
        .await
        .expect_err("an ack past the cap must be refused");
    server.join().unwrap();
    assert!(
        matches!(err, SyncHttpError::Parse(_)),
        "oversized ack is a parse-class refusal, got: {err}"
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn gzip_bomb_push_ack_is_refused_on_decompressed_size() {
    // ~1 KiB on the wire, >1 MiB decompressed: the cap must bind the
    // DECOMPRESSED stream (reqwest chunks are post-gzip), not the
    // Content-Length header.
    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
    let body = hex_decode(GZIP_ACK_HEX);
    assert!(body.len() < 4096, "fixture stays a bomb: small on the wire");
    let (base, server) = serve_once_capped("200 OK", "Content-Encoding: gzip\r\n", body);
    let item = OfflineQueueItem::new("complete_sale", "{}");
    let err = send_items_to_server(&capped_test_config(base), &[item])
        .await
        .expect_err("a gzip bomb ack must be refused");
    server.join().unwrap();
    assert!(matches!(err, SyncHttpError::Parse(_)), "got: {err}");
}

/// Gzip of `{"results":[{"outcome":"rejected","reason":"x"*1048676}]}`.
#[cfg(feature = "sync-http")]
const GZIP_ACK_HEX: &str = "1f8b0800000000000203edc8b10980301440c15d7eed04ae2216a269440d980882b8bb5943b8ab1eef8933956bab25fae1897cd539ef29fa76d734d7b444d7722af968ef0600000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000f88178c7f70377a5e97a94001000";

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn oversized_error_body_is_taken_capped_not_buffered_whole() {
    let body = vec![b'x'; 2 * 1024 * 1024];
    let (base, server) = serve_once_capped("500 Internal Server Error", "", body);
    let item = OfflineQueueItem::new("complete_sale", "{}");
    let err = send_items_to_server(&capped_test_config(base), &[item])
        .await
        .expect_err("500 must surface as an error");
    server.join().unwrap();
    match err {
        SyncHttpError::Server { status, body } => {
            assert_eq!(status, 500);
            assert!(
                body.len() <= 1024 * 1024 + 64,
                "error body must be capped at 1 MiB (+marker), got {} bytes",
                body.len()
            );
        }
        other => panic!("expected Server error, got: {other}"),
    }
}

/// Regression pin for the `oversized_error_body...` flake: the fake
/// server used to do a single `read()` and then respond + close. A
/// single read may wake on a partial request (headers segment only,
/// body still in flight); closing with unread request bytes in the
/// receive buffer makes the kernel send RST instead of FIN, and the
/// reset can discard the response before hyper reads it — surfacing
/// as `SyncHttpError::Network` instead of the 500 `Server` verdict,
/// depending purely on segment timing under load. The fake must
/// consume the whole request (headers + `Content-Length` body,
/// however fragmented) before responding. The sleeps only give a
/// single-read server its chance to fire early; the fixed server
/// cannot respond before the final fragment, so the green path is
/// not timing-dependent.
#[cfg(feature = "sync-http")]
#[test]
fn serve_once_capped_waits_for_the_full_request_before_responding() {
    use std::io::{Read, Write};
    let (base, server) = serve_once_capped("500 Internal Server Error", "", vec![b'x'; 4096]);
    let addr = base.strip_prefix("http://").unwrap();
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    let assert_no_response_yet = |stream: &mut std::net::TcpStream| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        stream.set_nonblocking(true).unwrap();
        let mut probe = [0_u8; 1];
        let early = stream.read(&mut probe);
        stream.set_nonblocking(false).unwrap();
        assert!(
            matches!(&early, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "fake server responded before the full request arrived: {early:?}"
        );
    };
    // Fragment 1: partial headers, no terminating blank line yet.
    stream
        .write_all(b"POST /api/sync/push HTTP/1.1\r\nContent-Length: 11\r\n")
        .unwrap();
    assert_no_response_yet(&mut stream);
    // Fragment 2: rest of the headers plus half the body.
    stream.write_all(b"\r\n{\"id\":").unwrap();
    assert_no_response_yet(&mut stream);
    // Final fragment completes the Content-Length body.
    stream.write_all(b"\"1\"}\n").unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    server.join().unwrap();
    assert!(
        response.starts_with(b"HTTP/1.1 500"),
        "expected the canned 500, got: {:?}",
        String::from_utf8_lossy(&response[..response.len().min(64)])
    );
    let body_start = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap()
        + 4;
    assert_eq!(
        &response[body_start..],
        vec![b'x'; 4096].as_slice(),
        "the full canned body must arrive intact, not reset-truncated"
    );
}

/// Every credential/body-bearing core client starts from the one
/// hardened builder (`no_proxy` + `Policy::none()`); a bare
/// `Client::builder()` or `Client::new()` reappearing in the sync /
/// desktop-link doors would restore proxy honouring and redirect
/// following for bearer/admin-key requests. Pinned on source
/// because reqwest exposes neither config at runtime and env-proxy
/// proof would race parallel tests; the redirect behaviour itself
/// is proven live in `sync_auth_tests`.
#[test]
fn core_http_clients_start_from_the_hardened_builder() {
    let client_src = include_str!("sync_client.rs");
    assert!(
        client_src.contains(".no_proxy()"),
        "the hardened builder must not honour env/system proxies"
    );
    assert!(
        client_src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the hardened builder must not follow redirects"
    );
    // The helper is the file's only builder site.
    assert_eq!(
        client_src.matches("reqwest::Client::builder()").count(),
        1,
        "sync_client.rs must build clients only through the hardened helper"
    );
    for (name, src) in [
        ("sync_auth.rs", include_str!("sync_auth.rs")),
        ("sync_pull.rs", include_str!("sync_pull.rs")),
        ("desktop_link.rs", include_str!("desktop_link.rs")),
    ] {
        assert!(
            !src.contains("reqwest::Client::builder()"),
            "{name} must build clients only through the hardened helper"
        );
        assert!(
            src.contains("hardened_http_client_builder("),
            "{name} must use the hardened helper"
        );
    }
    for (name, src) in [
        ("sync_client.rs", client_src),
        ("sync_auth.rs", include_str!("sync_auth.rs")),
        ("desktop_link.rs", include_str!("desktop_link.rs")),
    ] {
        assert!(
            !src.contains("reqwest::Client::new()"),
            "{name} must not fall back to a plain Client::new()"
        );
    }
}
