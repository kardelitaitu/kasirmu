use super::*;
use std::path::PathBuf;

/// The image directory plus its guard.
///
/// The guard must travel with the path: `std::env::temp_dir()` resolved to the
/// machine-level `C:\WINDOWS\TEMP` here, where a create fails with
/// PermissionDenied once anything stale exists, and the bare path left behind
/// was never deleted.
fn temp_image_dir(tag: &str) -> (PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new(&format!("kasirmu-local-api-{tag}"));
    (scratch.path().to_path_buf(), scratch)
}

#[test]
fn resolve_port_defaults_and_validates() {
    let conn = kasirmu_core::migrations::fresh_db();
    assert_eq!(resolve_port(&conn).unwrap(), DEFAULT_PORT);
    kasirmu_core::Settings::set(&conn, SETTINGS_PORT, "8080").unwrap();
    assert_eq!(resolve_port(&conn).unwrap(), 8080);
    // Below the registered range → default.
    kasirmu_core::Settings::set(&conn, SETTINGS_PORT, "80").unwrap();
    assert_eq!(resolve_port(&conn).unwrap(), DEFAULT_PORT);
    // Garbage → default.
    kasirmu_core::Settings::set(&conn, SETTINGS_PORT, "not-a-port").unwrap();
    assert_eq!(resolve_port(&conn).unwrap(), DEFAULT_PORT);
}

#[test]
fn is_enabled_requires_explicit_one() {
    let conn = kasirmu_core::migrations::fresh_db();
    assert!(!is_enabled(&conn).unwrap(), "default is off");
    kasirmu_core::Settings::set(&conn, SETTINGS_ENABLED, "1").unwrap();
    assert!(is_enabled(&conn).unwrap());
    kasirmu_core::Settings::set(&conn, SETTINGS_ENABLED, "0").unwrap();
    assert!(!is_enabled(&conn).unwrap());
}

// ── MSL-33: a settings READ failure is not a settings VALUE ──

/// `local_api.enabled` decides whether an HTTP surface is exposed at all, so
/// the two readings of the setting must not be confused:
///
/// * `"0"` is a VALUE. The merchant turned it off; the answer is `false`.
/// * A database that cannot answer the read is a FAULT. Answering `false`
///   makes it silent -- the box stays ticked, the API never comes up, and
///   nothing anywhere says why.
///
/// `.unwrap_or(None)` collapsed the two. Renaming the table away fails the
/// read while leaving the connection healthy, so the only variable under test
/// is the swallow.
#[test]
fn a_failed_read_of_the_enabled_flag_is_not_answered_false() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("ALTER TABLE settings RENAME TO settings_hidden;")
        .unwrap();

    assert!(
        is_enabled(&conn).is_err(),
        "a failed read must not be answered `false` -- that is indistinguishable from the merchant disabling it"
    );
    assert!(
        resolve_port(&conn).is_err(),
        "a failed read must not silently substitute the default port"
    );
}

#[test]
fn secret_is_generated_once_and_stable() {
    let conn = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_secret(&conn).unwrap();
    assert_eq!(first.len(), 64, "32 CSPRNG bytes as hex");
    assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
    let second = load_or_create_secret(&conn).unwrap();
    assert_eq!(first, second, "second load must not rotate the secret");
}

/// **C14(a): the secret is ciphertext at rest, and a legacy plaintext row is
/// migrated rather than bricked.**
///
/// The two halves pull against each other — the value must stop being cleartext
/// in `settings.value`, *and* every already-shipped install must keep reading the
/// secret it has — and the migration is what reconciles them. So both are
/// asserted here, through the public door rather than by calling the helper.
#[test]
fn secret_is_encrypted_at_rest_and_a_legacy_plaintext_row_migrates() {
    let conn = kasirmu_core::migrations::fresh_db();

    // 1. A generated secret is NOT stored as itself.
    let secret = load_or_create_secret(&conn).unwrap();
    let stored = kasirmu_core::Settings::get(&conn, SETTINGS_SECRET)
        .unwrap()
        .expect("the row exists");
    assert_ne!(
        stored, secret,
        "the secret must not sit in settings.value as cleartext"
    );
    assert_ne!(
        stored.len(),
        64,
        "the stored form must be the ciphertext envelope, not the 64-char hex secret"
    );
    assert!(!stored.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(
        load_or_create_secret(&conn).unwrap(),
        secret,
        "and it must still read back as the secret"
    );

    // 2. A LEGACY plaintext row — what every shipped install has — is migrated on
    //    the next load, and the caller sees an unchanged value.
    let legacy = "0123456789abcdef".repeat(4); // exactly 64 lowercase hex
    kasirmu_core::Settings::set(&conn, SETTINGS_SECRET, &legacy).unwrap();
    assert_eq!(
        load_or_create_secret(&conn).unwrap(),
        legacy,
        "a legacy plaintext secret must still be returned — this is the case the \
         generic fail-closed reader would have bricked"
    );
    let migrated = kasirmu_core::Settings::get(&conn, SETTINGS_SECRET)
        .unwrap()
        .expect("the row still exists");
    assert_ne!(
        migrated, legacy,
        "the legacy plaintext row must have been re-persisted encrypted"
    );

    // The migration is idempotent: a second boot must not re-encrypt.
    assert_eq!(load_or_create_secret(&conn).unwrap(), legacy);
    assert_eq!(
        kasirmu_core::Settings::get(&conn, SETTINGS_SECRET)
            .unwrap()
            .unwrap(),
        migrated,
        "a second boot must leave an already-encrypted row alone"
    );

    // 3. Rotation writes ciphertext too, and still reads back.
    let rotated = rotate_secret(&conn).unwrap().secret;
    assert_ne!(rotated, legacy);
    assert_eq!(load_or_create_secret(&conn).unwrap(), rotated);
    assert_ne!(
        kasirmu_core::Settings::get(&conn, SETTINGS_SECRET)
            .unwrap()
            .unwrap(),
        rotated
    );
}

#[tokio::test]
async fn rotate_secret_replaces_persisted_value_and_invalidates_old_tokens() {
    let conn = kasirmu_core::migrations::fresh_db();
    let original = load_or_create_secret(&conn).unwrap();
    let rotated = rotate_secret(&conn).unwrap().secret;
    assert_ne!(original, rotated);
    assert_eq!(rotated.len(), 64);
    // Later loads see the rotated value — rotation does not re-fire.
    assert_eq!(load_or_create_secret(&conn).unwrap(), rotated);
    // A token minted under the old key no longer validates against the
    // new one (this is why the UI warns before rotating).
    let stale = mint_token(&original, "stale", Some(1)).unwrap();
    assert!(
        kasirmu_api::auth::validate_token_with_secret(&stale.token, Some(&rotated))
            .await
            .is_err(),
        "rotated secret must invalidate previously minted tokens"
    );
    let fresh = mint_token(&rotated, "fresh", Some(1)).unwrap();
    assert!(
        kasirmu_api::auth::validate_token_with_secret(&fresh.token, Some(&rotated))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn mint_token_roundtrip_and_clamp() {
    let secret = "a".repeat(32);
    let resp = mint_token(&secret, "my-script", Some(2)).unwrap();
    let claims = kasirmu_api::auth::validate_token_with_secret(&resp.token, Some(&secret))
        .await
        .unwrap();
    assert_eq!(claims.sub, "my-script");

    // Out-of-range expiry is clamped, not rejected.
    let long = mint_token(&secret, "x", Some(999_999)).unwrap();
    let claims = kasirmu_api::auth::validate_token_with_secret(&long.token, Some(&secret))
        .await
        .unwrap();
    let hours = (claims.exp as i64 - claims.iat as i64) / 3600;
    assert_eq!(hours, MAX_TOKEN_HOURS);

    // Blank label falls back.
    let blank = mint_token(&secret, "   ", None).unwrap();
    let claims = kasirmu_api::auth::validate_token_with_secret(&blank.token, Some(&secret))
        .await
        .unwrap();
    assert_eq!(claims.sub, "local-script");
}

#[tokio::test]
async fn minted_token_rejected_under_wrong_secret() {
    let secret = "b".repeat(32);
    let resp = mint_token(&secret, "t", Some(1)).unwrap();
    assert!(
        kasirmu_api::auth::validate_token_with_secret(&resp.token, Some(&"c".repeat(32)))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn server_serves_health_protected_routes_and_stops() {
    let (dir, _scratch) = temp_image_dir("serve");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let secret = "d".repeat(32);
    let handle = start(
        db.clone(),
        PathBuf::from(":memory:"),
        dir.clone(),
        secret.clone(),
        0, // OS-assigned port
    )
    .await
    .unwrap();
    // Bare `start` names no serving store, so `serves` answers false for
    // every id — the desktop state check relies on that to restart the
    // server when the active store changes.
    assert!(
        !handle.serves("default"),
        "bare start serves no named store"
    );
    let base = format!("http://127.0.0.1:{}", handle.port);

    // Health is public.
    let resp = reqwest::get(format!("{base}/api/v1/health")).await.unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    // Self-documenting OpenAPI: the shared base surface, all scope
    // "both", cloud-only paths absent.
    let resp = reqwest::get(format!("{base}/api/openapi.json"))
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    // MED-4: the route is registered inside router()'s layer scope, so
    // it carries the same security headers as every other endpoint.
    assert_eq!(
        resp.headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff"),
        "local docs route must sit inside the security-headers layer"
    );
    let spec: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(spec["info"]["title"], "kasir.mu Local Terminal API");
    assert_eq!(
        spec["servers"][0]["url"].as_str(),
        Some(format!("http://127.0.0.1:{}", handle.port).as_str())
    );
    assert!(
        spec["paths"]["/api/v1/products"].is_object(),
        "shared surface present"
    );
    assert!(
        spec["paths"]["/api/sync/push"].is_null(),
        "cloud-only path leaked into local spec"
    );
    assert!(
        spec["paths"]["/api/docs"].is_null(),
        "docs UI leaked into local spec"
    );
    // ADR-87 D3: the local document carries the shared surface
    // ("both") plus local-only operations ("local") — never cloud.
    assert_eq!(
        spec["paths"]["/api/v1/reports/daily"]["get"]["x-oz-scope"].as_str(),
        Some("local"),
        "daily summary must be documented local-scoped"
    );
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (verb, op) in item.as_object().unwrap() {
            if matches!(verb.as_str(), "get" | "post" | "put" | "patch" | "delete") {
                let scope = op["x-oz-scope"].as_str();
                assert!(
                    matches!(scope, Some("both") | Some("local")),
                    "{verb} {path} in the local spec must be scope both or local, got {scope:?}"
                );
            }
        }
    }

    // Protected route without a token → 401.
    let resp = reqwest::get(format!("{base}/api/v1/products"))
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Protected route with a UI-minted token → 200.
    let token = mint_token(&secret, "test-script", Some(1)).unwrap().token;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    // A token forged with the known dev constant is rejected — the
    // per-install secret is the whole point of the stateful middleware.
    let forged = kasirmu_api::auth::create_token("forged", Some(1), None, None)
        .unwrap()
        .token;
    let resp = client
        .get(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {forged}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Token minting over HTTP requires X-Admin-Key (= the secret).
    let mint = reqwest::Client::new()
        .post(format!("{base}/api/v1/tokens"))
        .json(&serde_json::json!({"label": "no-key"}))
        .send()
        .await
        .unwrap();
    assert_eq!(mint.status(), reqwest::StatusCode::UNAUTHORIZED);
    let mint = reqwest::Client::new()
        .post(format!("{base}/api/v1/tokens"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({"label": "with-key", "expiry_hours": 1}))
        .send()
        .await
        .unwrap();
    assert_eq!(mint.status(), reqwest::StatusCode::OK);

    // Terminal client-credentials minting is OFF on the local surface
    // (review MED-5) — even with a valid admin key, the embedder opted
    // out unconditionally.
    let device = reqwest::Client::new()
        .post(format!("{base}/api/v1/tokens"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({
            "label": "kds-1", "client_id": "kds-1", "client_secret": "whatever"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(device.status(), reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(
        device.json::<serde_json::Value>().await.unwrap()["error"].as_str(),
        Some("terminal_credentials_disabled")
    );

    // Stop → the listener socket dies with the task.
    handle.stop();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(
        reqwest::get(format!("{base}/api/v1/health")).await.is_err(),
        "connection must fail after stop"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn start_reports_port_conflict_as_error() {
    let (dir, _scratch) = temp_image_dir("conflict");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let first = start(
        db.clone(),
        PathBuf::from(":memory:"),
        dir.clone(),
        "e".repeat(32),
        0,
    )
    .await
    .unwrap();
    // Same explicit port twice → the second bind must fail cleanly.
    let taken = first.port;
    let dup = start(
        db,
        PathBuf::from(":memory:"),
        dir.clone(),
        "e".repeat(32),
        taken,
    )
    .await;
    assert!(
        dup.is_err(),
        "re-binding a taken port must error, not panic"
    );
    first.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Primary-store targeting (review HIGH-1 regression) ─────────────

#[test]
fn primary_store_id_resolves_and_falls_back() {
    let global = kasirmu_core::migrations::fresh_db();
    // Migration 025 seeds 'default' with is_primary = 0 → fallback.
    assert_eq!(primary_store_id(&global), "default");
    global
        .execute(
            "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
            [],
        )
        .unwrap();
    assert_eq!(primary_store_id(&global), "default");
    // A flagged non-default store wins.
    global
        .execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    global
        .execute(
            "UPDATE locations SET is_primary = 0 WHERE id = 'default'",
            [],
        )
        .unwrap();
    global
        .execute(
            "UPDATE locations SET is_primary = 1 WHERE id = 'store-b'",
            [],
        )
        .unwrap();
    assert_eq!(primary_store_id(&global), "store-b");
}

#[tokio::test]
async fn serves_the_primary_store_database_not_the_global_one() {
    // The guard is bound for the whole test so the store directory outlives
    // every connection the manager hands out below.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-store");
    let tmp = scratch.path().to_path_buf();
    let global = kasirmu_core::migrations::fresh_db();
    global
        .execute(
            "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
            [],
        )
        .unwrap();
    let manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);

    let store_id = primary_store_id(&global);
    let (api_db, api_path) = open_api_store_connection(&manager, &store_id).unwrap();
    assert_eq!(api_path, tmp.join("store-default.sqlite"));

    let secret = "c".repeat(32);
    let handle = start(api_db, api_path, tmp.join("images"), secret.clone(), 0)
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);

    // Create a product through the API (JWT + operator admin key).
    let token = mint_token(&secret, "t", Some(1)).unwrap().token;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {token}"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({
            "sku": "API-001", "name": "From API",
            "price": {"minor_units": 100, "currency": "USD"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::CREATED);

    // The write must be visible through the MANAGER's connection — the
    // exact path every scoped Tauri command uses (resolve_scope).
    let ui_conn = manager.open_store("default").unwrap();
    let in_store: i64 = ui_conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'API-001'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        in_store, 1,
        "API write must land in the store DB the UI reads"
    );

    // …and must NOT have touched the global identity DB.
    let in_global: i64 = global
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'API-001'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(in_global, 0, "API must not write to the global DB");

    let stopped_port = handle.port;
    handle.stop_async().await;
    // stop_async guarantees the listener is gone: an immediate re-bind
    // of the same port must not race OS socket teardown (review MED-3).
    let again = start(
        Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        PathBuf::from(":memory:"),
        tmp.join("images2"),
        secret,
        stopped_port,
    )
    .await;
    assert!(
        again.is_ok(),
        "re-bind of the just-stopped port must succeed: {:?}",
        again.err()
    );
    if let Ok(h) = again {
        h.stop_async().await;
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn resolve_store_id_prefers_configured_and_degrades() {
    let global = kasirmu_core::migrations::fresh_db();
    global
        .execute(
            "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
            [],
        )
        .unwrap();
    global
        .execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    // Unset → primary.
    assert_eq!(resolve_store_id(&global), "default");
    // Configured real store → it.
    kasirmu_core::Settings::set(&global, SETTINGS_STORE, "store-b").unwrap();
    assert_eq!(resolve_store_id(&global), "store-b");
    // Configured but the store was deleted → degrade to primary.
    global
        .execute("DELETE FROM locations WHERE id = 'store-b'", [])
        .unwrap();
    assert_eq!(resolve_store_id(&global), "default");
}

#[tokio::test]
async fn api_writes_land_in_the_audit_log_of_the_served_store() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-audit");
    let tmp = scratch.path().to_path_buf();
    let global = kasirmu_core::migrations::fresh_db();
    global
        .execute(
            "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
            [],
        )
        .unwrap();
    let manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);
    let (api_db, api_path) = open_api_store_connection(&manager, "default").unwrap();

    let secret = "d".repeat(32);
    let sink = StoreAuditSink::new(api_db.clone(), "default".to_string());
    let handle = start_with_audit(
        api_db,
        api_path,
        tmp.join("images"),
        secret.clone(),
        0,
        Some(std::sync::Arc::new(sink)),
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);

    let token = mint_token(&secret, "audit-script", Some(1)).unwrap().token;
    let client = reqwest::Client::new();
    // A successful write and a rejected one — both must be recorded.
    let ok = client
        .post(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {token}"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({
            "sku": "AUDIT-001", "name": "Audited",
            "price": {"minor_units": 100, "currency": "USD"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::CREATED);
    let bad = client
        .post(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {token}"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({"sku": "AUDIT-001", "name": "dup", "price": {"minor_units": 1, "currency": "USD"}}))
        .send()
        .await
        .unwrap();
    assert!(bad.status().is_client_error(), "duplicate must be rejected");
    // A read must NOT be recorded.
    let read = client
        .get(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(read.status(), reqwest::StatusCode::OK);

    // The sink spawns the INSERT — poll until BOTH outcomes are present
    // (the two rows race each other across spawned tasks).
    let ui_conn = manager.open_store("default").unwrap();
    let mut joined = String::default();
    let mut count = 0usize;
    for _ in 0..50 {
        // (user_id, details) — the label lives in user_id; `details`
        // carries only the numeric status (sanitize keeps it small).
        let rows: Vec<String> = ui_conn
            .lock()
            .unwrap()
            .prepare("SELECT user_id || ' ' || details FROM audit_log WHERE action = 'api.write'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        count = rows.len();
        joined = rows.join("\n");
        if count >= 2 && joined.contains("\"status\":201") && joined.contains("\"status\":4") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(count, 2, "exactly the two writes must be audited");
    assert!(joined.contains("\"status\":201"), "success row: {joined}");
    assert!(joined.contains("\"status\":4"), "failure row: {joined}");
    assert!(joined.contains("audit-script"), "token label recorded");

    handle.stop_async().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── O-M46: the audit sink's single writer, own connection, counted failures ──

/// A sink's own store file, migrated, exactly as `start` gives the API.
///
/// Returns the directory, the store db path, AND the guard. The guard must
/// travel with the paths: bound inside this function it would drop on return,
/// delete the directory, and leave every later open failing with CannotOpen --
/// which is how this helper failed on its first attempt (the same mistake as
/// kasirmu-core's Scratch::new, one round earlier).
fn audit_store(
    tag: &str,
) -> (
    std::path::PathBuf,
    std::path::PathBuf,
    kasirmu_test_support::ScratchDir,
) {
    let scratch = kasirmu_test_support::ScratchDir::new(&format!("kasirmu-local-api-{tag}"));
    let tmp = scratch.path().to_path_buf();
    let manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);
    manager.open_store("default").unwrap();
    (
        tmp,
        manager.checked_store_db_path("default").unwrap(),
        scratch,
    )
}

fn audit_event(path: &str, status: u16) -> kasirmu_api::api_audit::ApiWriteEvent {
    kasirmu_api::api_audit::ApiWriteEvent {
        method: "POST".to_string(),
        path: path.to_string(),
        status,
        token_label: Some("concurrency-script".to_string()),
        terminal_id: None,
        key_id: None,
        resource_id: None,
        peer_ip: None,
        surface: None,
    }
}

fn record_events(
    sink: &StoreAuditSink,
    from: usize,
    count: usize,
) -> Vec<kasirmu_api::api_audit::ApiWriteEvent> {
    use kasirmu_api::api_audit::AuditSink;
    let events: Vec<_> = (from..from + count)
        .map(|i| audit_event(&format!("/api/v1/products/SEQ-{i:05}/stock"), 201))
        .collect();
    for event in &events {
        sink.record(event);
    }
    events
}

/// **(a) THE TEST THAT MATTERS: events recorded under concurrency all land.**
///
/// A bounded channel that drops under load — the easy way to make this smell
/// like back-pressure without implementing it — passes every single-producer
/// test and fails here, because this drives far more events than the queue
/// holds from many producers at once and then requires every one of them as a
/// row. The channel's capacity is deliberately not a parameter of the test:
/// the assertion is "nothing recorded is lost", which is the audit contract,
/// not "the burst fits".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_audit_events_all_land_with_no_lost_rows() {
    let (tmp, path, _store_scratch) = audit_store("audit-concurrency");
    // The budget resets every 60 s on its own; nothing here can pre-charge
    // it, so the burst is sized to fit whatever is left (see below).
    let sink = Arc::new(StoreAuditSink::open(&path, "default".to_string()).unwrap());

    // `log_audit` carries a per-database sliding budget
    // (`kasirmu_core::db::audit::AUDIT_RATE_LIMIT`), so the burst below is sized to
    // fit inside it. That budget is not this test's subject -- and it is enforced upstream
    // of the sink, so a test that overran it would be measuring it instead. (Measured:
    // overrunning it loses rows exactly as designed, which is why the size is declared
    // here rather than guessed.)
    //
    // The budget used to be PROCESS-WIDE, which made these numbers load-bearing across
    // every test in the binary: two tests writing to their own databases still drained
    // one shared counter. It moved into the `settings` table on 2026-10-23
    // (per-database, matching what the limiter is for), so each store now has its own
    // allowance and these sizes are bounded only by this test's own writes. They are kept
    // as they were -- still correct, and re-deriving them would be churn.
    const PRODUCERS: usize = 4;
    // 4 x 30 = 120 events against a 1000-per-minute budget, well inside it.
    const PER_PRODUCER: usize = 30;
    let mut producers = Vec::new();
    for p in 0..PRODUCERS {
        let sink = sink.clone();
        producers.push(tokio::spawn(async move {
            let from = p * PER_PRODUCER;
            // No await point on purpose: a producer that could yield is a
            // producer the queue rarely fills, which is exactly the case a
            // dropping implementation survives.
            record_events(&sink, from, PER_PRODUCER);
        }));
    }
    for producer in producers {
        producer.await.unwrap();
    }
    assert_eq!(
        sink.failure_count(),
        0,
        "no event may be dropped or failed during a saturated burst"
    );
    // NO backlog assertion here. It is a scheduler race: whether the writer
    // has caught up by this line is timing, not contract, and a test that
    // demands a non-empty queue at an arbitrary instant manufactures flakes.
    // The burst is >10x the channel capacity, so saturation is structural,
    // and what this test asserts is the OUTCOME: nothing lost. Saturation of
    // the full channel itself is pinned deterministically by
    // `a_full_channel_blocks_and_still_loses_nothing`.
    sink.flush().await;

    let reader = Connection::open(&path).unwrap();
    let rows: Vec<String> = reader
        .prepare("SELECT details FROM audit_log WHERE action = 'api.write'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(
        rows.len(),
        PRODUCERS * PER_PRODUCER,
        "every recorded event must be a row: an audit trail with holes is not a slow audit trail, it is a broken one"
    );

    // Not merely the right COUNT: every individual event is present.
    let joined = rows.join("\\n");
    for i in 0..PRODUCERS * PER_PRODUCER {
        assert!(
            joined.contains(&format!("SEQ-{i:05}")),
            "event {i} is missing from the audit log"
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

/// **THE FULL-CHANNEL POLICY.**
///
/// # What this test used to assert, and why it could not
///
/// It was written to prove "`record` on a full channel blocks until there is
/// room". That property does not exist and cannot be tested, because
/// [`kasirmu_api::api_audit::AuditSink::record`] is a SYNCHRONOUS trait method:
/// there is no legitimate way for it to wait. Blocking the caller stalls a
/// tokio worker; spawning defers to a task nobody awaits; parking in a static
/// leaks. The previous version marked itself `multi_thread` with 4 workers,
/// pinned the single writer inside `Gated::insert`, filled 1024 slots from the
/// runtime thread, and then recorded the 1025th — which parked a drainer task
/// that could never run because the writer it needed was the one being held.
/// It HUNG the suite with no failing test named.
///
/// # What it asserts instead
///
/// The contract that IS observable and DOES matter: a full queue must never
/// LOSE an event. With the writer gated, records past capacity go through the
/// parking path; once the gate opens, every one of them reaches the table.
/// The events are recorded from a blocking thread so the round trip does not
/// need a worker the writer is occupying — which is exactly how production
/// calls it (a request handler off the reactor).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_channel_delays_events_and_still_loses_nothing() {
    use kasirmu_api::api_audit::AuditSink;

    /// Holds the writer on its first row until the gate opens, then
    /// delegates to the PRODUCTION connection target. The earlier shape
    /// opened a fresh connection and committed once per row — a drain
    /// cost production never pays, and the one that let a saturated
    /// queue outlast the flush window on a loaded runner. Gating the
    /// real target keeps the saturation this test exists for while the
    /// drain it then measures is the drain production performs.
    struct Gated {
        gate: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
        inner: std::sync::Mutex<Connection>,
    }

    impl Gated {
        fn wait_open(&self) {
            let (lock, cvar) = &*self.gate;
            let mut open = lock.lock().unwrap();
            while !*open {
                open = cvar.wait(open).unwrap();
            }
        }
    }

    impl AuditTarget for Gated {
        fn insert(&self, entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
            self.wait_open();
            self.inner.insert(entry)
        }

        fn insert_batch(&self, entries: &[kasirmu_core::AuditEntry]) -> Vec<Result<(), String>> {
            self.wait_open();
            self.inner.insert_batch(entries)
        }
    }

    let (tmp, path, _store_scratch) = audit_store("audit-full");
    let gate = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let audit_conn = Connection::open(&path).unwrap();
    audit_conn
        .busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let sink = Arc::new(StoreAuditSink::start_writer(
        Gated {
            gate: gate.clone(),
            inner: std::sync::Mutex::new(audit_conn),
        },
        "default".to_string(),
    ));

    let capacity = sink.tx.max_capacity();

    // BUDGETED against `kasirmu_core::db::audit::AUDIT_RATE_LIMIT` (1000 per 60 s
    // window, PER-DATABASE since 2026-10-23). That limiter returns `Ok(())` WITHOUT
    // writing once the budget is spent, so a test that records more than 1000 rows
    // sees a short table and reports it as sink loss — which is exactly what this
    // test did before (1000 of 1025, looking like 25 dropped events).
    //
    // The earlier fix for that was sizing the test to the budget because the counter
    // was PROCESS-WIDE: every test in the binary spent from one allowance, so the size
    // had to leave room for tests this one could not see. The counter is now per
    // database (it lives in the `settings` table), so 900 is simply 900 writes
    // against this store's own budget. The number is unchanged, and the reason it was
    // chosen is recorded here so nobody re-derives it from a mechanism that is gone.
    const RECORDED: usize = 900;
    assert!(
        RECORDED < capacity,
        "the recorded count must stay under both the channel capacity and the audit rate limit"
    );

    // Record from a BLOCKING thread, i.e. off the reactor. Production does the
    // same (a request handler thread, not a worker), and it is required here:
    // the writer is gated inside `insert`, so recording from a worker while
    // waiting for that writer is the deadlock this test used to hit.
    let record_all = {
        let sink = sink.clone();
        move || {
            for i in 0..RECORDED {
                sink.record(&audit_event(&format!("/api/v1/products/FULL-{i:05}"), 201));
            }
        }
    };
    let recorder = tokio::task::spawn_blocking(record_all);

    // Wait until every recording has been accepted: the recorder thread
    // finishing means every `record` returned, and the gated writer can
    // hold at most one drain batch of the rows it took off the queue, so
    // the backlog behind it is at least RECORDED minus that batch. (The
    // earlier RECORDED-1 backlog pin assumed the writer held exactly one
    // row; batching the drain broke that assumption and the wait could
    // never be satisfied.) Bounded, so a regression fails with a message
    // instead of hanging the suite.
    let saturated = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            if recorder.is_finished()
                && sink.backlog() + crate::audit::AUDIT_WRITER_BATCH >= RECORDED
            {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(
        saturated.is_ok(),
        "the queue must saturate while the writer is gated; backlog was {}",
        sink.backlog()
    );

    // Open the gate: the writer drains and the recorder works through the
    // rest. `record` past capacity parks the event rather than dropping it.
    {
        let (lock, cvar) = &*gate;
        *lock.lock().unwrap() = true;
        cvar.notify_all();
    }
    tokio::time::timeout(std::time::Duration::from_secs(60), recorder)
        .await
        .expect("every record must complete once the writer drains")
        .expect("the recording thread must not panic");

    sink.flush_inner().await.expect("the writer must drain");
    assert_eq!(sink.failure_count(), 0, "nothing may be counted as lost");

    let reader = Connection::open(&path).unwrap();
    let count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'api.write'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        count as usize, RECORDED,
        "a saturated channel must delay its events, never drop one: every recorded event must be a row"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// **(c) ordering is preserved for a single producer**, and the writer is
/// genuinely ONE writer.
///
/// Two failure modes this pins:
///
/// * concurrent writers — the previous shape spawned one task per event, so N
///   tasks raced for the connection and the reader saw them in whatever order
///   the scheduler produced. The audit chain hash reads the previous row's
///   hash, so that race is not cosmetic. Here a peak of 2+ writers fails the
///   test outright, which makes "one writer" a measured property rather than a
///   comment.
/// * reordering between enqueue and commit, which the read-back order catches.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_producer_keeps_its_order_and_there_is_one_writer() {
    let (tmp, path, _store_scratch) = audit_store("audit-order");
    let sink = StoreAuditSink::open(&path, "default".to_string()).unwrap();
    // Per-SINK census. A process-wide counter cannot answer this question:
    // another test's sink would be indistinguishable from a second writer of
    // ours. `writers_spawned` starts at 1 for a live writer.
    let spawned_at_start = sink.writers_spawned();
    record_events(&sink, 0, 60);
    assert_eq!(sink.failure_count(), 0);
    let spawned_at_end = sink.writers_spawned();
    sink.flush().await;
    assert_eq!(
        spawned_at_start, 1,
        "the sink starts with exactly one writer"
    );
    assert_eq!(
        spawned_at_end, spawned_at_start,
        "a sink must own exactly ONE writer task for its whole life (the per-event spawn is the finding); {spawned_at_end} exist after 60 events"
    );

    // A reader's order. `rowid` is INSERT order on this table, so a
    // sequence number in `target_id` that is not ascending means the writer
    // reordered events it was handed in a fixed order.
    let reader = Connection::open(&path).unwrap();
    let targets: Vec<String> = reader
        .prepare("SELECT target_id FROM audit_log WHERE action = 'api.write' ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    let expected: Vec<String> = (0..60).map(|i| format!("SEQ-{i:05}")).collect();
    assert_eq!(
        targets, expected,
        "a single producer's events must be committed in the order they were recorded"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The audit connection is the sink's OWN: the handler connection stays
/// completely uncontended while an audit burst is being written.
///
/// This is the other half of O-M46. The old sink locked the handlers'
/// `Arc<Mutex<Connection>>` for every INSERT, so this `try_lock` — a
/// handler's view of "is the connection free?" — had to fail during the burst.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn audit_writes_do_not_hold_the_handlers_connection() {
    use kasirmu_api::api_audit::AuditSink;

    let (tmp, path, _store_scratch) = audit_store("audit-own-conn");
    let handlers = Arc::new(Mutex::new(Connection::open(&path).unwrap()));
    let sink = Arc::new(StoreAuditSink::new(handlers.clone(), "default".to_string()));
    for i in 0..50 {
        sink.record(&audit_event(&format!("/api/v1/products/X-{i}"), 201));
    }

    let mut contended = 0;
    for _ in 0..50 {
        if handlers.try_lock().is_err() {
            contended += 1;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    assert_eq!(
        contended, 0,
        "the audit writer must not hold the handlers' connection: an INSERT queued behind it is the finding"
    );

    sink.flush().await;
    drop(sink); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    await_audit_writers().await;
    let read = handlers.lock().await;
    let count: i64 = read
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'api.write'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 50, "and every one of those events still landed");

    let _ = std::fs::remove_dir_all(&tmp);
}

/// **(b) a failing write increments the FAILURE COUNTER instead of only
/// logging.**
///
/// The fault is the one the ledger's symptom describes: the audit table is not
/// there. Renaming it fails the INSERT on a perfectly healthy connection, so
/// the only variable is what the sink does with the error — which used to be
/// `tracing::warn!` and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_audit_write_increments_the_failure_counter() {
    use kasirmu_api::api_audit::AuditSink;

    let (tmp, path, _store_scratch) = audit_store("audit-failure");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("ALTER TABLE audit_log RENAME TO audit_log_hidden;")
            .unwrap();
    }
    let sink = Arc::new(StoreAuditSink::open(&path, "default".to_string()).unwrap());
    for i in 0..5 {
        sink.record(&audit_event(&format!("/api/v1/products/F-{i}"), 201));
    }
    sink.flush_inner().await.expect("the writer must drain");
    let failures = sink.failure_count();

    // The counter lives on the sink and is read through `failure_count()`
    // (an `AtomicU64`, shared by the sink and its writer) — the signal a
    // monitor can scrape without parsing logs.
    assert_eq!(
        failures, 5,
        "each failed audit write must be counted, not only logged"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A sink whose writes can never succeed still COUNTS every row it is handed,
/// instead of vanishing into a warn line.
#[test]
fn a_sink_whose_writes_all_fail_counts_every_failure() {
    use kasirmu_api::api_audit::AuditSink;

    let (dir, _scratch) = temp_image_dir("audit-no-conn");
    let handle = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let failures = handle.block_on(async {
        // A target on which every write fails, driven through the REAL writer
        // and the real `record`, so what is measured is the sink's error path
        // rather than a stand-in for it.
        let sink = StoreAuditSink::start_writer(AlwaysFails, "s".to_string());
        for i in 0..3 {
            sink.record(&audit_event(&format!("/api/v1/products/N-{i}"), 500));
        }
        sink.flush().await;
        sink.failure_count()
    });
    assert_eq!(
        failures, 3,
        "every failed audit write must be counted, not only logged"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ── DRIFT PIN — these four spellings against the manager-prefix gate ──────

/// A DRIFT PIN, not a behaviour test, and the half platform-core cannot write:
/// `platform_core::settings::is_manager_owned_key` gates the untrusted ingest
/// lanes on two hardcoded prefix literals (`raw.rs:723-726`), while the
/// `local_api.*` keys this manager actually writes are spelled HERE and are
/// named nowhere below — only [`SETTINGS_SECRET`] has a declared mirror
/// (`platform_core::settings::keys::LOCAL_API_SECRET`, "mirrors
/// `kasirmu_local_api::SETTINGS_SECRET`", keys.rs:215-218). [`SETTINGS_ENABLED`],
/// [`SETTINGS_PORT`] and [`SETTINGS_STORE`] have no name at all down there.
///
/// So if a spelling here moves and the literal does not, the live key of the
/// manager stops being refused at `.kasirpkg` and remote-sync ingest, and
/// `managed_key_owner` in the desktop bridge answers `None` for it too: the
/// write carries neither refusal nor label. That is a WIDENED admission, the
/// direction this subsystem does not forgive, and it would be silent. Red the
/// other way as well — retype the literal and these four stop matching it.
///
/// Landed in this crate rather than in platform-core because it is the one
/// that already sees both sides: `kasirmu-local-api` depends on `platform-core
/// (`crates/kasirmu-local-api/Cargo.toml`), and `platform-core` must NOT depend on
/// it. `crates/kasirmu-bridge` and `crates/kasirmu-core` can neither: neither has an
/// `kasirmu-local-api` dependency, and no edge was added to force one.
#[test]
fn drift_pin_local_api_settings_keys_stay_manager_owned() {
    use platform_core::settings::is_manager_owned_key;
    use platform_core::settings::keys as platform_keys;

    for key in [
        SETTINGS_ENABLED,
        SETTINGS_PORT,
        SETTINGS_SECRET,
        SETTINGS_STORE,
    ] {
        assert!(
            is_manager_owned_key(key),
            "{key} is written by the Local API manager but the ingest gate no longer recognises its prefix: the spelling here and the prefix literal in platform-core/settings/raw.rs have drifted apart, so both untrusted lanes now ADMIT this live key and the bridge labels it None. Rename together, or not at all."
        );
    }

    // The one pair that is a declared copy rather than a shared name: if these
    // two stop being the same bytes, the credential deny list and the manager
    // gate cover different rows and neither side says so.
    assert_eq!(
        platform_keys::LOCAL_API_SECRET,
        SETTINGS_SECRET,
        "platform-core mirrors this key by literal, so the mirror and the original must stay byte-identical"
    );
}

// ── C34: the embedded surface must not brick its own next boot ─────────

/// THE HAZARD, END TO END. The store this surface serves IS the app's own
/// file, and `check_tenant_integrity` refuses to boot when any `products`
/// row carries a tenant other than `default`. A token minted over this very
/// surface (the embedded `POST /api/v1/tokens` takes `tenant_id` from the
/// body) could therefore stamp a row that makes the NEXT launch fail.
///
/// Asserts the outcome the guard exists for: the write is refused, no row is
/// left behind, and the served database still passes the boot check.
#[tokio::test]
async fn foreign_tenant_write_is_refused_and_leaves_the_store_bootable() {
    let (tmp, _scratch) = temp_image_dir("c34-foreign");
    let global = kasirmu_core::migrations::fresh_db();
    global
        .execute(
            "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
            [],
        )
        .unwrap();
    let manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);
    let (api_db, api_path) = open_api_store_connection(&manager, "default").unwrap();

    let secret = "f".repeat(32);
    let handle = start(
        api_db.clone(),
        api_path,
        tmp.join("images"),
        secret.clone(),
        0,
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);

    // A token carrying a NON-default tenant, minted with this surface's own
    // secret - exactly what an operator script (or the embedded token
    // endpoint's `tenant_id` body field) can produce.
    let foreign =
        kasirmu_api::auth::create_token("foreign", Some(1), Some("tenant-other"), Some(&secret))
            .unwrap()
            .token;
    let client = reqwest::Client::new();
    let refused = client
        .post(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {foreign}"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({
            "sku": "C34-FOREIGN", "name": "Foreign",
            "price": {"minor_units": 100, "currency": "USD"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        refused.status(),
        reqwest::StatusCode::FORBIDDEN,
        "a non-default tenant claim must not reach a write on the embedded surface"
    );
    assert_eq!(
        refused
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff"),
        "the refusal must carry the same security headers as every other response"
    );
    assert_eq!(
        refused.json::<serde_json::Value>().await.unwrap()["error"].as_str(),
        Some("foreign_tenant_write")
    );

    // Nothing was written: the row must not exist at all.
    {
        let store = api_db.lock().await;
        let planted: i64 = store
            .query_row(
                "SELECT COUNT(*) FROM products WHERE sku = 'C34-FOREIGN'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(planted, 0, "the refused write must leave no row behind");

        // THE POINT OF THE GUARD: the store the app boots from still passes
        // its own tenant integrity check. Without the guard this row would
        // carry tenant 'tenant-other' and the next launch would refuse to
        // start.
        assert!(
            kasirmu_core::db::Store::new(&store)
                .check_tenant_integrity()
                .is_ok(),
            "the served store must still pass the boot check after a refused foreign write"
        );
    }

    // The guard is not a blunt instrument: the SAME request with a token
    // carrying no tenant claim still writes, and lands as 'default'.
    let plain = mint_token(&secret, "plain", Some(1)).unwrap().token;
    let ok = client
        .post(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {plain}"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({
            "sku": "C34-OK", "name": "Fine",
            "price": {"minor_units": 100, "currency": "USD"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::CREATED);
    {
        let store = api_db.lock().await;
        let tenant: String = store
            .query_row(
                "SELECT tenant_id FROM products WHERE sku = 'C34-OK'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tenant, "default");
        assert!(
            kasirmu_core::db::Store::new(&store)
                .check_tenant_integrity()
                .is_ok()
        );
    }

    handle.stop_async().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A READ carrying a foreign claim cannot affect the next boot, so it keeps
/// its exact behaviour - the guard gates writes only, and a GET must not
/// start returning 403 to scripts that already send such a token.
#[tokio::test]
async fn foreign_tenant_read_is_not_gated() {
    let (dir, _scratch) = temp_image_dir("c34-read");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let secret = "g".repeat(32);
    let handle = start(
        db,
        PathBuf::from(":memory:"),
        dir.clone(),
        secret.clone(),
        0,
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);

    let foreign =
        kasirmu_api::auth::create_token("foreign", Some(1), Some("tenant-other"), Some(&secret))
            .unwrap()
            .token;
    let resp = reqwest::Client::new()
        .get(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {foreign}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        reqwest::StatusCode::OK,
        "reads are not gated by the C34 boundary guard"
    );

    handle.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The empty-string claim is the case a naive "non-default" check would miss:
/// the routes resolve the claim with `unwrap_or("default")`, which maps a
/// MISSING claim to the accepted value but passes `Some("")` straight
/// through - and `tenant_id = ''` is rejected by the boot check exactly as a
/// named foreign tenant is. So the empty claim must be refused too. It now
/// is, one door earlier: token validation refuses a blank tenant claim as
/// an invalid token (401), so this write never reaches the C34 guard's 403
/// -- that status remains for a NAMED foreign tenant, pinned above.
#[tokio::test]
async fn empty_tenant_claim_is_also_refused() {
    let (dir, _scratch) = temp_image_dir("c34-empty");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let secret = "h".repeat(32);
    let handle = start(
        db,
        PathBuf::from(":memory:"),
        dir.clone(),
        secret.clone(),
        0,
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);

    let empty = kasirmu_api::auth::create_token("empty", Some(1), Some(""), Some(&secret))
        .unwrap()
        .token;
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/v1/products"))
        .header("Authorization", format!("Bearer {empty}"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({
            "sku": "C34-EMPTY", "name": "Empty",
            "price": {"minor_units": 100, "currency": "USD"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "a blank tenant claim is an invalid token, refused before any write"
    );
    assert_eq!(
        resp.json::<serde_json::Value>().await.unwrap()["error"].as_str(),
        Some("invalid_token")
    );

    handle.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// THE INVARIANT THE GUARD MUST NOT BLUNT. `check_tenant_integrity` is the
/// boot check this whole ticket exists to protect, and it must still refuse a
/// store that genuinely carries a foreign-tenant row - whatever put it there
/// (a restore, a sync mishap, a build predating this guard). If the boundary
/// guard ever became a second, weaker implementation of the check, this is
/// what would catch it.
#[test]
fn tenant_integrity_still_refuses_a_genuinely_foreign_store() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::db::Store::new(&conn);
    assert!(store.check_tenant_integrity().is_ok(), "clean store boots");

    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, created_at, updated_at)
         VALUES ('p-c34', 'C34-PLANTED', 'Foreign', 100, 'USD', 'tenant-other', '2026-01-01', '2026-01-01')",
        [],
    )
    .unwrap();

    let err = store.check_tenant_integrity().unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("foreign-tenant") && msg.contains("products"),
        "the boot check must still refuse the foreign row: {msg}"
    );
}

// ── C39: the trap is closed at the mint, not only fenced at the write ──

/// END-TO-END ON THE REAL EMBEDDED SURFACE. The C34 guard refuses a foreign
/// tenant at the WRITE; this proves the token that would carry it can no
/// longer be obtained here at all. Both halves matter: without C39 the trap is
/// merely fenced, and without C34 a token minted elsewhere (a restored store,
/// a token from the cloud) would still reach the stamp.
///
/// The marker is inserted by this crate's own layer, so the assertion is
/// against the assembled server - not against a handler called directly.
#[tokio::test]
async fn embedded_surface_refuses_a_caller_supplied_tenant_at_the_mint() {
    let (dir, _scratch) = temp_image_dir("c39-mint");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let secret = "k".repeat(32);
    let handle = start(
        db,
        PathBuf::from(":memory:"),
        dir.clone(),
        secret.clone(),
        0,
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);
    let client = reqwest::Client::new();

    // Before C39 this returned 200 and a token whose claim named another
    // tenant - the value the C34 guard later has to catch on the write path.
    let refused = client
        .post(format!("{base}/api/v1/tokens"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({"label": "script", "tenant_id": "tenant-other"}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        refused.status(),
        reqwest::StatusCode::BAD_REQUEST,
        "the embedded mint must not issue a token scoped to another tenant"
    );
    assert_eq!(
        refused.json::<serde_json::Value>().await.unwrap()["error"].as_str(),
        Some("tenant_claim_not_supported")
    );

    // The surface still mints the tokens it is FOR - no tenant at all, which
    // is exactly what the UI's `mint_token` sends.
    let ok = client
        .post(format!("{base}/api/v1/tokens"))
        .header("X-Admin-Key", &secret)
        .json(&serde_json::json!({"label": "script"}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        ok.status(),
        reqwest::StatusCode::OK,
        "an ordinary mint on this surface must keep working"
    );

    handle.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

// ── L2: the Host header must name this loopback service ────────────

/// The allow-list is exact: the three loopback names, with or without a port,
/// compared case-insensitively. Everything else — a rebinding domain, a LAN
/// address, `0.0.0.0`, a name that merely CONTAINS `localhost`, a malformed
/// Host — is refused. The middleware below decides the missing-Host case.
#[test]
fn host_allow_list_is_exact_and_port_tolerant() {
    for allowed in [
        "127.0.0.1",
        "localhost",
        "[::1]",
        "127.0.0.1:3099",
        "localhost:3099",
        "[::1]:3099",
        "LOCALHOST",
        "LocalHost:3099",
        "localhost.",
        "localhost.:3099",
        "127.0.0.1.",
        " 127.0.0.1:3099 ",
    ] {
        assert!(is_loopback_host(allowed), "{allowed:?} must be accepted");
    }
    for refused in [
        "evil.example",
        "evil.example:3099",
        "127.0.0.1.evil.example",
        "localhost.evil.example",
        "192.168.1.5",
        "0.0.0.0",
        "[::]",
        "::1",
        "127.0.0.1:http",
        "127.0.0.1:",
        "[::1",
        "[::1].",
        "[::1]junk",
        "[::1]:abc",
        "[::1]:",
        "",
        " ",
    ] {
        assert!(!is_loopback_host(refused), "{refused:?} must be refused");
    }
}

/// Send a hand-written HTTP/1.1 request and return the whole response as text.
///
/// `Connection: close` makes the server end the stream, so reading to EOF
/// terminates without parsing `Content-Length`. Raw bytes on purpose: reqwest
/// derives Host from the URL, so only a hand-written request can present an
/// attacker-chosen one — or none at all.
async fn raw_http(port: u16, request: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect to the local API");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write the request");
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .expect("read the response");
    String::from_utf8_lossy(&buf).into_owned()
}

/// End-to-end on the assembled server. The loopback bind stops a remote host but
/// not a browser on this machine: a page at `attacker.example` re-pointed at
/// 127.0.0.1 reaches this socket with its own Host, and same-origin then treats
/// the answer as the attacker's. The guard must refuse that before routing,
/// while every ordinary loopback client keeps working.
#[tokio::test]
async fn non_loopback_host_is_refused_before_routing() {
    let (dir, _scratch) = temp_image_dir("l2-host");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let handle = start(
        db,
        PathBuf::from(":memory:"),
        dir.clone(),
        "m".repeat(32),
        0,
    )
    .await
    .unwrap();
    let port = handle.port;

    // Loopback names, with and without a port, are served normally.
    for host in [
        format!("127.0.0.1:{port}"),
        "localhost".to_string(),
        "[::1]".to_string(),
    ] {
        let response = raw_http(
            port,
            &format!("GET /api/v1/health HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(
            response.starts_with("HTTP/1.1 200"),
            "Host {host} must be served, got: {response}"
        );
    }

    // An attacker domain is refused with the guard's own error, and the
    // refusal carries the same security headers as every other response (the
    // guard sits inside that layer).
    let response = raw_http(
        port,
        "GET /api/v1/health HTTP/1.1\r\nHost: attacker.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        response.starts_with("HTTP/1.1 400"),
        "a rebinding Host must not reach the router, got: {response}"
    );
    assert!(
        response.contains("\"error\":\"invalid_host\""),
        "the refusal must name its reason, got: {response}"
    );
    assert!(
        response
            .to_ascii_lowercase()
            .contains("x-content-type-options: nosniff"),
        "the refusal must carry the standard security headers, got: {response}"
    );

    // A path that does not exist is refused by the SAME rule, which is the
    // proof this is a boundary layer rather than a per-handler check.
    let response = raw_http(
        port,
        "GET /definitely-not-a-route HTTP/1.1\r\nHost: attacker.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        response.starts_with("HTTP/1.1 400") && response.contains("invalid_host"),
        "the Host rule must run before routing, got: {response}"
    );

    // DECISION: a request with no Host at all is REFUSED, never guessed. HTTP/1.1
    // requires the header; HTTP/2 carries the same value as :authority, which
    // the guard reads as a fallback, so neither form is admitted when absent.
    let response = raw_http(
        port,
        "GET /api/v1/health HTTP/1.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        response.starts_with("HTTP/1.1 400"),
        "a Host-less request must not be served, got: {response}"
    );
    assert!(
        !response.starts_with("HTTP/1.1 200"),
        "a Host-less request must never reach a handler"
    );

    handle.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// LOCALAPI-EMPTY-SECRET-01: `admin_key: Some("")` accepts an EMPTY
/// `X-Admin-Key`, and `signing_secret` filters the empty string out so tokens are
/// signed with the public DEV fallback — two independent failures from one empty
/// argument. No caller in the tree passes one, so the door must refuse rather than
/// depend on that staying true. The refusal happens before the listener binds.
#[tokio::test]
async fn an_empty_secret_is_refused_before_binding() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-empty-secret");
    let tmp = scratch.path().to_path_buf();
    let global = kasirmu_core::migrations::fresh_db();
    let manager =
        platform_core::StoreDatabaseManager::new(tmp.clone(), kasirmu_core::migrations::ALL);
    let (api_db, api_path) = open_api_store_connection(&manager, "default").unwrap();
    let _ = global;

    let err =
        match start_with_audit(api_db, api_path, tmp.join("images"), "   ".into(), 0, None).await {
            Ok(_) => panic!("an empty secret must be refused"),
            Err(e) => e,
        };
    assert!(
        err.contains("empty secret"),
        "the refusal must name the reason, got: {err}"
    );
}

/// THE PIN: when the serve task ignores the graceful-shutdown signal,
/// stop_async must not wait forever — after its bounded window it aborts
/// the task, so the listener is actually released and a re-bind of the
/// same port cannot race a zombie server. The drop flag is the evidence
/// the task future was destroyed, not merely abandoned.
#[tokio::test]
async fn stop_async_aborts_a_serve_task_that_ignores_shutdown() {
    struct DropFlag(std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (shutdown, _shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn({
        let dropped = std::sync::Arc::clone(&dropped);
        async move {
            let _flag = DropFlag(dropped);
            std::future::pending::<()>().await;
        }
    });
    let handle = LocalApiHandle {
        port: 0,
        base_url: "http://127.0.0.1:0/api/v1".to_string(),
        store_id: None,
        shutdown,
        task,
    };

    tokio::time::timeout(std::time::Duration::from_secs(10), handle.stop_async())
        .await
        .expect("stop_async must return after its bounded graceful window");

    let aborted = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !dropped.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        aborted.is_ok(),
        "the stuck serve task must be aborted, not abandoned"
    );
}

/// A database fault while loading or rotating the signing secret must
/// surface as an error naming the step that failed -- never as a fresh
/// secret the caller believes is persisted, and never as a silent
/// rotation. Renaming the settings table away fails every read and
/// write while leaving the connection itself healthy.
#[test]
fn secret_load_and_rotate_surface_database_faults() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("ALTER TABLE settings RENAME TO settings_hidden;")
        .unwrap();

    let err = load_or_create_secret(&conn).expect_err("a failed secret read must not be answered");
    assert!(
        err.contains("reading"),
        "the load error must name the read step, got: {err}"
    );
    let err = rotate_secret(&conn).expect_err("a failed rotation must not report success");
    assert!(
        err.contains("persisting"),
        "the rotate error must name the persist step, got: {err}"
    );
}

/// The mirror fault: reads answer "no secret yet" but the write that
/// would persist the generated one fails. Returning the generated
/// secret anyway would hand the caller a key that validates nothing
/// after the next boot re-reads the (still empty) settings table.
#[test]
fn a_generated_secret_that_cannot_persist_is_not_returned() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "CREATE TRIGGER refuse_settings_insert BEFORE INSERT ON settings          BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();

    let err = load_or_create_secret(&conn)
        .expect_err("an unpersisted generated secret must not be returned");
    assert!(
        err.contains("persisting"),
        "the error must name the persist step, got: {err}"
    );
}

/// A store id is joined into a filename, so a traversal id must be
/// refused by this door rather than opening a database outside the
/// data directory.
#[test]
fn open_api_store_connection_refuses_a_traversal_store_id() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-traversal");
    let data_dir = scratch.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let manager = platform_core::StoreDatabaseManager::new(data_dir, kasirmu_core::migrations::ALL);

    let err = match open_api_store_connection(&manager, "../escape") {
        Ok(_) => panic!("a traversal store id must be refused"),
        Err(e) => e,
    };
    assert!(
        err.contains("preparing store db"),
        "the refusal must name the step, got: {err}"
    );
    assert!(
        !scratch.path().join("escape.sqlite").exists() && !scratch.path().join("store-..").exists(),
        "no database file may be created outside the data directory"
    );
}

/// start binds before it builds the router, so a failure after the
/// bind (here: the image directory cannot be created because a regular
/// file stands where its parent must be) must release the listener --
/// the same explicit port binds cleanly on the retry instead of
/// reporting a phantom conflict with a server that never started.
#[tokio::test]
async fn a_failed_start_releases_the_bound_port() {
    let (dir, _scratch) = temp_image_dir("failed-start");
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let probe = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);

    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let err = match start(
        db.clone(),
        PathBuf::from(":memory:"),
        blocker.join("images"),
        "f".repeat(32),
        port,
    )
    .await
    {
        Ok(_) => panic!("an uncreatable image dir must fail the start"),
        Err(e) => e,
    };
    assert!(
        err.contains("creating image dir"),
        "the error must name the failing step, got: {err}"
    );

    let handle = start(
        db,
        PathBuf::from(":memory:"),
        dir.join("images"),
        "f".repeat(32),
        port,
    )
    .await
    .expect("the failed start must have released the port");
    assert_eq!(handle.port, port);
    handle.stop_async().await;
}

/// ADR-87 D5: rotating the install secret revokes every live API key
/// (survival is never an accident of the hash-lookup design), while an
/// already-revoked key keeps its first revocation.
#[test]
fn rotate_secret_revokes_all_api_keys() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-rotate-keys");
    let path = scratch.path().join("global.sqlite");
    {
        let mut conn = rusqlite::Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let store = api_keys::ApiKeyStore::open(&path).unwrap();
    let now = chrono::Utc::now();
    let mk = |name: &str| api_keys::CreateApiKey {
        name: name.to_string(),
        store_id: "store-1".to_string(),
        permissions: vec!["sales:view".to_string()],
        expires_at: None,
        created_by: "user-owner".to_string(),
        now,
    };
    let live_a = store.create(mk("a")).unwrap();
    let live_b = store.create(mk("b")).unwrap();
    let already = store.create(mk("already")).unwrap();
    assert!(store.revoke(&already.metadata.id, now).unwrap());

    let conn = rusqlite::Connection::open(&path).unwrap();
    let rotated = rotate_secret(&conn).unwrap();
    assert_eq!(
        rotated.revoked_api_keys, 2,
        "the count names the live keys transitioned, not the already-revoked one"
    );

    for created in [&live_a, &live_b, &already] {
        assert!(
            matches!(
                store
                    .verify(&created.plaintext, chrono::Utc::now())
                    .unwrap(),
                api_keys::VerifyOutcome::Revoked(_)
            ),
            "key {} must be revoked by rotation",
            created.metadata.name
        );
    }
    assert_eq!(store.active_count(chrono::Utc::now()).unwrap(), 0);
}

// ── ADR-87 D4 sub-slice 4B: named API keys on the local mount ──

/// A migrated global DB file in `dir` plus its key store, with three
/// keys bound to `store-a`: live, soon-expired (backdated below), and
/// a second live key for the wrong-store mount. Returns the global
/// path, the store, and the plaintexts (live, expired, other).
fn global_with_keys(
    dir: &std::path::Path,
) -> (
    PathBuf,
    api_keys::ApiKeyStore,
    (String, String, String),
    String,
) {
    let global_path = dir.join("global.sqlite");
    let mut conn = Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    drop(conn);
    let store = api_keys::ApiKeyStore::open(&global_path).unwrap();
    let now = chrono::Utc::now();
    let mint = |name: &str| {
        store
            .create(api_keys::CreateApiKey {
                name: name.to_string(),
                store_id: "store-a".to_string(),
                permissions: vec!["sales:view".to_string()],
                expires_at: Some(api_keys::default_expires_at(now)),
                created_by: "owner-1".to_string(),
                now,
            })
            .unwrap()
    };
    let live = mint("accounting");
    let expired = mint("old-sync");
    let other = mint("other-sync");
    // Backdate the expired key's expiry directly (create refuses a
    // past expiry, as it should).
    let conn = Connection::open(&global_path).unwrap();
    conn.execute(
        "UPDATE api_keys SET expires_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
        rusqlite::params![expired.metadata.id],
    )
    .unwrap();
    (
        global_path,
        store,
        (live.plaintext, expired.plaintext, other.plaintext),
        live.metadata.id,
    )
}

async fn get_sales(base: &str, bearer: &str) -> (reqwest::StatusCode, String) {
    let resp = reqwest::Client::new()
        .get(format!("{base}/api/v1/sales"))
        .header("Authorization", format!("Bearer {bearer}"))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let body = resp.text().await.unwrap();
    (status, body)
}

#[tokio::test]
async fn named_keys_authenticate_revoke_expire_and_bind_to_served_store() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-keys");
    let dir = scratch.path().to_path_buf();
    let (global_path, store, (live, expired, other), live_id) = global_with_keys(&dir);
    let secret = "k".repeat(32);

    let handle = start_with_audit_and_keys(
        Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        dir.join("store-a.sqlite"),
        dir.join("images"),
        secret.clone(),
        0,
        None,
        ApiKeyMount {
            global_db_path: global_path.clone(),
            store_id: "store-a".to_string(),
        },
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);

    // Valid key reads; expired key names its remedy.
    let (status, _) = get_sales(&base, &live).await;
    assert_eq!(status, reqwest::StatusCode::OK, "valid key");
    let (status, body) = get_sales(&base, &expired).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert!(body.contains("token_expired"), "{body}");

    // last_used touch lands off the request path (poll, throttled
    // store primitive is pinned in api_keys_tests).
    let mut touched = false;
    for _ in 0..100 {
        if store
            .list()
            .unwrap()
            .iter()
            .any(|k| k.id == live_id && k.last_used_at.is_some())
        {
            touched = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(touched, "last_used_at never landed");

    // No positive cache: revoke, next request refused.
    assert!(store.revoke(&live_id, chrono::Utc::now()).unwrap());
    let (status, body) = get_sales(&base, &live).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert!(body.contains("token_revoked"), "{body}");
    handle.stop_async().await;

    // Same global DB, different served store: the store-a key is
    // invalid_token here — no oracle code naming the binding.
    let handle = start_with_audit_and_keys(
        Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        dir.join("store-b.sqlite"),
        dir.join("images"),
        secret.clone(),
        0,
        None,
        ApiKeyMount {
            global_db_path: global_path.clone(),
            store_id: "store-b".to_string(),
        },
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);
    let (status, body) = get_sales(&base, &other).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert!(body.contains("invalid_token"), "{body}");
    handle.stop_async().await;

    // Bare start(): no key mount, keys refuse as invalid_token while
    // JWTs keep working (the unaudited-embedder shape, pinned).
    let handle = start(
        Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        dir.join("store-a.sqlite"),
        dir.join("images"),
        secret.clone(),
        0,
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}", handle.port);
    let (status, body) = get_sales(&base, &other).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert!(body.contains("invalid_token"), "{body}");
    let token = mint_token(&secret, "script", Some(1)).unwrap().token;
    let (status, _) = get_sales(&base, &token).await;
    assert_eq!(status, reqwest::StatusCode::OK, "JWT on bare start");
    handle.stop_async().await;
}

// ── Scoped IPC mint (ADR-87 D9 Stage A, slice 5C) ───────────────────

/// The desktop mint door's scope resolution: default dashboard,
/// named preset, explicit legacy only, conflicts and unknown
/// presets refused as caller errors.
#[test]
fn resolve_mint_permissions_stage_a_defaults() {
    assert_eq!(
        resolve_mint_permissions(None, None).unwrap(),
        Some(kasirmu_api::read_tiers::DASHBOARD_PRESET)
    );
    assert_eq!(
        resolve_mint_permissions(None, Some(false)).unwrap(),
        Some(kasirmu_api::read_tiers::DASHBOARD_PRESET)
    );
    assert_eq!(
        resolve_mint_permissions(Some("accounting"), None).unwrap(),
        Some(kasirmu_api::read_tiers::ACCOUNTING_PRESET)
    );
    assert_eq!(
        resolve_mint_permissions(Some("ecommerce-sync"), Some(false)).unwrap(),
        Some(kasirmu_api::read_tiers::ECOMMERCE_SYNC_PRESET)
    );
    assert_eq!(resolve_mint_permissions(None, Some(true)).unwrap(), None);
    assert!(resolve_mint_permissions(Some("dashboard"), Some(true)).is_err());
    assert!(resolve_mint_permissions(Some("superuser"), None).is_err());
}

/// `mint_token_scoped` carries the resolved permissions in the JWT
/// claim; `None` stays the legacy no-claim token `mint_token`
/// mints, and expiry/label handling is shared.
#[tokio::test]
async fn mint_token_scoped_carries_permissions_claim() {
    let secret = "s".repeat(32);
    let scoped = mint_token_scoped(
        &secret,
        "accounting-sync",
        Some(2),
        Some(kasirmu_api::read_tiers::ACCOUNTING_PRESET),
    )
    .unwrap();
    let claims = kasirmu_api::auth::validate_token_with_secret(&scoped.token, Some(&secret))
        .await
        .unwrap();
    assert_eq!(
        claims.permissions,
        Some(vec![
            "sales:view".to_string(),
            "inventory:view".to_string(),
            "reports:view".to_string(),
        ])
    );

    let legacy = mint_token_scoped(&secret, "legacy", Some(2), None).unwrap();
    let claims = kasirmu_api::auth::validate_token_with_secret(&legacy.token, Some(&secret))
        .await
        .unwrap();
    assert_eq!(claims.permissions, None);
}

// ── Coverage slice C: refusal arms ──────────────────────────────────

/// `serves` answers only for the store the handle actually
/// serves; a bare `start` handle (unknown store) serves nothing
/// by this test, and the sync `stop` aborts the serve task.
#[tokio::test]
async fn handle_serves_and_sync_stop() {
    struct DropFlag(std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (shutdown, mut shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn({
        // Constructed before the spawn so an abort that lands
        // before the first poll still drops the flag.
        let flag = DropFlag(dropped.clone());
        async move {
            let _flag = flag;
            std::future::pending::<()>().await;
        }
    });
    let handle = LocalApiHandle {
        port: 3099,
        base_url: "http://127.0.0.1:3099/api/v1".to_string(),
        store_id: Some("store-a".to_string()),
        shutdown,
        task,
    };
    assert!(handle.serves("store-a"));
    assert!(!handle.serves("store-b"));
    assert!(!handle.serves(""));
    handle.stop();
    assert!(shutdown_rx.try_recv().is_ok(), "shutdown signalled");
    let aborted = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !dropped.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(aborted.is_ok(), "sync stop aborts the serve task");

    let (shutdown, _rx) = oneshot::channel::<()>();
    let bare = LocalApiHandle {
        port: 0,
        base_url: String::default(),
        store_id: None,
        shutdown,
        task: tokio::spawn(async {}),
    };
    assert!(
        !bare.serves("store-a"),
        "unknown serving store serves nothing"
    );
    bare.stop_async().await;
}

/// The dedicated global connection carries the same pragmas as
/// the store connections, and an unopenable path refuses naming
/// the path instead of serving against a phantom database.
#[test]
fn open_global_connection_pragmas_and_refusals() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-global-conn");
    let path = scratch.path().join("global.db");
    let conn = open_global_connection(&path).unwrap();
    let journal: String = conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    let fk: i64 = conn
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1, "foreign keys enforced");
    let busy: i64 = conn
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .unwrap();
    assert_eq!(busy, 5000);
    drop(conn);

    let missing = scratch.path().join("no-such-dir").join("global.db");
    let err = match open_global_connection(&missing) {
        Ok(_) => panic!("a global DB in a missing directory must refuse"),
        Err(e) => e,
    };
    assert!(err.contains("global.db"), "path named: {err}");
    assert!(
        open_global_connection(scratch.path()).is_err(),
        "directory refuses"
    );
}

/// The owned-connection store door returns a migrated connection
/// and the exact path it opened, agreeing with the shared wrapper.
#[test]
fn open_store_connection_roundtrip() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-store-conn");
    let manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let (conn, path) = open_store_connection(&manager, "default").unwrap();
    assert!(path.exists(), "store db file created: {}", path.display());
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1, "connection is migrated");
    drop(conn);

    let (_shared, shared_path) = open_api_store_connection(&manager, "default").unwrap();
    assert_eq!(shared_path, path, "both doors open the same store file");
}

/// Store resolution degrades, never fails: no tables at all, a
/// whitespace-padded configured id, and a blank setting all land
/// on the primary store.
#[test]
fn store_resolution_degrades_without_tables_or_blank_setting() {
    let bare = Connection::open_in_memory().unwrap();
    assert_eq!(primary_store_id(&bare), "default");
    assert!(!store_exists(&bare, "default"));
    assert_eq!(resolve_store_id(&bare), "default");

    let global = kasirmu_core::migrations::fresh_db();
    global
        .execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) \
             VALUES ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
            [],
        )
        .unwrap();
    assert!(store_exists(&global, "store-b"));
    assert!(!store_exists(&global, ""));
    assert!(!store_exists(&global, "store-c"));

    kasirmu_core::Settings::set(&global, SETTINGS_STORE, "  store-b  ").unwrap();
    assert_eq!(
        resolve_store_id(&global),
        "store-b",
        "configured id trimmed"
    );
    kasirmu_core::Settings::set(&global, SETTINGS_STORE, "   ").unwrap();
    assert_eq!(
        resolve_store_id(&global),
        "default",
        "blank setting degrades"
    );
}

/// Settings value matrix at the exact boundaries: only the
/// literal `1` enables, and the port range is inclusive.
#[test]
fn enabled_and_port_value_matrix() {
    let conn = kasirmu_core::migrations::fresh_db();
    for (raw, enabled) in [("1", true), (" 1", false), ("01", false), ("true", false)] {
        kasirmu_core::Settings::set(&conn, SETTINGS_ENABLED, raw).unwrap();
        assert_eq!(is_enabled(&conn).unwrap(), enabled, "enabled={raw:?}");
    }
    for (raw, port) in [
        (" 8080 ", 8080),
        ("1024", 1024),
        ("65535", 65535),
        ("1023", DEFAULT_PORT),
        ("65536", DEFAULT_PORT),
        ("0", DEFAULT_PORT),
    ] {
        kasirmu_core::Settings::set(&conn, SETTINGS_PORT, raw).unwrap();
        assert_eq!(resolve_port(&conn).unwrap(), port, "port={raw:?}");
    }
}

/// `bearer_claims` is the foreign-tenant guard's eyes: anything
/// that is not a valid Bearer token under this secret is `None`,
/// never an error that would change the router's 401 taxonomy.
#[tokio::test]
async fn bearer_claims_matrix() {
    let secret = "s".repeat(32);
    let token = mint_token(&secret, "guard-subject", Some(1)).unwrap().token;
    let headers_with = |value: axum::http::HeaderValue| {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(axum::http::header::AUTHORIZATION, value);
        headers
    };

    assert!(
        bearer_claims(&axum::http::HeaderMap::new(), &secret)
            .await
            .is_none()
    );
    for raw in [
        format!("Basic {token}"),
        format!("bearer {token}"),
        "Bearer not-a-token".to_string(),
        "Bearer ".to_string(),
    ] {
        let headers = headers_with(axum::http::HeaderValue::from_str(&raw).unwrap());
        assert!(
            bearer_claims(&headers, &secret).await.is_none(),
            "{raw:?} must not yield claims"
        );
    }
    // A non-UTF8 header value is not a token either.
    let headers = headers_with(axum::http::HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap());
    assert!(bearer_claims(&headers, &secret).await.is_none());

    let headers =
        headers_with(axum::http::HeaderValue::from_str(&format!("Bearer {token}")).unwrap());
    let claims = bearer_claims(&headers, &secret)
        .await
        .expect("valid bearer");
    assert_eq!(claims.sub, "guard-subject");
    assert!(
        bearer_claims(&headers, &"t".repeat(32)).await.is_none(),
        "a token under another secret yields no claims"
    );
}

/// The host guard's authority fallback and missing-host refusal,
/// end to end: an absolute-form request names its authority, and
/// an HTTP/1.0 request with no Host at all is refused by name.
#[tokio::test]
async fn host_guard_authority_fallback_and_missing_host() {
    let (dir, _scratch) = temp_image_dir("host-authority");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let handle = start(db, PathBuf::from(":memory:"), dir, "m".repeat(32), 0)
        .await
        .unwrap();
    let port = handle.port;

    let response = raw_http(
        port,
        &format!("GET http://127.0.0.1:{port}/api/v1/health HTTP/1.1\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "loopback authority served: {response}"
    );

    let response = raw_http(
        port,
        "GET http://attacker.example/api/v1/health HTTP/1.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        response.starts_with("HTTP/1.1 400") && response.contains("invalid_host"),
        "foreign authority refused: {response}"
    );

    let response = raw_http(
        port,
        "GET /api/v1/health HTTP/1.0\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        response.contains("missing_host"),
        "host-less request refused by name: {response}"
    );

    handle.stop_async().await;
}

/// Rotation faults roll back whole: inside a caller transaction,
/// and when the key revoke fails, the old secret stays persisted.
#[test]
fn rotate_secret_faults_roll_back() {
    let conn = kasirmu_core::migrations::fresh_db();
    let original = load_or_create_secret(&conn).unwrap();

    conn.execute_batch("BEGIN").unwrap();
    let err = rotate_secret(&conn).expect_err("rotation inside a transaction must refuse");
    conn.execute_batch("ROLLBACK").unwrap();
    assert!(err.contains("persisting"), "{err}");
    assert_eq!(load_or_create_secret(&conn).unwrap(), original);

    // The revoke half fails: the secret write rolls back with it,
    // so keys are never left alive under a secret the operator
    // believes they killed — nor killed under the old one.
    conn.execute(
        "INSERT INTO api_keys \
         (id, name, store_id, key_hash, key_prefix, permissions, \
          created_at, expires_at, revoked_at, last_used_at, created_by) \
         VALUES ('key-1', 'sync', 'store-a', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'kasir_abcdef', '[\"sales:view\"]', \
                 '2026-01-01T00:00:00.000Z', NULL, NULL, NULL, 'owner-1')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER refuse_api_key_revoke BEFORE UPDATE ON api_keys \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    let err = rotate_secret(&conn).expect_err("a failed revoke must fail the rotation");
    assert!(err.contains("revoking API keys"), "{err}");
    assert_eq!(
        load_or_create_secret(&conn).unwrap(),
        original,
        "failed rotation leaves the old secret persisted"
    );

    // A pre-keys database (no api_keys table) rotates cleanly
    // with nothing to revoke.
    let conn = kasirmu_core::migrations::fresh_db();
    let original = load_or_create_secret(&conn).unwrap();
    conn.execute_batch("DROP TABLE api_keys").unwrap();
    let rotated = rotate_secret(&conn).unwrap();
    assert_eq!(rotated.revoked_api_keys, 0);
    assert_ne!(rotated.secret, original);
}

/// The rotation outcome's Debug never carries the fresh secret.
#[test]
fn rotated_secret_debug_redacts() {
    let rotated = RotatedSecret {
        secret: "fresh-secret-value".to_string(),
        revoked_api_keys: 3,
    };
    let debug = format!("{rotated:?}");
    assert!(
        !debug.contains("fresh-secret-value"),
        "Debug leaked: {debug}"
    );
    assert!(debug.contains("redacted"), "{debug}");
    assert!(debug.contains('3'), "revoked count shown: {debug}");
}

/// Mint expiry floor: a zero or negative request clamps to one
/// hour at this door (the IPC mint must not issue a dead token).
#[tokio::test]
async fn mint_token_expiry_floor_is_one_hour() {
    let secret = "f".repeat(32);
    for hours in [Some(0), Some(-5)] {
        let resp = mint_token(&secret, "floor", hours).unwrap();
        let claims = kasirmu_api::auth::validate_token_with_secret(&resp.token, Some(&secret))
            .await
            .unwrap();
        assert_eq!(
            claims.exp as i64 - claims.iat as i64,
            3600,
            "hours={hours:?}"
        );
    }
    let resp = mint_token(&secret, "default", None).unwrap();
    let claims = kasirmu_api::auth::validate_token_with_secret(&resp.token, Some(&secret))
        .await
        .unwrap();
    assert_eq!(
        claims.exp as i64 - claims.iat as i64,
        DEFAULT_TOKEN_HOURS * 3600
    );
}

/// The verifier binds before it oracles: revoked/expired keys
/// bound elsewhere answer WrongStore exactly like a valid one,
/// an unknown served store refuses everything, and a broken key
/// table fails closed as Unknown (touch included).
#[test]
fn verifier_outcomes_bind_before_oracle_and_fail_closed() {
    use kasirmu_api::api_key_auth::{ApiKeyOutcome, ApiKeyVerifier as _};
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-verifier");
    let dir = scratch.path().to_path_buf();
    let (global_path, store, (live, expired, _other), live_id) = global_with_keys(&dir);
    let revoked = store
        .create(api_keys::CreateApiKey {
            name: "revoked".to_string(),
            store_id: "store-a".to_string(),
            permissions: vec!["sales:view".to_string()],
            expires_at: Some(api_keys::default_expires_at(chrono::Utc::now())),
            created_by: "owner-1".to_string(),
            now: chrono::Utc::now(),
        })
        .unwrap();
    assert!(
        store
            .revoke(&revoked.metadata.id, chrono::Utc::now())
            .unwrap()
    );

    let verifier = StoreApiKeyVerifier {
        store: Arc::new(store),
    };
    match verifier.verify(&live, Some("store-a")) {
        ApiKeyOutcome::Valid(key) => {
            assert_eq!(key.key_id, live_id);
            assert_eq!(key.name, "accounting");
            assert_eq!(key.permissions, vec!["sales:view".to_string()]);
        }
        other => panic!("valid key on its store: {other:?}"),
    }
    assert!(matches!(
        verifier.verify(&live, Some("store-b")),
        ApiKeyOutcome::WrongStore
    ));
    assert!(matches!(
        verifier.verify(&live, None),
        ApiKeyOutcome::WrongStore
    ));
    assert!(matches!(
        verifier.verify(&revoked.plaintext, Some("store-a")),
        ApiKeyOutcome::Revoked
    ));
    assert!(matches!(
        verifier.verify(&revoked.plaintext, Some("store-b")),
        ApiKeyOutcome::WrongStore
    ));
    assert!(matches!(
        verifier.verify(&expired, Some("store-a")),
        ApiKeyOutcome::Expired
    ));
    assert!(matches!(
        verifier.verify(&expired, Some("store-b")),
        ApiKeyOutcome::WrongStore
    ));
    assert!(matches!(
        verifier.verify("kasir_not-a-real-key", Some("store-a")),
        ApiKeyOutcome::Unknown
    ));
    verifier.touch(&live_id);

    // Break the key table under the verifier: verification fails
    // closed and the touch failure is swallowed, never a grant.
    let conn = Connection::open(&global_path).unwrap();
    conn.execute_batch("DROP TABLE api_keys").unwrap();
    drop(conn);
    assert!(matches!(
        verifier.verify(&live, Some("store-a")),
        ApiKeyOutcome::Unknown
    ));
    verifier.touch(&live_id);
}

/// A key mount whose global DB cannot open refuses the start
/// before binding, and the port stays free for the retry.
#[tokio::test]
async fn start_with_keys_refuses_unopenable_global_db() {
    let (dir, _scratch) = temp_image_dir("keys-unopenable");
    let probe = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));

    let err = match start_with_audit_and_keys(
        db.clone(),
        PathBuf::from(":memory:"),
        dir.join("images"),
        "k".repeat(32),
        port,
        None,
        ApiKeyMount::new(dir.join("no-such-dir").join("global.db"), "store-a"),
    )
    .await
    {
        Ok(_) => panic!("an unopenable key store must refuse the start"),
        Err(e) => e,
    };
    assert!(err.contains("opening API key store"), "{err}");

    let handle = start(
        db,
        PathBuf::from(":memory:"),
        dir.join("images"),
        "k".repeat(32),
        port,
    )
    .await
    .expect("the refused start never bound the port");
    assert_eq!(handle.port, port);
    handle.stop_async().await;
}

/// Twin of the cloud non-ASCII idempotency refusal (9f7952616), one
/// header-shape over: a request carrying the `Idempotency-Key` field
/// TWICE. The shared handler reads the field with `headers.get`, which
/// yields only the first value, so a blank first value followed by the
/// real key books the sale UNGUARDED while the client believes its
/// replay is protected - a retry then double-books money and stock.
/// An ambiguous guard key must be refused before any write, never
/// silently narrowed to whichever value happens to come first.
#[tokio::test]
async fn duplicate_idempotency_key_headers_are_refused_before_any_write() {
    let (dir, _scratch) = temp_image_dir("dup-idempotency-key");
    let db = Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()));
    let secret = "d".repeat(32);
    let handle = start(
        db.clone(),
        PathBuf::from(":memory:"),
        dir.clone(),
        secret.clone(),
        0,
    )
    .await
    .unwrap();
    let port = handle.port;
    let token = mint_token(&secret, "dup-key", Some(1)).unwrap().token;
    let body = r#"{"lines":[{"sku":"DUP-KEY-1","qty":1,"unit_price":{"minor_units":100,"currency":"IDR"}}]}"#;
    let post = |key_headers: &str| {
        format!(
            "POST /api/v1/sales HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\n{key_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    };

    // Blank first, real key second: the shape that books unguarded if
    // only the first value is read.
    let refused = raw_http(
        port,
        &post("Idempotency-Key: \r\nIdempotency-Key: dup-key-1\r\n"),
    )
    .await;
    assert!(
        refused.starts_with("HTTP/1.1 400"),
        "duplicate Idempotency-Key headers must be refused, got: {refused}"
    );
    {
        let store = db.lock().await;
        let sales: i64 = store
            .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sales, 0, "a refused ambiguous key must book nothing");
        let receipts: i64 = store
            .query_row("SELECT COUNT(*) FROM sale_idempotency", [], |r| r.get(0))
            .unwrap();
        assert_eq!(receipts, 0, "a refused ambiguous key leaves no receipt");
    }

    // Control: the same key sent once still guards - first submit
    // books, the replay answers the original sale instead of booking
    // a second one on this mount.
    let first = raw_http(port, &post("Idempotency-Key: dup-key-1\r\n")).await;
    assert!(
        first.starts_with("HTTP/1.1 201"),
        "a single key still books: {first}"
    );
    let replay = raw_http(port, &post("Idempotency-Key: dup-key-1\r\n")).await;
    assert!(
        replay.starts_with("HTTP/1.1 200"),
        "the replay answers the original sale: {replay}"
    );
    {
        let store = db.lock().await;
        let sales: i64 = store
            .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sales, 1, "guarded replay must not double-book");
    }

    handle.stop_async().await;
}
