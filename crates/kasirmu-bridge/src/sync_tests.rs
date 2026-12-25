//! Unit tests for the `kasirmu_bridge::sync` module (relocated from the desktop
//! `commands/sync_tests.rs` mount): DTO wire shapes, the settings/consent
//! contracts, and the `sync_client` loopback wire test. Pure helpers and
//! `&Connection` free functions only — no `BridgeCtx` needed.

use super::*;

use std::sync::Arc;

// ── C49: the push path CALLS the shared ordering rule ────────────
//
// The three comparator tests that used to live here are gone on purpose: the
// comparator moved to `kasirmu_core::offline::order_for_push` and is tested
// there, so re-asserting it here would be a second copy of the same test. What
// this file must prove instead is the thing the C20 slice could NOT — that
// `sync_run_scoped` actually CALLS it. Deleting the call used to leave these
// tests green, which is exactly the gap this test closes.

/// End-to-end: a LOW-priority item is enqueued FIRST, so the un-sorted read
/// puts it at the head of the batch, and the HTTP body the bridge actually
/// sends must carry the Critical item first.
///
/// This asserts the ORDER OF THE REQUEST BODY, not a sorted local vector, so it
/// fails if the call site is removed. The server is a raw loopback socket that
/// captures the pushed JSON — the same pattern the tablet's
/// `sync_run_scoped_marks_store_queue_and_leaves_global_untouched` uses, chosen
/// over a mock HTTP crate because `kasirmu-bridge` has no dev-dependency on one.
#[tokio::test]
async fn sync_run_scoped_pushes_critical_before_an_earlier_low_item() {
    use kasirmu_core::offline::SyncPriority;
    use kasirmu_core::permissions;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Fake push server: accept one request, capture the body, accept every item.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return String::new();
        };
        let mut buffer = vec![0_u8; 64 * 1024];
        let read = socket.read(&mut buffer).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buffer[..read]).to_string();
        let body =
            r#"{"results":[{"outcome":"accepted"},{"outcome":"accepted"},{"outcome":"accepted"}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
        request
    });

    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_id = "store-pin";

    // Configure sync through the PRODUCTION setter, not raw keys: `from_settings`
    // reads the typed `sync_enabled` / `sync.server_url` rows, and a hand-written
    // `sync.enabled` is simply ignored — the run then returns synced 0 and the
    // test would assert nothing.
    {
        let conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = conn.lock().unwrap();
        update_sync_settings_data(
            &db,
            &UpdateSyncSettingsArgs {
                server_url: Some(server_url.clone()),
                api_key: Some("test-jwt".into()),
                enabled: true,
            },
        )
        .unwrap();
        let store = Store::new(&db);
        store
            .enqueue_offline_priority("bulk", r#"{"n":1}"#, SyncPriority::Low)
            .unwrap();
        store
            .enqueue_offline_priority("money", r#"{"n":2}"#, SyncPriority::Critical)
            .unwrap();
        store
            .enqueue_offline_priority("catalog", r#"{"n":3}"#, SyncPriority::Normal)
            .unwrap();
    }

    let ctx = bridge.ctx();
    let result = sync_run_scoped(&ctx, &token)
        .await
        .expect("the push must reach the fake server");
    assert_eq!(result.synced, 3, "all three items are accepted");

    let request = server.await.expect("the fake server task must finish");
    let body_start = request.find("\r\n\r\n").expect("a complete HTTP request") + 4;
    let body = &request[body_start..];
    let sent: Vec<String> =
        serde_json::from_str::<Vec<kasirmu_core::offline::OfflineQueueItem>>(body)
            .expect("the push body is the item array")
            .iter()
            .map(|i| i.action.clone())
            .collect();
    assert_eq!(
        sent,
        vec!["money", "catalog", "bulk"],
        "the REQUEST BODY must carry Critical before Normal before Low — the call-site assertion the C20 slice could not make"
    );
}

/// O-H07: `sync_run_scoped` must drain large offline backlogs in bounded batches
/// (up to `DEFAULT_MAX_OUTBOX_BATCH_ITEMS` = 100 items per request) rather than
/// materializing and pushing an unbounded request body in a single HTTP request.
#[tokio::test]
async fn sync_run_scoped_drains_large_backlog_in_bounded_batches() {
    use kasirmu_core::offline::SyncPriority;
    use kasirmu_core::permissions;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut total_received = 0;
        let mut batch_sizes = Vec::new();

        while total_received < 105 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 128 * 1024];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let body_start = request.find("\r\n\r\n").expect("complete HTTP request") + 4;
            let body = &request[body_start..];
            let items: Vec<kasirmu_core::offline::OfflineQueueItem> =
                serde_json::from_str(body).expect("valid json item array");
            let count = items.len();
            batch_sizes.push(count);
            total_received += count;

            let results: Vec<_> = (0..count).map(|_| r#"{"outcome":"accepted"}"#).collect();
            let resp_body = format!(r#"{{"results":[{}]}}"#, results.join(","));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        batch_sizes
    });

    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    // `token_granting` registers its session against the literal store id
    // "store-pin" (testing.rs), and `sync_run_scoped` reads through
    // `resolve_session(token).store_id`. A test that enqueues into a DIFFERENT
    // store therefore pushes nothing: the queue it filled is never the queue
    // the command drains, so `synced` comes back 0 and the assertion reads like
    // a batching defect. It is a fixture defect -- one store id, named once.
    let store_id = "store-pin";

    {
        let conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = conn.lock().unwrap();
        update_sync_settings_data(
            &db,
            &UpdateSyncSettingsArgs {
                server_url: Some(server_url.clone()),
                api_key: Some("test-jwt".into()),
                enabled: true,
            },
        )
        .unwrap();
        let store = Store::new(&db);
        for i in 0..105 {
            store
                .enqueue_offline_priority(
                    &format!("item_{i}"),
                    r#"{"val":1}"#,
                    SyncPriority::Normal,
                )
                .unwrap();
        }
    }

    let ctx = bridge.ctx();
    let result = sync_run_scoped(&ctx, &token)
        .await
        .expect("batch drain must succeed");
    assert_eq!(
        result.synced, 105,
        "all 105 items across batches must be synced"
    );

    let batch_sizes = server.await.expect("fake server must finish");
    assert_eq!(
        batch_sizes,
        vec![100, 5],
        "O-H07: items must be sent in bounded chunks of max 100 rather than one single unbounded 105-item payload"
    );
}

#[test]
fn sync_settings_serialize() {
    let s = SyncSettingsDto {
        server_url: Some("https://sync.example.com".into()),
        has_api_key: true,
        enabled: true,
        resolved_origin: "https://license.kasir.mu".into(),
        resolved_origin_source: "main".into(),
    };
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["serverUrl"], "https://sync.example.com");
    assert_eq!(json["hasApiKey"], true);
    assert_eq!(json["enabled"], true);
    // The resolved origin is diagnostics, not a setting: it must reach the UI under
    // its camelCase keys or the settings surface cannot show which tier won.
    assert_eq!(json["resolvedOrigin"], "https://license.kasir.mu");
    assert_eq!(json["resolvedOriginSource"], "main");
}

#[test]
fn sync_settings_no_url_disabled() {
    let s = SyncSettingsDto {
        server_url: None,
        has_api_key: false,
        enabled: false,
        resolved_origin: "https://license.kasir.mu".into(),
        resolved_origin_source: "main".into(),
    };
    let json = serde_json::to_value(&s).unwrap();
    assert!(json["serverUrl"].is_null());
    assert_eq!(json["hasApiKey"], false);
    assert_eq!(json["enabled"], false);
}
// ── The probe fallback is a two-profile pair, not one debug-only test ──
//
// `LOCAL_DEV_SYNC_URL` (`sync.rs:172-173`) exists only under
// `#[cfg(debug_assertions)]`, so this case CANNOT be dropped into the release
// profile: there the fallback is deliberately absent and the same call returns
// `None` (`sync.rs:196-209`). Asserting the debug answer in release would be a
// guaranteed red, not a coverage win.
//
// What was missing was the other half. "Production must never probe a URL the
// operator did not configure" is a security property, and until this pair
// existed it had NO test at all — the only caller test was compiled out of
// exactly the profile the property is about. The release twin below pins it.
//
// Consequence for anyone totalling a run: both profiles now carry one arm of
// this pair, so **debug total − release total is 0**, not the 1 that
// `sync_tests.rs` used to account for on its own. A gap of 1 now means a real
// test is missing from one side; see `docs/plans/_done/done-todo-open-debt-program.md:111`.
#[cfg(debug_assertions)]
#[test]
fn sync_probe_falls_back_to_cloud_url_when_unconfigured() {
    // With the cloud fallback re-enabled, an unconfigured sync resolves
    // to the cloud server URL so the login-screen indicator works.
    let resolved = resolve_sync_probe_url(None, None, true);
    assert_eq!(resolved.as_deref(), Some("https://license.kasir.mu"));
    assert_eq!(
        resolve_sync_probe_url(None, Some(String::new()), true).as_deref(),
        Some("https://license.kasir.mu")
    );
    // Explicit allow_local_fallback = false still returns None (production).
    assert_eq!(resolve_sync_probe_url(None, None, false), None);
}

/// The release arm of the pair above: an unconfigured sync resolves to
/// NOTHING, even with the fallback flag set.
///
/// `allow_local_fallback` is still passed by every caller in every profile
/// (`sync.rs:193-197`), so the property under test is that release *ignores*
/// it rather than that the flag is absent — a caller that started honouring it
/// in release would make this red while leaving the debug arm green.
#[cfg(not(debug_assertions))]
#[test]
fn sync_probe_does_not_fall_back_to_cloud_url_in_release() {
    assert_eq!(
        resolve_sync_probe_url(None, None, true),
        None,
        "release must not probe a URL the operator did not configure"
    );
    assert_eq!(
        resolve_sync_probe_url(None, Some(String::new()), true),
        None,
        "an empty saved URL is unconfigured, not a fallback trigger"
    );
    // A configured URL still wins in release — this is the behaviour that
    // must survive the fallback being absent.
    assert_eq!(
        resolve_sync_probe_url(Some("https://sync.example.com".into()), None, true).as_deref(),
        Some("https://sync.example.com")
    );
}

#[test]
fn update_sync_settings_deserialize() {
    let json = r#"{"serverUrl":"https://sync.example.com","apiKey":"sk-abc123","enabled":true}"#;
    let args: UpdateSyncSettingsArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.server_url.unwrap(), "https://sync.example.com");
    assert_eq!(args.api_key.unwrap(), "sk-abc123");
    assert!(args.enabled);
}

#[test]
fn update_sync_settings_deserialize_no_key() {
    let json = r#"{"serverUrl":null,"apiKey":null,"enabled":false}"#;
    let args: UpdateSyncSettingsArgs = serde_json::from_str(json).unwrap();
    assert!(args.server_url.is_none());
    assert!(args.api_key.is_none());
    assert!(!args.enabled);
}

#[test]
fn update_sync_settings_data_clear_url_writes_empty_row() {
    // The UI sends server_url: None when the user clears the field.
    // The command must write an empty row (Some("")) rather than
    // leaving the stale URL (which would keep auto-provision from ever
    // repairing a broken URL) or deleting the row (which would make a
    // cleared + disabled install look like a fresh one and re-trigger
    // provisioning on the next debug launch). THIS app is where the
    // should_auto_provision discriminator runs, so the pin belongs
    // here, not just on the tablet twin.
    let conn = crate::testing::temp_conn();
    Settings::set_sync_server_url(&conn, "https://sync.example.com").unwrap();
    Settings::set_sync_enabled(&conn, false).unwrap();

    let args = UpdateSyncSettingsArgs {
        server_url: None,
        api_key: None,
        enabled: false,
    };
    update_sync_settings_data(&conn, &args).unwrap();

    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        Some("".into())
    );
}

/// Enabling sync without a server URL used to succeed, leaving the install in
/// a state the Settings screen calls "configured" (`enabled` is true) while the
/// daemon skips every tick because `server_url` is empty — the not-configured
/// hint is hidden too, because it requires `!enabled`. The atomic save must
/// refuse that pair rather than persist a lie.
#[test]
fn enabling_sync_without_a_server_url_is_refused() {
    let conn = crate::testing::temp_conn();
    Settings::set_sync_server_url(&conn, "https://old.example.com").unwrap();
    Settings::set_sync_enabled(&conn, false).unwrap();

    let args = UpdateSyncSettingsArgs {
        server_url: None,
        api_key: None,
        enabled: true,
    };
    let err = update_sync_settings_data(&conn, &args).unwrap_err();
    assert!(err.to_string().contains("server URL"), "got: {err}");
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://old.example.com"),
        "the refused save writes nothing"
    );
    assert!(!Settings::is_sync_enabled(&conn).unwrap());
}

/// A schemeless or whitespace target cannot be reached by the transport, so it
/// must not be enabled either (the daemon would log a transport failure every
/// tick while the Settings screen reports sync on).
#[test]
fn enabling_sync_with_an_unusable_url_is_refused() {
    let conn = crate::testing::temp_conn();

    for bad in ["sync.example.com", "   ", "ftp://sync.example.com"] {
        let args = UpdateSyncSettingsArgs {
            server_url: Some(bad.into()),
            api_key: None,
            enabled: true,
        };
        let err = update_sync_settings_data(&conn, &args).unwrap_err();
        assert!(err.to_string().contains("server URL"), "{bad:?}: {err}");
    }
    assert!(!Settings::is_sync_enabled(&conn).unwrap());

    // The same value is fine while sync stays disabled: the operator may still
    // be editing, and an unconfigured install must not be blocked from saving.
    update_sync_settings_data(
        &conn,
        &UpdateSyncSettingsArgs {
            server_url: Some("sync.example.com".into()),
            api_key: None,
            enabled: false,
        },
    )
    .unwrap();
}

#[test]
fn update_sync_settings_debug() {
    let args = UpdateSyncSettingsArgs {
        server_url: Some("https://sync.example.com".into()),
        api_key: None,
        enabled: true,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("sync.example.com"));
    assert!(debug.contains("true"));
}

#[test]
fn sync_pull_args_deserialize() {
    let json = r#"{"confirmDestructive":true}"#;
    let args: SyncPullArgs = serde_json::from_str(json).unwrap();
    assert!(args.confirm_destructive);
}

#[test]
fn sync_pull_args_deserialize_false() {
    let json = r#"{"confirmDestructive":false}"#;
    let args: SyncPullArgs = serde_json::from_str(json).unwrap();
    assert!(!args.confirm_destructive);
}

#[test]
fn sync_pull_args_missing_consent_fails() {
    // SYNC-03: a payload with no consent key must not silently
    // default to true — serde errors on the missing field.
    let result = serde_json::from_str::<SyncPullArgs>(r#"{}"#);
    assert!(
        result.is_err(),
        "missing confirm_destructive must fail deserialization"
    );
}

#[test]
fn validate_pull_consent_accepts_true() {
    let args = SyncPullArgs {
        confirm_destructive: true,
    };
    assert!(validate_pull_consent(&args).is_ok());
}

#[test]
fn validate_pull_consent_rejects_false() {
    let args = SyncPullArgs {
        confirm_destructive: false,
    };
    let err = validate_pull_consent(&args).unwrap_err();
    assert!(err.to_string().contains("confirm_destructive"));
}

#[test]
fn pull_result_serialize_no_error() {
    let r = PullResult {
        products_pulled: 10,
        tax_rates_pulled: 2,
        users_pulled: 3,
        error: None,
    };
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["products_pulled"], 10);
    assert_eq!(json["tax_rates_pulled"], 2);
    assert_eq!(json["users_pulled"], 3);
    assert!(json["error"].is_null());
}

#[test]
fn pull_result_serialize_with_error() {
    let r = PullResult {
        products_pulled: 0,
        tax_rates_pulled: 0,
        users_pulled: 0,
        error: Some("network unreachable".into()),
    };
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["products_pulled"], 0);
    assert_eq!(json["error"], "network unreachable");
}

#[test]
fn pull_result_deserialize() {
    let json = r#"{"products_pulled":5,"tax_rates_pulled":1,"users_pulled":2,"error":null}"#;
    let r: PullResult = serde_json::from_str(json).unwrap();
    assert_eq!(r.products_pulled, 5);
    assert_eq!(r.tax_rates_pulled, 1);
    assert_eq!(r.users_pulled, 2);
    assert!(r.error.is_none());
}

#[tokio::test]
async fn request_token_sends_admin_key_header_when_provided() {
    // ADR sync-auth-hardening P2: a gated server (OZ_ADMIN_KEY set)
    // only mints tokens when the request carries the matching
    // X-Admin-Key header. Pin the wire contract here.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let captured: Arc<tokio::sync::Mutex<Option<String>>> = Arc::new(tokio::sync::Mutex::new(None));
    let captured_server = captured.clone();
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buffer = vec![0_u8; 16 * 1024];
        let n = socket.read(&mut buffer).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
        *captured_server.lock().await = Some(request);
        let body = r#"{"token":{"token":"jwt-1","expires_at":null,"token_id":"u1"}}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });

    let result = sync_client::request_token(&server_url, Some("sekret")).await;
    task.await.unwrap();

    assert!(result.ok, "token request failed: {}", result.status);
    let request = captured.lock().await.clone().unwrap();
    assert!(
        request.to_ascii_lowercase().contains("x-admin-key: sekret"),
        "token request did not carry the admin key: {request}"
    );
}

// ── PostgreSQL sync settings & daemon commands ────────────────

#[test]
fn pg_sync_settings_dto_serialize_camel_case() {
    let dto = PgSyncSettingsDto {
        enabled: true,
        host: Some("db.example.com".into()),
        port: Some("5432".into()),
        dbname: Some("oz_sync".into()),
        user: Some("sync_user".into()),
        has_password: true,
        require_tls: true,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["enabled"], true);
    assert_eq!(json["host"], "db.example.com");
    assert_eq!(json["port"], "5432");
    assert_eq!(json["dbname"], "oz_sync");
    assert_eq!(json["user"], "sync_user");
    assert_eq!(json["hasPassword"], true);
    assert_eq!(json["requireTls"], true);
}

#[test]
fn update_pg_sync_settings_args_deserialize() {
    let json = r#"{"enabled":true,"host":"db.example.com","port":"5432","dbname":"oz_sync","user":"sync_user","password":"secret","requireTls":true}"#;
    let args: UpdatePgSyncSettingsArgs = serde_json::from_str(json).unwrap();
    assert!(args.enabled);
    assert_eq!(args.host.as_deref(), Some("db.example.com"));
    assert_eq!(args.port.as_deref(), Some("5432"));
    assert_eq!(args.dbname.as_deref(), Some("oz_sync"));
    assert_eq!(args.user.as_deref(), Some("sync_user"));
    assert_eq!(args.password.as_deref(), Some("secret"));
    assert_eq!(args.require_tls, Some(true));
}

#[test]
fn update_pg_sync_settings_data_roundtrip() {
    let conn = crate::testing::temp_conn();
    let args = UpdatePgSyncSettingsArgs {
        enabled: true,
        host: Some("db.example.com".into()),
        port: Some("5433".into()),
        dbname: Some("oz_sync".into()),
        user: Some("sync_user".into()),
        password: Some("secret".into()),
        require_tls: Some(true),
    };
    update_pg_sync_settings_data(&conn, &args).unwrap();

    let dto = run_get_pg_sync_settings(&conn).unwrap();
    assert!(dto.enabled);
    assert_eq!(dto.host.as_deref(), Some("db.example.com"));
    assert_eq!(dto.port.as_deref(), Some("5433"));
    assert_eq!(dto.dbname.as_deref(), Some("oz_sync"));
    assert_eq!(dto.user.as_deref(), Some("sync_user"));
    assert!(dto.has_password);
    assert!(dto.require_tls);
}

/// Enabling PG sync with no connection target used to save, and the daemon
/// then collapsed the config to `None` (the "disabled" shape) and reported a
/// clean idle tick — sync on, nothing ever attempted.
#[test]
fn enabling_pg_sync_without_a_target_is_refused() {
    let conn = crate::testing::temp_conn();
    let args = UpdatePgSyncSettingsArgs {
        enabled: true,
        host: None,
        port: None,
        dbname: None,
        user: None,
        password: None,
        require_tls: None,
    };
    let err = update_pg_sync_settings_data(&conn, &args).unwrap_err();
    assert!(err.to_string().contains("host"), "got: {err}");
    assert!(err.to_string().contains("database name"), "got: {err}");
    assert!(!run_get_pg_sync_settings(&conn).unwrap().enabled);
}

/// A port the transport cannot use must be refused at save time: the daemon's
/// `port.parse().unwrap_or(5432)` would otherwise silently retarget
/// 5432.
#[test]
fn enabling_pg_sync_with_an_invalid_port_is_refused() {
    let conn = crate::testing::temp_conn();
    for bad in ["abc", "70000", "0"] {
        let args = UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("db.example.com".into()),
            port: Some(bad.into()),
            dbname: Some("oz_sync".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: None,
        };
        let err = update_pg_sync_settings_data(&conn, &args).unwrap_err();
        assert!(err.to_string().contains("port"), "{bad:?}: {err}");
    }
    // A blank port is "use the default", not an invalid value.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("db.example.com".into()),
            port: Some("  ".into()),
            dbname: Some("oz_sync".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: None,
        },
    )
    .unwrap();
    // The same fields save fine while disabled (operator mid-edit).
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: false,
            host: Some("db.example.com".into()),
            port: Some("abc".into()),
            dbname: Some("oz_sync".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: None,
        },
    )
    .unwrap();
}

#[test]
fn update_pg_sync_settings_data_disabled_default() {
    let conn = crate::testing::temp_conn();
    let dto = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!dto.enabled);
    assert!(dto.host.is_none());
    assert!(dto.port.is_none());
    assert!(dto.dbname.is_none());
    assert!(dto.user.is_none());
    assert!(!dto.has_password);
    // TLS defaults to off, matching the historical NoTls transport.
    assert!(!dto.require_tls);
}

#[test]
fn update_pg_sync_settings_data_none_clears_optional_fields() {
    let conn = crate::testing::temp_conn();
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("db.example.com".into()),
            port: Some("5432".into()),
            dbname: Some("oz_sync".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: Some(true),
        },
    )
    .unwrap();
    // A later save with None clears the connection fields (same
    // contract as the HTTP sync URL handling).
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: false,
            host: None,
            port: None,
            dbname: None,
            user: None,
            password: None,
            require_tls: None,
        },
    )
    .unwrap();

    let dto = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!dto.enabled);
    assert!(dto.host.is_none());
    assert!(dto.port.is_none());
    assert!(dto.dbname.is_none());
    assert!(dto.user.is_none());
    // An absent require_tls is not an explicit false: a partial update
    // must preserve the stored TLS requirement, never silently strip it.
    assert!(dto.require_tls);

    // An explicit false is still honoured.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: false,
            host: None,
            port: None,
            dbname: None,
            user: None,
            password: None,
            require_tls: Some(false),
        },
    )
    .unwrap();
    assert!(!run_get_pg_sync_settings(&conn).unwrap().require_tls);
}

#[test]
fn update_pg_sync_settings_data_password_preserved_when_none() {
    let conn = crate::testing::temp_conn();
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            // Valid target: the guard refuses an enabled save with blank
            // connection fields, and this test is about the password.
            enabled: true,
            host: Some("db.example.com".into()),
            port: None,
            dbname: Some("oz_sync".into()),
            user: Some("sync_user".into()),
            password: Some("secret".into()),
            require_tls: None,
        },
    )
    .unwrap();
    // A later save without a password must keep the stored secret —
    // the UI sends None for the untouched masked field, mirroring the
    // HTTP sync API-key handling.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("db.example.com".into()),
            port: None,
            dbname: Some("oz_sync".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: Some(true),
        },
    )
    .unwrap();

    let dto = run_get_pg_sync_settings(&conn).unwrap();
    assert!(dto.has_password);
    assert!(dto.require_tls);
}

// ---------------------------------------------------------------------------
// Pre-pull backup lifecycle (the *.sync-pull-<ts>.backup.db pile).
//
// The property under test is the DISPOSITION, not the deletion: a pull that
// succeeded leaves no recovery point behind, a pull that failed leaves exactly
// one, and neither case leaves a directory of whole-database cleartext clones.
// The second property, added because the cap made it load-bearing, is SCOPE:
// one store's rotation must never reach another store's retained snapshot.
// ---------------------------------------------------------------------------

/// Unique per-test scratch directory standing in for the app-data dir that
/// holds the live databases, returned WITH the `ScratchDir` guard that owns it.
///
/// Rooted under `target/test-scratch` rather than
/// `std::env::temp_dir()` (`C:\WINDOWS\TEMP` on this project's Windows
/// machines, where an ordinary user can create but not delete -- so the fixture
/// both leaked forever and, once stale, failed its own create with
/// `os error 5`).
///
/// The guard is returned alongside the path (the `(PathBuf, ScratchDir)` shape
/// `testing::unique_store_dir` established) because the backup-rotation tests
/// below keep writing into the directory for the whole test body: a guard bound
/// here would drop on return and delete it mid-test, while the bare
/// `scratch_dir` path this replaced was never deleted at all and leaked one
/// `kasirmu-bridge-sync-backup-*` directory per case.
fn unique_backup_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-sync-backup");
    (scratch.path().to_path_buf(), scratch)
}

/// Create a file in dir and return its path.
fn touch(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, b"whole-database cleartext clone").unwrap();
    path
}

/// A store database file (store-<id>.sqlite, the manager's naming scheme).
fn store_db_in(dir: &std::path::Path, id: &str) -> std::path::PathBuf {
    touch(dir, &format!("store-{id}.sqlite"))
}

/// A pre-pull backup of store_db at timestamp, written to disk.
fn write_backup(store_db: &std::path::Path, timestamp: &str) -> std::path::PathBuf {
    let path = pre_pull_backup_path(store_db, timestamp);
    std::fs::write(&path, b"whole-database cleartext clone").unwrap();
    path
}

/// Every pre-pull backup in dir that belongs to scope_db's family.
fn family(dir: &std::path::Path, scope_db: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_pre_pull_backup(scope_db, p))
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn pre_pull_backup_is_named_after_the_store_it_clones() {
    let store = std::path::Path::new("/var/lib/oz/store-7.sqlite");
    let backup = pre_pull_backup_path(store, "20260908121212");
    assert_eq!(backup.parent(), store.parent());
    assert_eq!(
        backup.file_name().unwrap().to_string_lossy(),
        "store-7.sync-pull-20260908121212.backup.db"
    );
    // The live file is never itself a match, and neither is a WAL sibling.
    assert!(!is_pre_pull_backup(store, store));
    assert!(!is_pre_pull_backup(
        store,
        &store.with_extension("sqlite-wal")
    ));
}

#[test]
fn backup_name_matching_is_strict_enough_to_scope_by_store() {
    let store = std::path::Path::new("/var/lib/oz/store-7.sqlite");
    assert!(is_pre_pull_backup(
        store,
        &pre_pull_backup_path(store, "20260101000000")
    ));
    // Another store in the same directory is a different family.
    let other = std::path::Path::new("/var/lib/oz/store-8.sqlite");
    assert!(!is_pre_pull_backup(
        store,
        &pre_pull_backup_path(other, "20260101000000")
    ));
    assert!(is_pre_pull_backup(
        other,
        &pre_pull_backup_path(other, "20260101000000")
    ));
    // Malformed lookalikes: wrong width, non-digits, wrong suffix.
    assert!(!is_pre_pull_backup(
        store,
        &store.with_extension("sync-pull-20260101.backup.db")
    ));
    assert!(!is_pre_pull_backup(
        store,
        &store.with_extension("sync-pull-2026010100000a.backup.db")
    ));
    assert!(!is_pre_pull_backup(
        store,
        &store.with_extension("sync-pull-20260101000000.bak")
    ));
    // A store id that embeds the infix must not widen the family: the extra
    // text sits in the STEM, and the timestamp slot is still exactly 14 digits.
    let tricky = std::path::Path::new("/var/lib/oz/store-sync-pull-9.sqlite");
    assert!(is_pre_pull_backup(
        tricky,
        &pre_pull_backup_path(tricky, "20260101000000")
    ));
    assert!(!is_pre_pull_backup(
        std::path::Path::new("/var/lib/oz/store.sqlite"),
        &pre_pull_backup_path(tricky, "20260101000000")
    ));
}

#[test]
fn successful_pull_removes_the_pre_pull_backup() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    let backup = write_backup(&store, "20260908121212");
    dispose_pre_pull_backup(&main_db, &store, &backup, true);
    assert!(
        !backup.exists(),
        "a pull that did not corrupt the DB must not leave a cleartext clone behind"
    );
    assert!(
        store.exists(),
        "the live database is never a cleanup target"
    );
    assert_eq!(family(&dir, &store), Vec::<String>::new());
}

#[test]
fn failed_pull_retains_the_pre_pull_backup() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    let backup = write_backup(&store, "20260908121212");
    dispose_pre_pull_backup(&main_db, &store, &backup, false);
    assert!(
        backup.exists(),
        "the retained snapshot is the only way back from a half-applied pull"
    );
    assert_eq!(
        family(&dir, &store),
        vec!["store-7.sync-pull-20260908121212.backup.db".to_string()]
    );
}

#[test]
fn a_pile_of_pre_pull_backups_is_capped_at_the_newest_one() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    for ts in ["20260101000000", "20260102000000", "20260103000000"] {
        write_backup(&store, ts);
    }
    let current = write_backup(&store, "20260104000000");
    assert_eq!(family(&dir, &store).len(), 4);

    dispose_pre_pull_backup(&main_db, &store, &current, false);
    assert!(current.exists());
    assert_eq!(
        family(&dir, &store),
        vec!["store-7.sync-pull-20260104000000.backup.db".to_string()],
        "one retained pre-pull backup per database, not one per pull"
    );
}

#[test]
fn a_successful_pull_also_sweeps_orphans_from_earlier_failures() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    write_backup(&store, "20260101000000");
    write_backup(&store, "20260102000000");
    let current = write_backup(&store, "20260103000000");

    dispose_pre_pull_backup(&main_db, &store, &current, true);
    assert_eq!(
        family(&dir, &store),
        vec!["store-7.sync-pull-20260102000000.backup.db".to_string()],
        "at most one recovery point survives, and it is the newest orphan"
    );
}

/// THE CROSS-STORE CASE. Before the backup was named after the store it
/// clones, every store's snapshots shared the main database's name family, so
/// the cap that bounds the pile could also delete store A's retained recovery
/// point while servicing store B. Two stores, each holding a snapshot from a
/// failed pull: neither one's next pull may touch the other's.
#[test]
fn two_stores_do_not_rotate_each_other_out() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store_a = store_db_in(&dir, "a");
    let store_b = store_db_in(&dir, "b");

    // A's pull failed an hour ago; its snapshot is A's only recovery point.
    let a_retained = write_backup(&store_a, "20260105120000");
    // B has two older orphans plus a pull that is failing right now.
    write_backup(&store_b, "20260105100000");
    write_backup(&store_b, "20260105110000");
    let b_current = write_backup(&store_b, "20260105120030");

    // B's failed pull: B rotates itself down to one copy...
    dispose_pre_pull_backup(&main_db, &store_b, &b_current, false);
    // ...and A's snapshot is untouched, despite being OLDER than everything B
    // just deleted. That is the regression this test pins.
    assert!(
        a_retained.exists(),
        "a sweep for store B deleted store A's retained recovery point"
    );
    assert_eq!(
        family(&dir, &store_a),
        vec!["store-a.sync-pull-20260105120000.backup.db".to_string()]
    );
    assert_eq!(
        family(&dir, &store_b),
        vec!["store-b.sync-pull-20260105120030.backup.db".to_string()]
    );

    // And the other direction: A's next pull succeeds, deleting that pull's
    // own copy and leaving B's survivor alone. A's earlier retained snapshot
    // is what the one-copy budget is for, so it stays.
    let a_next = write_backup(&store_a, "20260106090000");
    dispose_pre_pull_backup(&main_db, &store_a, &a_next, true);
    assert!(!a_next.exists(), "A's own superseded copy should be gone");
    assert!(
        b_current.exists(),
        "a sweep for store A deleted store B's retained recovery point"
    );
    assert_eq!(
        family(&dir, &store_a),
        vec!["store-a.sync-pull-20260105120000.backup.db".to_string()]
    );
    assert_eq!(
        family(&dir, &store_b),
        vec!["store-b.sync-pull-20260105120030.backup.db".to_string()]
    );
}

/// The old builds named every snapshot after the shell's main database, for
/// every store. Those files carry no store identity, so they are not a
/// recovery point for anything and are swept outright rather than capped.
#[test]
fn legacy_main_named_backups_are_swept_by_the_next_pull() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    let legacy: Vec<std::path::PathBuf> = ["20260101000000", "20260102000000", "20260103000000"]
        .iter()
        .map(|ts| touch(&dir, &format!("kasir.sync-pull-{ts}.backup.db")))
        .collect();
    // This store's own retained copy from a failed pull under the NEW scheme.
    let a_retained = write_backup(&store, "20260104000000");

    let current = write_backup(&store, "20260105000000");
    dispose_pre_pull_backup(&main_db, &store, &current, true);

    for old in &legacy {
        assert!(!old.exists(), "the legacy pile must be swept, not kept");
    }
    assert!(
        a_retained.exists(),
        "sweeping legacy names is not licence to sweep a store family"
    );
    assert_eq!(
        family(&dir, &store),
        vec!["store-7.sync-pull-20260104000000.backup.db".to_string()]
    );
    assert_eq!(family(&dir, &main_db), Vec::<String>::new());
}

/// If an install's main database were itself named store-<id>.sqlite, the
/// legacy family and the store family are the same family — and the legacy
/// sweep runs with a budget of zero and no protected file. Without the
/// stem guard it would therefore delete the very snapshot this pull failed
/// into and is retaining. The store cap still applies, so the family ends at
/// one copy, not zero.
#[test]
fn the_legacy_sweep_stands_down_when_the_stems_coincide() {
    let (dir, _scratch) = unique_backup_dir();
    let store = store_db_in(&dir, "7");
    let main_db = store.clone(); // pathological: main DB *is* this store DB
    let retained = write_backup(&store, "20260104000000");
    let current = write_backup(&store, "20260105000000");

    dispose_pre_pull_backup(&main_db, &store, &current, false);
    assert!(
        current.exists(),
        "the coincident legacy sweep deleted the copy this failed pull is retaining"
    );
    assert!(
        !retained.exists(),
        "the ordinary per-store cap still applies to the shared family"
    );
    assert_eq!(
        family(&dir, &store),
        vec!["store-7.sync-pull-20260105000000.backup.db".to_string()]
    );
}

#[test]
fn rotation_never_touches_files_that_are_not_pre_pull_backups() {
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    let other_db = touch(&dir, "warehouse.db");
    let other_backup = touch(&dir, "warehouse.sync-pull-20260102000000.backup.db");
    let operator_backup = touch(&dir, "warehouse.backup.db");
    let wal = touch(&dir, "store-7.sqlite-wal");
    let lookalike = touch(&dir, "store-7.sync-pull-20260102000000.notes.txt");
    let stale = write_backup(&store, "20260102000000");

    dispose_pre_pull_backup(&main_db, &store, &stale, true);

    assert!(
        !stale.exists(),
        "only this database's pre-pull backups are pruned"
    );
    for kept in [
        &store,
        &other_db,
        &other_backup,
        &operator_backup,
        &wal,
        &lookalike,
    ] {
        assert!(kept.exists(), "cleanup must not delete {kept:?}");
    }
}

#[test]
fn disposal_survives_a_missing_or_unlistable_directory() {
    // A backup that was already removed (or never created because the pull
    // failed before Phase 3) must not turn into a second error, and a db path
    // with no readable parent must not panic.
    let (dir, _scratch) = unique_backup_dir();
    let main_db = touch(&dir, "kasir.db");
    let store = store_db_in(&dir, "7");
    let gone = pre_pull_backup_path(&store, "20260101000000");
    dispose_pre_pull_backup(&main_db, &store, &gone, true);
    dispose_pre_pull_backup(&main_db, &store, &gone, false);
    let nowhere = std::path::Path::new("/nonexistent-kasirmu-bridge-dir/store-7.sqlite");
    dispose_pre_pull_backup(
        nowhere,
        nowhere,
        &pre_pull_backup_path(nowhere, "20260101000000"),
        false,
    );
    assert_eq!(
        prune_pre_pull_backups(nowhere, 1, None),
        Vec::<std::path::PathBuf>::new()
    );
}

#[tokio::test]
async fn store_linked_terminal_ignores_unissued_or_none() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();

    // None terminal
    assert!(!store_linked_terminal(&ctx, None).await.unwrap());

    // Unissued terminal
    let unissued = kasirmu_core::desktop_link::TerminalCredential {
        issued: false,
        terminal_id: None,
        device_secret: None,
        reason: Some("sync service unreachable".to_string()),
    };
    assert!(!store_linked_terminal(&ctx, Some(&unissued)).await.unwrap());
}

#[tokio::test]
async fn store_linked_terminal_stores_credentials_and_enables_sync() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();

    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-device-123".to_string()),
        device_secret: Some("sec-abc-xyz".to_string()),
        reason: None,
    };

    let stored = store_linked_terminal(&ctx, Some(&cred)).await.unwrap();
    assert!(stored);

    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("term-device-123")
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("sec-abc-xyz")
    );
    assert!(Settings::is_sync_enabled(&conn).unwrap());
}

#[tokio::test]
async fn store_linked_terminal_mints_token_when_server_url_configured() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0_u8; 4096];
            let _ = socket.read(&mut buffer).await;
            let body = r#"{"token":{"token":"jwt-token-minted-xyz"}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let conn = ctx.lock_global().await;
        Settings::set_sync_server_url(&conn, &server_url).unwrap();
    }

    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-device-789".to_string()),
        device_secret: Some("sec-pass-789".to_string()),
        reason: None,
    };

    let stored = store_linked_terminal(&ctx, Some(&cred)).await.unwrap();
    assert!(stored);

    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-token-minted-xyz")
    );
    assert!(Settings::is_sync_enabled(&conn).unwrap());
}

/// A pasted URL that arrives with whitespace validates (the guard trims before
/// checking) but used to be STORED verbatim, so `format!("{base}/api/sync/push")`
/// produced a URL reqwest refuses on every cycle: the Settings screen says
/// configured, the daemon fails forever, and the pasted string is what the
/// field shows back — nothing tells the operator the space is the cause.
/// The storage boundary has to keep the URL the guard actually approved.
#[test]
fn a_padded_server_url_is_stored_trimmed() {
    let conn = crate::testing::temp_conn();
    let args = UpdateSyncSettingsArgs {
        server_url: Some("  https://sync.example.com/  ".into()),
        api_key: None,
        enabled: true,
    };
    update_sync_settings_data(&conn, &args).unwrap();

    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        Some("https://sync.example.com/".into()),
        "the stored target must be the trimmed one the validator approved"
    );
}

/// The debug health probe resolves the same stored string; padding there makes
/// every probe a malformed-URL failure, so the indicator stays red on a target
/// that is actually reachable.
#[test]
fn the_probe_url_is_trimmed_before_use() {
    assert_eq!(
        resolve_sync_probe_url(Some(" https://sync.example.com ".into()), None, false),
        Some("https://sync.example.com".to_string())
    );
    assert_eq!(
        resolve_sync_probe_url(None, Some("\thttps://saved.example.com\n".into()), false),
        Some("https://saved.example.com".to_string())
    );
}

/// The PG twin of `SYNC-PADDED-URL-STORED-VERBATIM-01`. `validate_pg_target`
/// trims before it checks presence and before it parses the port, so a pasted
/// `" db.example.com "` / `" 5432 "` passes the guard — and the writer used to
/// store both verbatim. The daemon then hands those strings to the transport as
/// the connection target, so the install reads "PostgreSQL sync enabled",
/// fails every attempt against a host with a leading space, and the field shows
/// the padding back with nothing naming it as the cause. Port is worse: the
/// transport parses it as a number, so any surrounding whitespace is a
/// permanent parse failure on a value the guard already accepted.
#[test]
fn a_padded_pg_target_is_stored_trimmed() {
    let conn = crate::testing::temp_conn();
    let args = UpdatePgSyncSettingsArgs {
        enabled: true,
        host: Some("  db.example.com ".into()),
        port: Some(" 5432\n".into()),
        dbname: Some("\tkasirmu ".into()),
        user: Some(" kasirmu_user  ".into()),
        password: Some("secret".into()),
        require_tls: Some(false),
    };
    update_pg_sync_settings_data(&conn, &args).unwrap();

    assert_eq!(
        Settings::get_pg_sync_host(&conn).unwrap().as_deref(),
        Some("db.example.com")
    );
    assert_eq!(
        Settings::get_pg_sync_port(&conn).unwrap().as_deref(),
        Some("5432")
    );
    assert_eq!(
        Settings::get_pg_sync_dbname(&conn).unwrap().as_deref(),
        Some("kasirmu")
    );
    assert_eq!(
        Settings::get_pg_sync_user(&conn).unwrap().as_deref(),
        Some("kasirmu_user")
    );
    // A password is a secret, not a target: it is stored byte-for-byte, because
    // trimming it would silently change a credential.
    assert_eq!(
        Settings::get_pg_sync_password(&conn).unwrap().as_deref(),
        Some("secret")
    );
}

// ── Slice 11: scoped sync doors (refusal / CRUD / conflicts) ────────

#[tokio::test]
async fn slice11_sync_scoped_doors_refuse_invalid_session() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let bad = "slice11-bogus-token";

    assert!(matches!(
        get_sync_settings_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_sync_settings_scoped(
            &ctx,
            bad,
            UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.com".into()),
                api_key: None,
                enabled: true,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_pg_sync_settings_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_pg_sync_settings_scoped(
            &ctx,
            bad,
            UpdatePgSyncSettingsArgs {
                enabled: false,
                host: None,
                port: None,
                dbname: None,
                user: None,
                password: None,
                require_tls: None,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        request_sync_token_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_sync_plan_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        test_sync_connection_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        sync_run_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        sync_pull_scoped(
            &ctx,
            bad,
            SyncPullArgs {
                confirm_destructive: true
            },
            Path::new("/tmp/slice11-main.db"),
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        settings_changed_sink_scoped(&ctx, bad, "sync.enabled", Some("true".into())).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_sync_conflicts_scoped(&ctx, bad, ListSyncConflictsArgs::default()).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        resolve_sync_conflict_scoped(
            &ctx,
            bad,
            ResolveSyncConflictArgs {
                id: "conf-1".into(),
                resolution: "local".into(),
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice11_sync_manage_gate_is_exact_and_unconfigured_doors_answer() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    // A real grant of a DIFFERENT permission: if any door below swapped
    // its gate to products:read (or dropped it), this token would pass.
    let other = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    // Unconfigured answers come first, before any URL is saved: token
    // and plan must report not-configured, never mint or fetch.
    let token = request_sync_token_scoped(&ctx, &manage).await.unwrap();
    assert!(!token.ok);
    assert!(token.token.is_none());
    assert!(token.status.contains("No server URL"), "{}", token.status);
    let plan = get_sync_plan_scoped(&ctx, &manage).await.unwrap();
    assert!(!plan.ok);
    assert!(plan.plan.is_none());
    assert!(plan.status.contains("not configured"), "{}", plan.status);
    let run = sync_run_scoped(&ctx, &manage).await.unwrap();
    assert_eq!((run.synced, run.failed, run.plan_required), (0, 0, false));
    assert!(
        run.error
            .as_deref()
            .is_some_and(|e| e.contains("not configured")),
        "{run:?}"
    );
    let pull = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        Path::new("/tmp/slice11-main.db"),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            pull.products_pulled,
            pull.tax_rates_pulled,
            pull.users_pulled
        ),
        (0, 0, 0)
    );
    assert!(
        pull.error
            .as_deref()
            .is_some_and(|e| e.contains("not configured")),
        "{pull:?}"
    );
    // No server configured in the global DB: conflict doors answer
    // empty / not-resolved rather than erroring.
    assert!(
        list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !resolve_sync_conflict_scoped(
            &ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-1".into(),
                resolution: "local".into(),
            },
        )
        .await
        .unwrap()
    );

    // Point the scoped probe at a closed loopback port so the manage
    // token exercises the probe without leaving the machine; sync
    // stays disabled, so run/pull/plan above keep their shape.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        update_sync_settings_data(
            &db,
            &UpdateSyncSettingsArgs {
                server_url: Some("http://127.0.0.1:1".into()),
                api_key: None,
                enabled: false,
            },
        )
        .unwrap();
    }
    let probe = test_sync_connection_scoped(&ctx, &manage).await.unwrap();
    assert!(
        !probe.ok,
        "closed loopback port must not probe ok: {probe:?}"
    );
    assert!(probe.auth.is_none(), "no stored key, no auth verdict");

    // The other-permission token is denied at every gated door.
    assert!(matches!(
        update_sync_settings_scoped(
            &ctx,
            &other,
            UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.com".into()),
                api_key: None,
                enabled: true,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_pg_sync_settings_scoped(
            &ctx,
            &other,
            UpdatePgSyncSettingsArgs {
                enabled: false,
                host: None,
                port: None,
                dbname: None,
                user: None,
                password: None,
                require_tls: None,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        request_sync_token_scoped(&ctx, &other).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_sync_plan_scoped(&ctx, &other).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        test_sync_connection_scoped(&ctx, &other).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        sync_run_scoped(&ctx, &other).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        sync_pull_scoped(
            &ctx,
            &other,
            SyncPullArgs {
                confirm_destructive: true
            },
            Path::new("/tmp/slice11-main.db"),
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_sync_conflicts_scoped(&ctx, &other, ListSyncConflictsArgs::default()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        resolve_sync_conflict_scoped(
            &ctx,
            &other,
            ResolveSyncConflictArgs {
                id: "conf-1".into(),
                resolution: "local".into(),
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn slice11_sync_settings_scoped_crud_and_validation_refusals() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let other = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    let initial = get_sync_settings_scoped(&ctx, &manage).await.unwrap();
    assert!(initial.server_url.is_none());
    assert!(!initial.has_api_key);
    assert!(!initial.enabled);
    assert!(!initial.resolved_origin.is_empty());
    assert!(!initial.resolved_origin_source.is_empty());
    // The two settings reads are deliberately ungated (key/password
    // reduced to presence bools): a non-manage session still reads.
    assert!(get_sync_settings_scoped(&ctx, &other).await.is_ok());
    assert!(get_pg_sync_settings_scoped(&ctx, &other).await.is_ok());
    // The settings-changed sink authenticates, then no-ops.
    settings_changed_sink_scoped(&ctx, &other, "anything", None)
        .await
        .unwrap();

    update_sync_settings_scoped(
        &ctx,
        &manage,
        UpdateSyncSettingsArgs {
            server_url: Some(" https://sync.example.com ".into()),
            api_key: Some("key-1".into()),
            enabled: true,
        },
    )
    .await
    .unwrap();
    let saved = get_sync_settings_scoped(&ctx, &manage).await.unwrap();
    assert_eq!(
        saved.server_url.as_deref(),
        Some("https://sync.example.com")
    );
    assert!(saved.has_api_key);
    assert!(saved.enabled);

    // Enabling with no URL through the scoped door refuses and the
    // previously saved target survives untouched.
    let err = update_sync_settings_scoped(
        &ctx,
        &manage,
        UpdateSyncSettingsArgs {
            server_url: None,
            api_key: None,
            enabled: true,
        },
    )
    .await
    .expect_err("enabled without URL must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let after = get_sync_settings_scoped(&ctx, &manage).await.unwrap();
    assert_eq!(
        after.server_url.as_deref(),
        Some("https://sync.example.com")
    );
    assert!(after.enabled);

    // PG settings round-trip through the scoped doors.
    update_pg_sync_settings_scoped(
        &ctx,
        &manage,
        UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("db.example.com".into()),
            port: Some("5433".into()),
            dbname: Some("kasirmu".into()),
            user: Some("sync_user".into()),
            password: Some("secret".into()),
            require_tls: Some(true),
        },
    )
    .await
    .unwrap();
    let pg = get_pg_sync_settings_scoped(&ctx, &manage).await.unwrap();
    assert!(pg.enabled);
    assert_eq!(pg.host.as_deref(), Some("db.example.com"));
    assert_eq!(pg.port.as_deref(), Some("5433"));
    assert!(pg.has_password);
    assert!(pg.require_tls);

    // A bad port refuses at the scoped door and changes nothing.
    let err = update_pg_sync_settings_scoped(
        &ctx,
        &manage,
        UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("other.example.com".into()),
            port: Some("70000".into()),
            dbname: Some("kasirmu".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: None,
        },
    )
    .await
    .expect_err("out-of-range PG port must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let pg = get_pg_sync_settings_scoped(&ctx, &manage).await.unwrap();
    assert_eq!(pg.host.as_deref(), Some("db.example.com"));
    assert_eq!(pg.port.as_deref(), Some("5433"));
    assert!(
        pg.require_tls,
        "absent require_tls preserves the stored flag"
    );

    // The unscoped global writer shares the same validation.
    update_sync_settings(
        &ctx,
        UpdateSyncSettingsArgs {
            server_url: Some("https://global.example.com".into()),
            api_key: None,
            enabled: true,
        },
    )
    .await
    .unwrap();
    let err = update_sync_settings(
        &ctx,
        UpdateSyncSettingsArgs {
            server_url: Some("ftp://global.example.com".into()),
            api_key: None,
            enabled: true,
        },
    )
    .await
    .expect_err("non-http global target must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let global = ctx.lock_global().await;
    assert_eq!(
        Settings::get_sync_server_url(&global).unwrap().as_deref(),
        Some("https://global.example.com")
    );
}

#[tokio::test]
async fn slice11_sync_pull_consent_gate_order() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let other = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    // Consent is checked before the unconfigured answer: a manage
    // caller without consent gets the Invalid refusal, not a pull
    // result that looks like a completed no-op.
    let err = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: false,
        },
        Path::new("/tmp/slice11-main.db"),
    )
    .await
    .expect_err("pull without consent must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("confirm_destructive")),
        "{err:?}"
    );
    // Permission precedes consent: the denied caller learns nothing
    // about the consent shape.
    assert!(matches!(
        sync_pull_scoped(
            &ctx,
            &other,
            SyncPullArgs {
                confirm_destructive: false
            },
            Path::new("/tmp/slice11-main.db"),
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[test]
fn slice11_sync_conflict_outcome_mapping_refusals() {
    use reqwest::StatusCode;

    assert!(conflict_list_http_outcome(StatusCode::OK, "{}").is_ok());
    assert!(conflict_list_http_outcome(StatusCode::NO_CONTENT, "").is_ok());
    // Only a 403 carrying plan_required is the subscription refusal.
    let err = conflict_list_http_outcome(StatusCode::FORBIDDEN, r#"{"error":"plan_required"}"#)
        .expect_err("plan gate must refuse");
    assert!(
        matches!(&err, BridgeError::Core { message, .. } if message.contains("paid plan")),
        "{err:?}"
    );
    for (status, body) in [
        (StatusCode::FORBIDDEN, r#"{"error":"forbidden"}"#),
        (StatusCode::INTERNAL_SERVER_ERROR, "plan_required"),
        (StatusCode::UNAUTHORIZED, ""),
    ] {
        let err = conflict_list_http_outcome(status, body).expect_err("refusal must surface");
        assert!(
            matches!(&err, BridgeError::Internal(msg) if msg.contains(&status.as_u16().to_string())),
            "{status}: {err:?}"
        );
    }

    assert!(conflict_resolve_outcome(StatusCode::OK).unwrap());
    assert!(conflict_resolve_outcome(StatusCode::NO_CONTENT).unwrap());
    assert!(!conflict_resolve_outcome(StatusCode::NOT_FOUND).unwrap());
    for status in [StatusCode::FORBIDDEN, StatusCode::INTERNAL_SERVER_ERROR] {
        let err = conflict_resolve_outcome(status).expect_err("refusal must surface");
        assert!(matches!(err, BridgeError::Internal(_)), "{status}: {err:?}");
    }

    // Wire shapes: omitted filters mean every status/severity; a
    // resolve without its decision does not deserialize.
    let args: ListSyncConflictsArgs = serde_json::from_str("{}").unwrap();
    assert!(args.status.is_none() && args.severity.is_none());
    let args: ListSyncConflictsArgs =
        serde_json::from_str(r#"{"status":"open","severity":"high"}"#).unwrap();
    assert_eq!(args.status.as_deref(), Some("open"));
    assert_eq!(args.severity.as_deref(), Some("high"));
    assert!(
        serde_json::from_str::<ResolveSyncConflictArgs>(r#"{"id":"conf-1"}"#).is_err(),
        "resolution is required"
    );
}

#[tokio::test]
async fn slice11_sync_conflicts_loopback_list_resolve_and_refusals() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Four sequential answers: list ok, resolve ok, list plan-gated,
    // resolve unknown. Captures each request for path/auth/body pins.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let responses: [(u16, &str, String); 4] = [
            (
                200,
                "OK",
                r#"{"conflicts":[{"id":"conf-1","entity_type":"stock.adjusted","entity_id":"p1","local_terminal_id":"term-a","local_vector":"{}","remote_vector":"{}","local_payload":"{\"qty\":1}","remote_payload":"{\"qty\":2}","severity":"high","status":"open","resolution":null,"resolved_by":null,"resolved_at":null,"created_at":"2026-01-01T00:00:00Z"}]}"#
                    .to_string(),
            ),
            (200, "OK", "{}".to_string()),
            (403, "Forbidden", r#"{"error":"plan_required"}"#.to_string()),
            (404, "Not Found", "{}".to_string()),
        ];
        let mut requests = Vec::new();
        for (code, reason, body) in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut raw = Vec::new();
            let mut buf = vec![0_u8; 8192];
            loop {
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw);
                if let Some(split) = text.find("\r\n\r\n") {
                    let content_length = text[..split]
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if text.len() >= split + 4 + content_length {
                        break;
                    }
                }
            }
            requests.push(String::from_utf8_lossy(&raw).into_owned());
            let response = format!(
                "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        requests
    });

    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        // Conflict credentials come from the global DB on this ctx.
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &server_url).unwrap();
        Settings::set_sync_api_key(&global, "conflict-key").unwrap();
    }

    let conflicts = list_sync_conflicts_scoped(
        &ctx,
        &manage,
        ListSyncConflictsArgs {
            status: Some("open".into()),
            severity: Some("high".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].id, "conf-1");
    assert_eq!(conflicts[0].entity_type, "stock.adjusted");
    assert_eq!(conflicts[0].severity, "high");
    assert!(conflicts[0].resolution.is_none());

    assert!(
        resolve_sync_conflict_scoped(
            &ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-1".into(),
                resolution: "local".into(),
            },
        )
        .await
        .unwrap()
    );

    let err = list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("plan-gated list must refuse as subscription");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    assert!(
        !resolve_sync_conflict_scoped(
            &ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-gone".into(),
                resolution: "remote".into(),
            },
        )
        .await
        .unwrap(),
        "404 is not-resolved, not an error"
    );

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 4);
    assert!(
        requests[0].starts_with("GET /api/sync/conflicts?status=open&severity=high "),
        "{}",
        requests[0]
    );
    assert!(
        requests[0]
            .to_ascii_lowercase()
            .contains("authorization: bearer conflict-key"),
        "{}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("POST /api/sync/conflicts/conf-1/resolve "),
        "{}",
        requests[1]
    );
    assert!(
        requests[1].contains(r#""resolution":"local""#),
        "{}",
        requests[1]
    );
}

#[test]
fn slice11_sync_probe_and_target_validation_edges() {
    // Candidate wins over saved; a blank candidate falls through to
    // the saved URL; both blank with no fallback resolves to nothing.
    assert_eq!(
        resolve_sync_probe_url(
            Some("https://candidate.example.com".into()),
            Some("https://saved.example.com".into()),
            false,
        )
        .as_deref(),
        Some("https://candidate.example.com")
    );
    assert_eq!(
        resolve_sync_probe_url(
            Some("   ".into()),
            Some("https://saved.example.com".into()),
            false,
        )
        .as_deref(),
        Some("https://saved.example.com")
    );
    assert_eq!(
        resolve_sync_probe_url(Some(String::new()), Some("  ".into()), false),
        None
    );

    // Disabled saves anything (operator mid-edit); enabled requires
    // an absolute http(s) URL with something after the scheme.
    assert!(validate_sync_target(None, false).is_ok());
    assert!(validate_sync_target(Some("not a url"), false).is_ok());
    assert!(validate_sync_target(Some("http://host"), true).is_ok());
    assert!(validate_sync_target(Some(" https://host "), true).is_ok());
    for bad in [
        None,
        Some(""),
        Some("   "),
        Some("http://"),
        Some("https://"),
        Some("ftp://host"),
    ] {
        let err = validate_sync_target(bad, true).expect_err("unusable enabled target");
        assert!(matches!(err, BridgeError::Invalid(_)), "{bad:?}: {err:?}");
    }

    // PG target: a single missing field names itself; whitespace is
    // missing, not a host.
    let conn = crate::testing::temp_conn();
    for (host, dbname, user) in [
        (Some("  "), Some("kasirmu"), Some("sync_user")),
        (Some("db.example.com"), None, Some("sync_user")),
        (Some("db.example.com"), Some("kasirmu"), Some("")),
    ] {
        let err = update_pg_sync_settings_data(
            &conn,
            &UpdatePgSyncSettingsArgs {
                enabled: true,
                host: host.map(str::to_string),
                port: None,
                dbname: dbname.map(str::to_string),
                user: user.map(str::to_string),
                password: None,
                require_tls: None,
            },
        )
        .expect_err("incomplete PG target must refuse");
        assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    }
    assert!(!run_get_pg_sync_settings(&conn).unwrap().enabled);
}

#[tokio::test]
async fn slice11_store_linked_terminal_issued_without_halves_refuses() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    for cred in [
        kasirmu_core::desktop_link::TerminalCredential {
            issued: true,
            terminal_id: Some("term-1".into()),
            device_secret: None,
            reason: None,
        },
        kasirmu_core::desktop_link::TerminalCredential {
            issued: true,
            terminal_id: None,
            device_secret: Some("secret".into()),
            reason: None,
        },
    ] {
        let err = store_linked_terminal(&ctx, Some(&cred))
            .await
            .expect_err("issued credential missing a half must refuse");
        assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
    }
    let global = ctx.lock_global().await;
    assert!(
        !Settings::is_sync_enabled(&global).unwrap(),
        "a refused credential must not enable sync"
    );
}
