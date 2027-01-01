//! Unit tests for the `kasirmu_bridge::sync` module (relocated from the desktop
//! `commands/sync_tests.rs` mount): DTO wire shapes, the settings/consent
//! contracts, and the `sync_client` loopback wire test. Pure helpers and
//! `&Connection` free functions only — no `BridgeCtx` needed.

use super::*;

use std::sync::Arc;

// ── Fake-server request reader ────────────────────────────────────
//
// Every loopback server in this file reads its request through this
// helper. A single socket `read()` is not a request: TCP may deliver
// the headers and body in separate segments (the large-backlog push
// flaked exactly that way — one 16 KiB read, a body cut mid-string,
// and a JSON parse failure in the fake server rather than the code
// under test). The reader therefore waits until the header block is
// complete AND the declared body has fully arrived — Content-Length
// bytes, or the terminating chunk for a chunked body — before the
// server answers. EOF or a stalled peer returns what arrived, so a
// genuinely incomplete request fails the test's own assertions on
// the captured bytes instead of hanging the suite.

/// Whether `raw` holds one complete HTTP request: a terminated
/// header block plus its whole declared body.
fn http_request_complete(raw: &[u8]) -> bool {
    let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let headers = String::from_utf8_lossy(&raw[..split]);
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in headers.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.trim().eq_ignore_ascii_case("content-length") && content_length.is_none() {
            // An unparsable length can never be satisfied by counting;
            // only EOF (the caller closing) ends such a request.
            let Ok(parsed) = value.parse::<usize>() else {
                return false;
            };
            content_length = Some(parsed);
        } else if name.trim().eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
    }
    let body = &raw[split + 4..];
    if chunked {
        return chunked_body_complete(body);
    }
    body.len() >= content_length.unwrap_or(0)
}

/// Whether a chunked body ends with its terminating zero chunk
/// (trailers, if any, closed by the final empty line).
fn chunked_body_complete(body: &[u8]) -> bool {
    let mut pos = 0;
    loop {
        let Some(line_end) = body[pos..].windows(2).position(|w| w == b"\r\n") else {
            return false;
        };
        let size_line = String::from_utf8_lossy(&body[pos..pos + line_end]);
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let Ok(size) = usize::from_str_radix(size_text, 16) else {
            return false;
        };
        pos += line_end + 2;
        if size == 0 {
            let trailers = &body[pos..];
            return trailers.starts_with(b"\r\n") || trailers.windows(4).any(|w| w == b"\r\n\r\n");
        }
        if body.len() < pos + size + 2 || &body[pos + size..pos + size + 2] != b"\r\n" {
            return false;
        }
        pos += size + 2;
    }
}

/// Read one complete HTTP request from a fake-server socket.
async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;

    let mut raw = Vec::new();
    let mut buf = [0_u8; 8192];
    while !http_request_complete(&raw) {
        match tokio::time::timeout(std::time::Duration::from_secs(30), socket.read(&mut buf)).await
        {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
            Ok(Ok(n)) => raw.extend_from_slice(&buf[..n]),
        }
    }
    String::from_utf8_lossy(&raw).into_owned()
}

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
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    // Fake push server: accept one request, capture the body, accept every item.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return String::default();
        };
        let request = read_http_request(&mut socket).await;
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
    use tokio::io::AsyncWriteExt;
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
            let request = read_http_request(&mut socket).await;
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
    assert_eq!(json["hasApiKey"].as_bool(), Some(true));
    assert_eq!(json["enabled"].as_bool(), Some(true));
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
    assert_eq!(json["hasApiKey"].as_bool(), Some(false));
    assert_eq!(json["enabled"].as_bool(), Some(false));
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
        resolve_sync_probe_url(None, Some(String::default()), true).as_deref(),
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
        resolve_sync_probe_url(None, Some(String::default()), true),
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
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let captured: Arc<tokio::sync::Mutex<Option<String>>> = Arc::new(tokio::sync::Mutex::new(None));
    let captured_server = captured.clone();
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let request = read_http_request(&mut socket).await;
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
    assert_eq!(json["enabled"].as_bool(), Some(true));
    assert_eq!(json["host"], "db.example.com");
    assert_eq!(json["port"], "5432");
    assert_eq!(json["dbname"], "oz_sync");
    assert_eq!(json["user"], "sync_user");
    assert_eq!(json["hasPassword"].as_bool(), Some(true));
    assert_eq!(json["requireTls"].as_bool(), Some(true));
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

/// Blank is unconfigured: a whitespace-only stored PG password must
/// not report `has_password`, the same verdict `gateway_status`
/// gives a whitespace gateway key. A padded real password counts.
#[test]
fn pg_sync_whitespace_password_reads_unconfigured() {
    let conn = crate::testing::temp_conn();
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('pg_sync.password', '   ')",
        [],
    )
    .unwrap();
    assert!(
        !run_get_pg_sync_settings(&conn).unwrap().has_password,
        "whitespace-only password is unconfigured"
    );
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('pg_sync.password', ' pad ')",
        [],
    )
    .unwrap();
    assert!(run_get_pg_sync_settings(&conn).unwrap().has_password);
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
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let _ = read_http_request(&mut socket).await;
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
            Path::new("/fixtures/slice11-main.db"),
        )
        .await,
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
        Path::new("/fixtures/slice11-main.db"),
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
            Path::new("/fixtures/slice11-main.db"),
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
    assert_ne!(initial.resolved_origin, "");
    assert_ne!(initial.resolved_origin_source, "");
    // Gate-debt batch 2: the settings reads name the sync infra config
    // (server URL, credential presence, PG host/database/user), so they
    // ride SYNC_MANAGE like their update twins — the desktop shell gated
    // them in the Wave 5 census while the bridge (and therefore the
    // tablet) stayed session-only. A non-manage session is refused.
    assert!(matches!(
        get_sync_settings_scoped(&ctx, &other).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_pg_sync_settings_scoped(&ctx, &other).await,
        Err(BridgeError::PermissionDenied(_))
    ));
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
        Path::new("/fixtures/slice11-main.db"),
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
            Path::new("/fixtures/slice11-main.db"),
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
    use tokio::io::AsyncWriteExt;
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
            requests.push(read_http_request(&mut socket).await);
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
        resolve_sync_probe_url(Some(String::default()), Some("  ".into()), false),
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

// ── Slice 17a: sync doors — refresh retry, pull lifecycle, wire arms ──
//
// Slice 11 pinned the gates and the unconfigured answers. What it could
// not reach is everything that only happens once a server actually
// answers: the AuthExpired refresh-and-retry in both directions, the
// plan/transport/rejected push arms, the configured pull (apply +
// backup disposal), the scoped-store conflict credential source, and
// the configured token/plan/probe doors. A scripted loopback server
// answers each request in order and captures it, so the assertions pin
// paths, bearer keys and bodies — not just result shapes.

/// Scripted loopback server: answers `responses` in order, captures
/// each raw request. Returns the base URL and the capture handle.
async fn s17_server(
    responses: Vec<(u16, String)>,
) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (code, body) in responses {
            let accepted =
                tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept()).await;
            let Ok(Ok((mut socket, _))) = accepted else {
                break;
            };
            requests.push(read_http_request(&mut socket).await);
            let reason = match code {
                200 => "OK",
                401 => "Unauthorized",
                403 => "Forbidden",
                404 => "Not Found",
                _ => "Internal Server Error",
            };
            let response = format!(
                "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        requests
    });
    (url, handle)
}

/// Configure the session store (`store-pin`, where `token_granting`
/// registers) for sync against `url`, optionally enqueueing one item.
fn s17_configure(
    bridge: &crate::testing::TestBridge,
    url: &str,
    api_key: Option<&str>,
    enqueue: bool,
) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    update_sync_settings_data(
        &db,
        &UpdateSyncSettingsArgs {
            server_url: Some(url.to_string()),
            api_key: api_key.map(str::to_string),
            enabled: true,
        },
    )
    .unwrap();
    if enqueue {
        Store::new(&db)
            .enqueue_offline_priority(
                "s17-action",
                r#"{"n":1}"#,
                kasirmu_core::offline::SyncPriority::Normal,
            )
            .unwrap();
    }
}

fn s17_pending(bridge: &crate::testing::TestBridge) -> usize {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    Store::new(&db).list_pending_offline().unwrap().len()
}

fn s17_stored_key(bridge: &crate::testing::TestBridge) -> Option<String> {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    Settings::get_sync_api_key(&db).unwrap()
}

fn s17_backup_count(bridge: &crate::testing::TestBridge) -> usize {
    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let dir = store_db.parent().unwrap();
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| is_pre_pull_backup(&store_db, &entry.path()))
        .count()
}

#[tokio::test]
async fn s17_sync_run_refreshes_expired_token_and_retries_once() {
    let (url, server) = s17_server(vec![
        (401, r#"{"error":"token_expired"}"#.to_string()),
        (200, r#"{"token":{"token":"fresh-key"}}"#.to_string()),
        (200, r#"{"results":[{"outcome":"accepted"}]}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), true);
    {
        // Terminal client credentials: the refresh must present these,
        // not fall back to an open/admin mint.
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s17").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s17").unwrap();
    }

    let ctx = bridge.ctx();
    let result = sync_run_scoped(&ctx, &manage).await.unwrap();
    assert_eq!((result.synced, result.failed), (1, 0), "{result:?}");
    assert!(result.error.is_none() && !result.plan_required);
    assert_eq!(s17_pending(&bridge), 0, "accepted item leaves the queue");
    assert_eq!(
        s17_stored_key(&bridge).as_deref(),
        Some("fresh-key"),
        "the refreshed key is persisted for the next cycle"
    );

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert!(
        requests[0].starts_with("POST /api/sync/push ")
            && requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer stale-key"),
        "{}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("POST /api/v1/tokens ")
            && requests[1].contains(r#""client_id":"term-s17""#),
        "{}",
        requests[1]
    );
    assert!(
        requests[2].starts_with("POST /api/sync/push ")
            && requests[2]
                .to_ascii_lowercase()
                .contains("authorization: bearer fresh-key"),
        "the retry must carry the fresh key, not the stale one: {}",
        requests[2]
    );
}

#[tokio::test]
async fn s17_sync_run_refresh_refusal_leaves_queue_pending() {
    // Expired token, and the mint refuses: no retry is possible, so
    // the batch is undelivered — reported, and still queued. Marking
    // it failed would be terminal and lose the sale.
    let (url, server) = s17_server(vec![
        (401, r#"{"error":"token_expired"}"#.to_string()),
        (500, r#"{"error":"mint down"}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    // No terminal credentials stored: refresh falls back to the
    // label-only mint, which this server refuses.
    s17_configure(&bridge, &url, Some("stale-key"), true);

    let ctx = bridge.ctx();
    let result = sync_run_scoped(&ctx, &manage).await.unwrap();
    assert_eq!((result.synced, result.failed), (0, 0), "{result:?}");
    assert!(!result.plan_required);
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|e| e.contains("token expired")),
        "{result:?}"
    );
    assert_eq!(s17_pending(&bridge), 1, "undelivered item stays pending");
    assert_eq!(s17_stored_key(&bridge).as_deref(), Some("stale-key"));

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "push + mint, no retry: {requests:?}");
    assert!(requests[1].starts_with("POST /api/v1/tokens "));
    assert!(
        !requests[1].contains("client_id"),
        "no stored credentials means no client-credentials body: {}",
        requests[1]
    );
}

#[tokio::test]
async fn s17_sync_run_plan_required_and_transport_failure_leave_queue_pending() {
    for (code, body, plan_required, needle) in [
        (403_u16, r#"{"error":"plan_required"}"#, true, "paid plan"),
        (500, r#"{"error":"boom"}"#, false, "500"),
    ] {
        let (url, server) = s17_server(vec![(code, body.to_string())]).await;
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s17_configure(&bridge, &url, Some("key-1"), true);

        let ctx = bridge.ctx();
        let result = sync_run_scoped(&ctx, &manage).await.unwrap();
        assert_eq!((result.synced, result.failed), (0, 0), "{code}: {result:?}");
        assert_eq!(result.plan_required, plan_required, "{code}: {result:?}");
        assert!(
            result.error.as_deref().is_some_and(|e| e.contains(needle)),
            "{code}: {result:?}"
        );
        assert_eq!(
            s17_pending(&bridge),
            1,
            "{code}: a gated/undelivered batch is not a per-item verdict"
        );
        assert_eq!(server.await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn s17_sync_run_rejected_outcome_reports_failed_and_empty_queue_is_noop() {
    // A per-item rejection IS a verdict: failed, error surfaced, and
    // the item leaves the pending queue (terminal by design).
    let (url, server) = s17_server(vec![(
        200,
        r#"{"results":[{"outcome":"rejected","reason":"unknown sku"}]}"#.to_string(),
    )])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("key-1"), true);
    let ctx = bridge.ctx();
    let result = sync_run_scoped(&ctx, &manage).await.unwrap();
    assert_eq!((result.synced, result.failed), (0, 1), "{result:?}");
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|e| e.contains("unknown sku")),
        "{result:?}"
    );
    assert_eq!(s17_pending(&bridge), 0);
    assert_eq!(server.await.unwrap().len(), 1);

    // Configured but nothing queued: a clean no-op that never touches
    // the network (the URL is a closed port; any request would error
    // the result instead of answering synced 0 / no error).
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, "http://127.0.0.1:1", Some("key-1"), false);
    let ctx = bridge.ctx();
    let result = sync_run_scoped(&ctx, &manage).await.unwrap();
    assert_eq!((result.synced, result.failed), (0, 0), "{result:?}");
    assert!(result.error.is_none() && !result.plan_required);
}

#[tokio::test]
async fn s17_sync_pull_applies_snapshot_and_removes_backup() {
    let snapshot = r#"{"version":1,"products":[{"id":null,"sku":"S17-1","name":"Pulled Widget","price_minor":15000,"currency":"IDR","category_id":null,"barcode":null,"created_at":null,"updated_at":null,"price_updated_at":null,"track_serial":false,"is_active":true}],"tax_rates":[{"id":"tax-s17","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":true,"created_at":null,"updated_at":null}],"users":[]}"#;
    let (url, server) = s17_server(vec![(200, snapshot.to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("key-1"), false);

    let ctx = bridge.ctx();
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let result = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert_eq!(
        (
            result.products_pulled,
            result.tax_rates_pulled,
            result.users_pulled
        ),
        (1, 1, 0),
        "{result:?}"
    );
    assert!(result.error.is_none(), "{result:?}");
    assert_eq!(
        s17_backup_count(&bridge),
        0,
        "a successful pull removes its pre-pull backup"
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let name: String = db
            .query_row("SELECT name FROM products WHERE sku = 'S17-1'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(name, "Pulled Widget");
    }
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].starts_with("GET /api/sync/snapshot ")
            && requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer key-1"),
        "{}",
        requests[0]
    );
}

#[tokio::test]
async fn s17_sync_pull_fetch_and_apply_failure_backup_disposal() {
    let (url, server) = s17_server(vec![(500, r#"{"error":"boom"}"#.to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("key-1"), false);

    let ctx = bridge.ctx();
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let result = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert_eq!(
        (
            result.products_pulled,
            result.tax_rates_pulled,
            result.users_pulled
        ),
        (0, 0, 0),
        "{result:?}"
    );
    assert!(
        result.error.as_deref().is_some_and(|e| e.contains("500")),
        "a failed fetch is an Ok result carrying the error: {result:?}"
    );
    // The fetch failed before anything was applied, so there is
    // nothing to recover: the backup is removed, not retained.
    // Retention is for an apply failure (next scenario).
    assert_eq!(s17_backup_count(&bridge), 0);
    assert_eq!(server.await.unwrap().len(), 1);

    // A snapshot this build cannot apply (newer schema version)
    // fails Phase 4: the error propagates as an Err, and exactly
    // one recovery backup is retained beside the store DB.
    let (url, server) = s17_server(vec![(
        200,
        r#"{"version":99,"products":[],"tax_rates":[],"users":[]}"#.to_string(),
    )])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("key-1"), false);
    let ctx = bridge.ctx();
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let err = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .expect_err("a newer snapshot must refuse, not half-apply");
    assert!(format!("{err:?}").contains("newer"), "{err:?}");
    assert_eq!(
        s17_backup_count(&bridge),
        1,
        "an apply failure retains exactly one recovery backup"
    );
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn s17_sync_pull_refreshes_expired_token_and_retries() {
    let (url, server) = s17_server(vec![
        (401, r#"{"error":"token_expired"}"#.to_string()),
        (200, r#"{"token":{"token":"fresh-pull-key"}}"#.to_string()),
        (
            200,
            r#"{"version":1,"products":[],"tax_rates":[],"users":[]}"#.to_string(),
        ),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s17").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s17").unwrap();
    }

    let ctx = bridge.ctx();
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let result = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert!(result.error.is_none(), "{result:?}");
    assert_eq!(s17_stored_key(&bridge).as_deref(), Some("fresh-pull-key"));
    assert_eq!(s17_backup_count(&bridge), 0);

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert!(
        requests[2].starts_with("GET /api/sync/snapshot ")
            && requests[2]
                .to_ascii_lowercase()
                .contains("authorization: bearer fresh-pull-key"),
        "{}",
        requests[2]
    );

    // Refresh refused: the original expiry is the reported error;
    // no snapshot was applied.
    let (url, server) = s17_server(vec![
        (401, r#"{"error":"token_expired"}"#.to_string()),
        (500, r#"{"error":"mint down"}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    let ctx = bridge.ctx();
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let result = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|e| e.contains("token expired")),
        "{result:?}"
    );
    // Nothing was applied, so no backup is retained (see the
    // fetch-failure scenario above).
    assert_eq!(s17_backup_count(&bridge), 0);
    assert_eq!(server.await.unwrap().len(), 2);
}

#[tokio::test]
async fn s17_conflicts_scoped_store_credentials_are_the_source() {
    let (url, server) = s17_server(vec![
        (200, r#"{"conflicts":[]}"#.to_string()),
        (200, "{}".to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let mut ctx = bridge.ctx();
    ctx.sync_conflict_credentials = crate::ctx::SyncConflictCredentials::ScopedStore;
    {
        // The global DB points at a closed port with a key: under the
        // scoped-store policy none of that may be consulted.
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, "http://127.0.0.1:1").unwrap();
        Settings::set_sync_api_key(&global, "global-key").unwrap();
    }
    // Store unconfigured: empty / not-resolved, despite the global URL.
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

    // Configure only the store, with a trailing slash and no key.
    s17_configure(&bridge, &format!("{url}/"), None, false);
    assert!(
        list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        resolve_sync_conflict_scoped(
            &ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-9".into(),
                resolution: "remote".into(),
            },
        )
        .await
        .unwrap()
    );

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[0].starts_with("GET /api/sync/conflicts "),
        "trailing slash must not double: {}",
        requests[0]
    );
    assert!(
        !requests[0].to_ascii_lowercase().contains("authorization:"),
        "no stored key means no bearer header: {}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("POST /api/sync/conflicts/conf-9/resolve ")
            && !requests[1].to_ascii_lowercase().contains("authorization:"),
        "{}",
        requests[1]
    );
}

#[tokio::test]
async fn s17_conflicts_transport_and_decode_failures_surface() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, "http://127.0.0.1:1").unwrap();
    }
    let err = list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("closed port must surface, not read as no conflicts");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("conflict list request failed")),
        "{err:?}"
    );
    let err = resolve_sync_conflict_scoped(
        &ctx,
        &manage,
        ResolveSyncConflictArgs {
            id: "conf-1".into(),
            resolution: "local".into(),
        },
    )
    .await
    .expect_err("closed port must surface, not read as not-resolved");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("conflict resolve request failed")),
        "{err:?}"
    );

    // A 200 whose body is not the conflict envelope is a decode
    // failure, never an empty queue; a 500 resolve is a refusal.
    let (url, server) = s17_server(vec![
        (200, "not json".to_string()),
        (500, r#"{"error":"boom"}"#.to_string()),
    ])
    .await;
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
    }
    let err = list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("undecodable list body must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("conflict list decode failed")),
        "{err:?}"
    );
    let err = resolve_sync_conflict_scoped(
        &ctx,
        &manage,
        ResolveSyncConflictArgs {
            id: "conf-1".into(),
            resolution: "local".into(),
        },
    )
    .await
    .expect_err("500 resolve must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("500")),
        "{err:?}"
    );
    assert_eq!(server.await.unwrap().len(), 2);
}

#[tokio::test]
async fn s17_token_and_plan_doors_use_configured_server() {
    let (url, server) = s17_server(vec![
        (200, r#"{"plan":"pro"}"#.to_string()),
        (200, r#"{"token":{"token":"minted-key"}}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    // URL configured and enabled, but no key yet: the plan door
    // answers not-configured without asking the server.
    s17_configure(&bridge, &url, None, false);
    let ctx = bridge.ctx();
    let plan = get_sync_plan_scoped(&ctx, &manage).await.unwrap();
    assert!(!plan.ok && plan.plan.is_none(), "{plan:?}");
    assert!(plan.status.contains("not configured"), "{plan:?}");

    s17_configure(&bridge, &url, Some("plan-key"), false);
    let plan = get_sync_plan_scoped(&ctx, &manage).await.unwrap();
    assert!(plan.ok, "{plan:?}");
    assert_eq!(plan.plan.as_deref(), Some("pro"));

    let token = request_sync_token_scoped(&ctx, &manage).await.unwrap();
    assert!(token.ok, "{token:?}");
    assert_eq!(token.token.as_deref(), Some("minted-key"));

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[0].starts_with("GET /api/v1/tenants/me/plan ")
            && requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer plan-key"),
        "{}",
        requests[0]
    );
    assert!(requests[1].starts_with("POST /api/v1/tokens "));
}

#[tokio::test]
async fn s17_unscoped_probe_reports_reachability_and_auth() {
    // /health answers reachability; the plan read answers whether
    // the stored credential is accepted. Both halves must ride the
    // one unscoped (pre-session) probe answer.
    let (url, server) = s17_server(vec![
        (200, r#"{"status":"ok"}"#.to_string()),
        (200, r#"{"plan":"pro"}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        Settings::set_sync_api_key(&global, "probe-key").unwrap();
    }
    let probe = test_sync_connection(&ctx).await.unwrap();
    assert!(probe.ok, "{probe:?}");
    assert!(probe.latency_ms.is_some(), "{probe:?}");
    assert_eq!(
        probe.auth,
        Some(kasirmu_core::sync_client::SyncAuthHealth::Authorized),
        "{probe:?}"
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[0].starts_with("GET /health "), "{}", requests[0]);
    assert!(
        requests[1].starts_with("GET /api/v1/tenants/me/plan "),
        "{}",
        requests[1]
    );
}

#[tokio::test]
async fn s17_store_linked_terminal_mint_refusal_preserves_existing_key() {
    let (url, server) = s17_server(vec![(500, r#"{"error":"mint down"}"#.to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        Settings::set_sync_api_key(&global, "existing-key").unwrap();
    }
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s17".into()),
        device_secret: Some("secret-s17".into()),
        reason: None,
    };
    // The credential itself stored fine; only the opportunistic mint
    // failed, so the call succeeds and the old key survives.
    assert!(store_linked_terminal(&ctx, Some(&cred)).await.unwrap());
    let global = ctx.lock_global().await;
    assert!(Settings::is_sync_enabled(&global).unwrap());
    assert_eq!(
        Settings::get_sync_api_key(&global).unwrap().as_deref(),
        Some("existing-key")
    );
    assert_eq!(server.await.unwrap().len(), 1);
}

#[test]
fn s17_empty_settings_read_as_unconfigured_and_pg_port_zero_refused() {
    let conn = crate::testing::temp_conn();
    // Empty-string rows are the cleared state: every optional reads
    // back as absent, and an empty password is no password.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: false,
            host: Some(String::default()),
            port: Some(String::default()),
            dbname: Some(String::default()),
            user: Some(String::default()),
            password: Some(String::default()),
            require_tls: Some(false),
        },
    )
    .unwrap();
    let pg = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!pg.enabled && !pg.has_password && !pg.require_tls);
    assert!(pg.host.is_none() && pg.port.is_none());
    assert!(pg.dbname.is_none() && pg.user.is_none());

    // Port 0 parses as a u16 but is not a port; a non-numeric port
    // refuses the same way. Disabled saves skip the check entirely
    // (operator mid-edit), and an enabled save missing everything
    // names all three required fields at once.
    for port in ["0", "not-a-port"] {
        let err = update_pg_sync_settings_data(
            &conn,
            &UpdatePgSyncSettingsArgs {
                enabled: true,
                host: Some("db.example.com".into()),
                port: Some(port.into()),
                dbname: Some("kasirmu".into()),
                user: Some("sync_user".into()),
                password: None,
                require_tls: None,
            },
        )
        .expect_err("unusable PG port must refuse");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("1-65535")),
            "{port}: {err:?}"
        );
    }
    let err = update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: None,
            port: None,
            dbname: None,
            user: None,
            password: None,
            require_tls: None,
        },
    )
    .expect_err("enabled PG sync with no target must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(msg)
            if msg.contains("host") && msg.contains("database name") && msg.contains("user")),
        "{err:?}"
    );
}

#[test]
fn sync_secret_args_debug_never_prints_secret() {
    let a = UpdateSyncSettingsArgs {
        server_url: None,
        api_key: Some("sk-live-SECRETVALUE".into()),
        enabled: false,
    };
    assert!(
        !format!("{a:?}").contains("SECRETVALUE"),
        "api_key leaked in Debug"
    );
    let b = UpdatePgSyncSettingsArgs {
        enabled: false,
        host: None,
        port: None,
        dbname: None,
        user: None,
        password: Some("pg-SECRETVALUE".into()),
        require_tls: None,
    };
    assert!(
        !format!("{b:?}").contains("SECRETVALUE"),
        "pg password leaked in Debug"
    );
}

#[test]
fn staff_login_args_debug_never_prints_pin() {
    let a = crate::auth::StaffLoginArgs {
        username: "u".into(),
        pin: "SECRETVALUE".into(),
        device_id: None,
    };
    assert!(!format!("{a:?}").contains("SECRETVALUE"));
}

// ── Slice 20b: sync doors — ghost scopes, stuck backups, wire edges ──

#[test]
fn s20b_pre_pull_backup_ghost_scopes_and_stuck_files() {
    let (dir, _scratch) = unique_backup_dir();
    let store_db = store_db_in(&dir, "s20b");

    // A scope with no file stem matches nothing, and a candidate
    // with no file name is never a backup.
    assert!(!is_pre_pull_backup(
        Path::new("/"),
        &dir.join("store-s20b.sync-pull-20260101000000.backup.db")
    ));
    assert!(!is_pre_pull_backup(&store_db, Path::new("/")));
    // A scope with no parent has nowhere to rotate.
    assert_eq!(
        prune_pre_pull_backups(Path::new("/"), 0, None),
        [] as [std::path::PathBuf; 0]
    );

    // A matching name that is a DIRECTORY cannot be removed: it is
    // reported as not removed, left in place, and does not stop the
    // rotation of the real files around it.
    let stuck = dir.join("store-s20b.sync-pull-20260103000000.backup.db");
    std::fs::create_dir(&stuck).unwrap();
    let older = write_backup(&store_db, "20260101000000");
    let newer = write_backup(&store_db, "20260102000000");
    let removed = prune_pre_pull_backups(&store_db, 1, None);
    assert_eq!(removed, vec![older], "only the older real file rotates out");
    assert!(stuck.is_dir(), "the stuck directory survives untouched");
    assert!(newer.is_file(), "the newest real file is the survivor");

    // A protected path that is NOT on disk must not consume the
    // keep budget: the newest real file still survives.
    let ghost = dir.join("store-s20b.sync-pull-20260104000000.backup.db");
    let removed = prune_pre_pull_backups(&store_db, 1, Some(&ghost));
    assert!(
        removed.is_empty(),
        "ghost protection starves nobody: {removed:?}"
    );
    assert!(newer.is_file());

    // Disposal after success with the backup path stuck as a
    // directory: no panic, the directory remains, and the orphan
    // rotation still runs.
    dispose_pre_pull_backup(&store_db, &store_db, &stuck, true);
    assert!(stuck.is_dir());
    assert!(newer.is_file(), "one orphan is still kept after disposal");
}

#[tokio::test]
async fn s20b_conflicts_trailing_slash_base_and_no_key_no_auth() {
    // A stored base with trailing slashes must not produce a double
    // slash in the request path, and with no stored key the request
    // carries no Authorization header at all.
    let (url, server) = s17_server(vec![
        (200, r#"{"conflicts":[]}"#.to_string()),
        (200, "{}".to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &format!("{url}///")).unwrap();
    }
    let conflicts = list_sync_conflicts_scoped(
        &ctx,
        &manage,
        ListSyncConflictsArgs {
            status: Some("open".into()),
            severity: None,
        },
    )
    .await
    .unwrap();
    assert!(conflicts.is_empty());
    assert!(
        resolve_sync_conflict_scoped(
            &ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-s20b".into(),
                resolution: "local".into(),
            },
        )
        .await
        .unwrap()
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0].starts_with("GET /api/sync/conflicts?status=open "),
        "{}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("POST /api/sync/conflicts/conf-s20b/resolve "),
        "{}",
        requests[1]
    );
    for request in &requests {
        assert!(
            !request.to_ascii_lowercase().contains("authorization:"),
            "no stored key, no auth header: {request}"
        );
    }
}

#[tokio::test]
async fn s20b_conflicts_whitespace_or_slash_url_is_unconfigured() {
    // A stored URL that trims to nothing is the unconfigured answer
    // at both conflict doors, never a request to a nonsense base.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    for stored in ["   ", "///", "/"] {
        {
            let global = ctx.lock_global().await;
            Settings::set_sync_server_url(&global, stored).unwrap();
        }
        assert!(
            list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
                .await
                .unwrap()
                .is_empty(),
            "{stored:?} must read as unconfigured"
        );
        assert!(
            !resolve_sync_conflict_scoped(
                &ctx,
                &manage,
                ResolveSyncConflictArgs {
                    id: "conf-s20b".into(),
                    resolution: "local".into(),
                },
            )
            .await
            .unwrap(),
            "{stored:?} must read as unconfigured"
        );
    }
}

#[test]
fn s20b_pg_disabled_save_writes_fields_and_password_verbatim() {
    let conn = crate::testing::temp_conn();
    // Disabled: the target validation stands down (operator
    // mid-edit), fields are stored trimmed, and the password is a
    // credential — stored byte-for-byte, padding included.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: false,
            host: Some(" db.example.com ".into()),
            port: Some(" 70000 ".into()),
            dbname: Some(" kasirmu ".into()),
            user: Some(" sync_user ".into()),
            password: Some("  padded-secret  ".into()),
            require_tls: Some(true),
        },
    )
    .unwrap();
    let pg = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!pg.enabled);
    assert_eq!(pg.host.as_deref(), Some("db.example.com"));
    assert_eq!(pg.port.as_deref(), Some("70000"));
    assert_eq!(pg.dbname.as_deref(), Some("kasirmu"));
    assert!(pg.has_password);
    assert!(pg.require_tls);
    assert_eq!(
        Settings::get_pg_sync_password(&conn).unwrap().as_deref(),
        Some("  padded-secret  "),
        "trimming a credential would silently change the secret"
    );

    // The same port on an ENABLED save refuses and changes nothing.
    let err = update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("other.example.com".into()),
            port: Some("70000".into()),
            dbname: Some("kasirmu".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: None,
        },
    )
    .expect_err("an out-of-range port must refuse an enabled save");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let pg = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!pg.enabled, "the refused save must not flip the flag");
    assert_eq!(pg.host.as_deref(), Some("db.example.com"));

    // A whitespace-only port on an enabled save is an absent port,
    // not a parse failure: the save lands and the port clears.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("db.example.com".into()),
            port: Some("   ".into()),
            dbname: Some("kasirmu".into()),
            user: Some("sync_user".into()),
            password: None,
            require_tls: None,
        },
    )
    .unwrap();
    let pg = run_get_pg_sync_settings(&conn).unwrap();
    assert!(pg.enabled);
    assert!(pg.port.is_none());
    assert!(
        pg.has_password,
        "an absent password preserves the stored one"
    );
}

#[test]
fn s20b_sync_settings_empty_key_clears_and_none_preserves() {
    let conn = crate::testing::temp_conn();
    let save = |api_key: Option<String>| {
        update_sync_settings_data(
            &conn,
            &UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.com".into()),
                api_key,
                enabled: true,
            },
        )
        .unwrap();
    };
    save(Some("key-one".into()));
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("key-one")
    );
    // None is the masked untouched field: preserve.
    save(None);
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("key-one")
    );
    // Some("") is an explicit clear: it overwrites the stored key
    // rather than preserving it, and the cleared (blank) secret then
    // reads as absent -- a blank credential is no credential (the
    // platform getter contract), so the read is None, not Some("").
    save(Some(String::default()));
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        None,
        "an explicit empty key clears, it does not preserve"
    );
}

#[tokio::test]
async fn s20b_store_linked_terminal_whitespace_server_url_still_stores() {
    // The credential is earned by the link, not by the mint: a
    // stored server URL that is only whitespace makes the token
    // mint fail quietly, and the terminal halves still land.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, "   ").unwrap();
        Settings::set_sync_api_key(&global, "prior-key").unwrap();
    }
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s20b".into()),
        device_secret: Some("secret-s20b".into()),
        reason: None,
    };
    assert!(
        store_linked_terminal(&ctx, Some(&cred)).await.unwrap(),
        "an issued credential stores even when the mint cannot run"
    );
    let global = ctx.lock_global().await;
    assert!(Settings::is_sync_enabled(&global).unwrap());
    assert_eq!(
        Settings::get_sync_terminal_id(&global).unwrap().as_deref(),
        Some("term-s20b")
    );
    assert_eq!(
        Settings::get_sync_api_key(&global).unwrap().as_deref(),
        Some("prior-key"),
        "a failed mint must not blank the stored key"
    );
}

#[tokio::test]
async fn store_linked_terminal_unusable_stored_url_stores_but_stays_disabled() {
    // Present-but-unusable is not blank pre-config: the earned
    // credential still lands, but claiming sync is on while every
    // egress door refuses the target is a misleading enabled state.
    // The stored URL and prior key are preserved (disabled-save
    // semantics); no mint is attempted against the unusable target.
    for (label, url) in [
        ("credential", "https://user:pass@sync.example.com"),
        ("query", "https://sync.example.com?tenant=1"),
        ("fragment", "https://sync.example.com#frag"),
        ("garbage", "not a url"),
    ] {
        let bridge = crate::testing::TestBridge::new();
        let ctx = bridge.ctx();
        {
            let global = ctx.lock_global().await;
            Settings::set_sync_server_url(&global, url).unwrap();
            Settings::set_sync_api_key(&global, "prior-key").unwrap();
            Settings::set_sync_enabled(&global, true).unwrap();
        }
        let cred = kasirmu_core::desktop_link::TerminalCredential {
            issued: true,
            terminal_id: Some(format!("term-{label}")),
            device_secret: Some("secret-unusable".into()),
            reason: None,
        };
        assert!(
            store_linked_terminal(&ctx, Some(&cred)).await.unwrap(),
            "{label}: issued credential still stores"
        );
        let global = ctx.lock_global().await;
        assert!(
            !Settings::is_sync_enabled(&global).unwrap(),
            "{label}: unusable stored URL must not leave sync enabled"
        );
        assert_eq!(
            Settings::get_sync_terminal_id(&global).unwrap().as_deref(),
            Some(format!("term-{label}").as_str()),
            "{label}"
        );
        assert_eq!(
            Settings::get_sync_server_url(&global).unwrap().as_deref(),
            Some(url),
            "{label}: stored URL preserved for the operator to fix"
        );
        assert_eq!(
            Settings::get_sync_api_key(&global).unwrap().as_deref(),
            Some("prior-key"),
            "{label}: no mint, prior key preserved"
        );
    }
}

#[tokio::test]
async fn s20b_get_sync_settings_empty_rows_read_absent() {
    // Cleared rows are present-but-empty: the scoped read reports
    // them as absent, exactly like a never-configured install.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        update_sync_settings_data(
            &db,
            &UpdateSyncSettingsArgs {
                server_url: Some(String::default()),
                api_key: Some(String::default()),
                enabled: false,
            },
        )
        .unwrap();
    }
    let dto = get_sync_settings_scoped(&bridge.ctx(), &manage)
        .await
        .unwrap();
    assert!(dto.server_url.is_none());
    assert!(!dto.has_api_key);
    assert!(!dto.enabled);
}

#[tokio::test]
async fn s20b_sync_pull_backup_failure_refuses_before_apply() {
    // Phase 3 is a hard gate: when the pre-pull backup cannot be
    // written, the pull refuses and the fetched snapshot is never
    // applied. The backup name carries a second-resolution
    // timestamp, so directories squat the next few seconds' names.
    let snapshot = r#"{"version":1,"products":[{"id":null,"sku":"S20B-1","name":"Must Not Land","price_minor":100,"currency":"IDR","category_id":null,"barcode":null,"created_at":null,"updated_at":null,"price_updated_at":null,"track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#;
    let (url, server) = s17_server(vec![(200, snapshot.to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("key-1"), false);

    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let now = chrono::Utc::now();
    for offset in -1..=5 {
        let stamp = (now + chrono::Duration::seconds(offset))
            .format("%Y%m%d%H%M%S")
            .to_string();
        let squat = pre_pull_backup_path(&store_db, &stamp);
        let _ = std::fs::create_dir(&squat);
    }

    let ctx = bridge.ctx();
    let main_db = store_db.with_file_name("main.db");
    let err = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .expect_err("an unwritable pre-pull backup must refuse the pull");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("sync-pull backup failed")),
        "{err:?}"
    );
    let landed: i64 = {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'S20B-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(landed, 0, "the snapshot must not apply without its backup");
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn s20b_sync_run_refresh_then_config_disabled_leaves_queue() {
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    // Push answers AuthExpired; during the refresh the operator
    // disables sync, so the retry config read finds nothing. The
    // run reports the original failure, the fresh key is still
    // persisted, and the queue item stays pending — no retry push
    // is attempted against a config that no longer exists.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (code, body) in [
            (401u16, r#"{"error":"token_expired"}"#.to_string()),
            (200, r#"{"token":{"token":"fresh-s20b-key"}}"#.to_string()),
        ] {
            let accepted =
                tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept()).await;
            let Ok(Ok((mut socket, _))) = accepted else {
                break;
            };
            requests.push(read_http_request(&mut socket).await);
            if code == 200 {
                // The refresh is in flight: disable sync underneath it.
                let conn = rusqlite::Connection::open(&store_db).unwrap();
                Settings::set_sync_enabled(&conn, false).unwrap();
            }
            let reason = if code == 200 { "OK" } else { "Unauthorized" };
            let response = format!(
                "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        requests
    });

    s17_configure(&bridge, &url, Some("stale-key"), true);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s20b").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s20b").unwrap();
    }
    let result = sync_run_scoped(&bridge.ctx(), &manage).await.unwrap();
    assert_eq!((result.synced, result.failed), (0, 0), "{result:?}");
    assert!(
        result.error.is_some(),
        "the expired push reports its error: {result:?}"
    );
    assert!(!result.plan_required);
    assert_eq!(
        s17_pending(&bridge),
        1,
        "the item stays queued for a later run"
    );
    assert_eq!(
        s17_stored_key(&bridge).as_deref(),
        Some("fresh-s20b-key"),
        "the refreshed key persists even though the retry never ran"
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "push + refresh only, no retry push");
}

// ── Slice 21b: sync doors — refresh-disable pull twin, queue faults ──

/// Scripted loopback server (the `s17_server` shape) with a one-shot
/// hook run just before the response at `hook_at` is written, so a
/// test can change local state while a request is in flight — the
/// operator acting during the refresh, or the queue table vanishing
/// under an accepted push.
async fn s21b_hooked_server(
    responses: Vec<(u16, String)>,
    hook_at: usize,
    hook: impl FnOnce() + Send + 'static,
) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let mut hook = Some(hook);
        let mut requests = Vec::new();
        for (index, (code, body)) in responses.into_iter().enumerate() {
            let accepted =
                tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept()).await;
            let Ok(Ok((mut socket, _))) = accepted else {
                break;
            };
            requests.push(read_http_request(&mut socket).await);
            if index == hook_at
                && let Some(hook) = hook.take()
            {
                hook();
            }
            let reason = match code {
                200 => "OK",
                401 => "Unauthorized",
                _ => "Internal Server Error",
            };
            let response = format!(
                "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        requests
    });
    (url, handle)
}

#[tokio::test]
async fn s21b_sync_pull_refresh_then_config_disabled_reports_expiry() {
    // The pull twin of s20b's run scenario: the snapshot answers
    // AuthExpired, the refresh mints a fresh key, but sync was
    // disabled while the mint was in flight, so the retry config
    // read finds nothing. No second snapshot is fetched against a
    // config that no longer exists; the original expiry is the
    // reported error, the fresh key still persists, and nothing was
    // applied so no recovery backup is retained.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let hook_db = store_db.clone();
    let (url, server) = s21b_hooked_server(
        vec![
            (401, r#"{"error":"token_expired"}"#.to_string()),
            (
                200,
                r#"{"token":{"token":"fresh-s21b-pull-key"}}"#.to_string(),
            ),
        ],
        1,
        move || {
            let conn = rusqlite::Connection::open(&hook_db).unwrap();
            Settings::set_sync_enabled(&conn, false).unwrap();
        },
    )
    .await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s21b").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s21b").unwrap();
    }
    let main_db = store_db.with_file_name("main.db");
    let result = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert_eq!(
        (
            result.products_pulled,
            result.tax_rates_pulled,
            result.users_pulled
        ),
        (0, 0, 0),
        "{result:?}"
    );
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|e| e.contains("token expired")),
        "the original expiry is reported, not a retry verdict: {result:?}"
    );
    assert_eq!(
        s17_stored_key(&bridge).as_deref(),
        Some("fresh-s21b-pull-key"),
        "the refreshed key persists even though the retry never ran"
    );
    assert_eq!(
        s17_backup_count(&bridge),
        0,
        "nothing applied, no backup kept"
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "snapshot + mint only, no retry snapshot");
    assert!(
        requests[1].starts_with("POST /api/v1/tokens "),
        "{}",
        requests[1]
    );
}

#[tokio::test]
async fn s21b_sync_run_pending_read_failure_propagates() {
    // A queue that cannot even be listed is a fault, not an empty
    // queue: the run must refuse rather than report a clean
    // synced-0 no-op over a backlog it never read.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, "http://127.0.0.1:1", Some("key-1"), true);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
            .unwrap();
    }
    let err = sync_run_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("an unreadable queue must refuse, not answer synced 0");
    assert!(
        format!("{err:?}").contains("offline_queue"),
        "the fault names the queue: {err:?}"
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("ALTER TABLE offline_queue_away RENAME TO offline_queue;")
            .unwrap();
    }
    assert_eq!(s17_pending(&bridge), 1, "the item was never touched");
}

#[tokio::test]
async fn s21b_sync_run_apply_failure_propagates_not_synced() {
    // The server accepted the item, but recording that verdict
    // locally fails (the queue table vanishes mid-push). The run
    // must surface the fault instead of reporting the item synced:
    // a synced report over an unrecorded verdict would tell the
    // operator the sale reached the cloud while the queue still
    // holds it for a duplicate push.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let (url, server) = s21b_hooked_server(
        vec![(200, r#"{"results":[{"outcome":"accepted"}]}"#.to_string())],
        0,
        move || {
            let conn = rusqlite::Connection::open(&store_db).unwrap();
            conn.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
                .unwrap();
        },
    )
    .await;
    s17_configure(&bridge, &url, Some("key-1"), true);
    let err = sync_run_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("an unrecordable verdict must refuse, not report synced");
    assert!(
        format!("{err:?}").contains("offline_queue"),
        "the fault names the queue: {err:?}"
    );
    assert_eq!(server.await.unwrap().len(), 1, "one push, no retry");
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("ALTER TABLE offline_queue_away RENAME TO offline_queue;")
            .unwrap();
    }
    assert_eq!(
        s17_pending(&bridge),
        1,
        "the accepted-but-unrecorded item stays pending for the next cycle"
    );
}

// ── Slice 22a: sync door arms the line count hides ──────────────────
//
// The scoped doors share one shape (resolve → gate → open store), so a
// session whose store id cannot name a file exercises the open-store
// refusal arm of every door at once; the second-batch totals and the
// conflict-credential DB failures pin arms a single-batch / healthy-DB
// suite never reaches.

#[tokio::test]
async fn s22a_sync_doors_with_unopenable_store_refuse_internal() {
    let bridge = crate::testing::TestBridge::new();
    let _manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    // Same seeded user/role `token_granting` minted, but the session is
    // bound to a store id that cannot name a file inside the data dir.
    bridge.sessions().write().unwrap().insert(
        "s22a-bad-store-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-pin-sync:manage".into(),
            "role-pin-sync:manage".into(),
            "terminal-pin".into(),
            "../escape".into(),
            "instance-pin".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let bad = "s22a-bad-store-token";
    let ctx = bridge.ctx();

    // Every door must refuse as Internal naming the store open — never
    // fall back to the global DB or another store, and never panic.
    macro_rules! refused {
        ($label:expr, $call:expr) => {{
            let err = $call.await.expect_err($label);
            assert!(
                matches!(&err, BridgeError::Internal(msg) if msg.contains("opening store db") || msg.contains("refused store id")),
                "{}: {err:?}",
                $label
            );
        }};
    }
    refused!("get settings", get_sync_settings_scoped(&ctx, bad));
    refused!(
        "update settings",
        update_sync_settings_scoped(
            &ctx,
            bad,
            UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.com".into()),
                api_key: None,
                enabled: true,
            },
        )
    );
    refused!("get pg settings", get_pg_sync_settings_scoped(&ctx, bad));
    refused!(
        "update pg settings",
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
    );
    refused!("request token", request_sync_token_scoped(&ctx, bad));
    refused!("get plan", get_sync_plan_scoped(&ctx, bad));
    refused!("probe", test_sync_connection_scoped(&ctx, bad));
    refused!("run", sync_run_scoped(&ctx, bad));
    refused!(
        "pull",
        sync_pull_scoped(
            &ctx,
            bad,
            SyncPullArgs {
                confirm_destructive: true
            },
            Path::new("/data/kasirmu/s22a-main.db"),
        )
    );
    // The conflict doors under the scoped-store credential policy read
    // credentials through the same unopenable store.
    let mut scoped_ctx = bridge.ctx();
    scoped_ctx.sync_conflict_credentials = crate::ctx::SyncConflictCredentials::ScopedStore;
    refused!(
        "list conflicts",
        list_sync_conflicts_scoped(&scoped_ctx, bad, ListSyncConflictsArgs::default())
    );
    refused!(
        "resolve conflict",
        resolve_sync_conflict_scoped(
            &scoped_ctx,
            bad,
            ResolveSyncConflictArgs {
                id: "conf-1".into(),
                resolution: "local".into(),
            },
        )
    );
}

#[tokio::test]
async fn s22a_sync_run_second_batch_failure_keeps_first_batch_totals() {
    // A plan gate / transport failure on batch two must report batch
    // one's synced total, not zero: those items really left the queue,
    // and reporting 0 would invite a duplicate re-push of money rows.
    for (code, body, plan_required, needle) in [
        (403_u16, r#"{"error":"plan_required"}"#, true, "paid plan"),
        (500, r#"{"error":"boom"}"#, false, "500"),
    ] {
        let accepted = format!(
            r#"{{"results":[{}]}}"#,
            vec![r#"{"outcome":"accepted"}"#; 100].join(",")
        );
        let (url, server) = s17_server(vec![(200, accepted), (code, body.to_string())]).await;
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s17_configure(&bridge, &url, Some("key-1"), false);
        {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            let store = Store::new(&db);
            for i in 0..105 {
                store
                    .enqueue_offline_priority(
                        &format!("s22a-item-{i}"),
                        r#"{"n":1}"#,
                        kasirmu_core::offline::SyncPriority::Normal,
                    )
                    .unwrap();
            }
        }
        let result = sync_run_scoped(&bridge.ctx(), &manage).await.unwrap();
        assert_eq!(
            (result.synced, result.failed),
            (100, 0),
            "{code}: first-batch total must survive: {result:?}"
        );
        assert_eq!(result.plan_required, plan_required, "{code}: {result:?}");
        assert!(
            result.error.as_deref().is_some_and(|e| e.contains(needle)),
            "{code}: {result:?}"
        );
        assert_eq!(s17_pending(&bridge), 5, "{code}: batch two stays queued");
        assert_eq!(server.await.unwrap().len(), 2, "{code}: two pushes");
    }
}

#[tokio::test]
async fn s22a_conflict_credentials_db_failure_surfaces_not_empty() {
    // Global-DB policy: a broken settings table is a fault, not "no
    // conflicts" — an empty list would tell a manager the queue is
    // clear when it was never read.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch("ALTER TABLE settings RENAME TO settings_away;")
            .unwrap();
    }
    let err = list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("broken global settings must surface");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("settings")),
        "{err:?}"
    );
    let err = resolve_sync_conflict_scoped(
        &ctx,
        &manage,
        ResolveSyncConflictArgs {
            id: "conf-1".into(),
            resolution: "local".into(),
        },
    )
    .await
    .expect_err("broken global settings must surface on resolve too");
    assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch("ALTER TABLE settings_away RENAME TO settings;")
            .unwrap();
    }

    // Scoped-store policy: the same fault in the session store.
    let mut scoped_ctx = bridge.ctx();
    scoped_ctx.sync_conflict_credentials = crate::ctx::SyncConflictCredentials::ScopedStore;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("ALTER TABLE settings RENAME TO settings_away;")
            .unwrap();
    }
    let err = list_sync_conflicts_scoped(&scoped_ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("broken store settings must surface");
    assert!(
        format!("{err:?}").contains("settings"),
        "the fault names the settings read: {err:?}"
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("ALTER TABLE settings_away RENAME TO settings;")
            .unwrap();
    }
}

#[tokio::test]
async fn s22a_sync_plan_url_without_key_is_not_configured() {
    // Enabled + URL but no API key: the plan door must answer
    // not-configured without touching the network (closed port), not
    // fetch with an empty bearer.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, "http://127.0.0.1:1", None, false);
    let plan = get_sync_plan_scoped(&bridge.ctx(), &manage).await.unwrap();
    assert!(!plan.ok && plan.plan.is_none(), "{plan:?}");
    assert!(plan.status.contains("not configured"), "{}", plan.status);
}

#[tokio::test]
async fn s22a_sync_pull_refresh_retry_failure_reports_and_disposes_backup() {
    // Refresh succeeds, the retried snapshot fetch fails: the fresh
    // key stays stored, the failure is the reported error, and the
    // pre-pull backup is disposed (nothing was applied, so there is
    // nothing to recover — retaining it would strand a plaintext DB
    // clone beside the live file).
    let (url, server) = s17_server(vec![
        (401, r#"{"error":"token_expired"}"#.to_string()),
        (200, r#"{"token":{"token":"fresh-s22a-key"}}"#.to_string()),
        (500, r#"{"error":"snapshot down"}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s22a").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s22a").unwrap();
    }
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let result = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert_eq!(
        (
            result.products_pulled,
            result.tax_rates_pulled,
            result.users_pulled
        ),
        (0, 0, 0),
        "{result:?}"
    );
    assert!(
        result.error.as_deref().is_some_and(|e| e.contains("500")),
        "{result:?}"
    );
    assert_eq!(s17_stored_key(&bridge).as_deref(), Some("fresh-s22a-key"));
    assert_eq!(
        s17_backup_count(&bridge),
        0,
        "backup disposed on fetch failure"
    );
    assert_eq!(server.await.unwrap().len(), 3);
}

// ── Slice 23a: sync doors — poisoned locks, broken/corrupt settings,
// atomic saves, session revocation mid-cycle, truncated conflict body ──

fn s23a_poison_store_lock(bridge: &crate::testing::TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let handle = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("s23a deliberate poison");
    });
    assert!(handle.join().is_err(), "the poisoning thread must panic");
    // The mutex is now poisoned for every later lock attempt.
    assert!(
        bridge
            .db_manager()
            .open_store("store-pin")
            .unwrap()
            .lock()
            .is_err()
    );
}

#[tokio::test]
async fn s23a_poisoned_store_lock_refuses_every_scoped_door() {
    // A poisoned store mutex means a previous holder panicked mid-write:
    // the connection state is unknown, so every door must refuse as
    // Internal naming the lock — never unwrap (panic the command), never
    // fall back to the global DB, and never answer a default DTO that
    // reads as "sync unconfigured".
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s23a_poison_store_lock(&bridge);
    let ctx = bridge.ctx();

    macro_rules! refused {
        ($label:expr, $call:expr) => {{
            let err = $call.await.expect_err($label);
            assert!(
                matches!(&err, BridgeError::Internal(msg) if msg.contains("store db lock")),
                "{}: {err:?}",
                $label
            );
        }};
    }
    refused!("get settings", get_sync_settings_scoped(&ctx, &manage));
    refused!(
        "update settings",
        update_sync_settings_scoped(
            &ctx,
            &manage,
            UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.com".into()),
                api_key: None,
                enabled: true,
            },
        )
    );
    refused!(
        "get pg settings",
        get_pg_sync_settings_scoped(&ctx, &manage)
    );
    refused!(
        "update pg settings",
        update_pg_sync_settings_scoped(
            &ctx,
            &manage,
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
    );
    refused!("request token", request_sync_token_scoped(&ctx, &manage));
    refused!("get plan", get_sync_plan_scoped(&ctx, &manage));
    refused!("probe", test_sync_connection_scoped(&ctx, &manage));
    refused!("run", sync_run_scoped(&ctx, &manage));
    refused!(
        "pull",
        sync_pull_scoped(
            &ctx,
            &manage,
            SyncPullArgs {
                confirm_destructive: true
            },
            Path::new("/data/kasirmu/s23a-main.db"),
        )
    );

    // Conflict doors under the scoped-store credential policy lock the
    // same poisoned store to read credentials.
    let mut scoped_ctx = bridge.ctx();
    scoped_ctx.sync_conflict_credentials = crate::ctx::SyncConflictCredentials::ScopedStore;
    refused!(
        "list conflicts",
        list_sync_conflicts_scoped(&scoped_ctx, &manage, ListSyncConflictsArgs::default())
    );
    refused!(
        "resolve conflict",
        resolve_sync_conflict_scoped(
            &scoped_ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-1".into(),
                resolution: "local".into(),
            },
        )
    );
}

fn s23a_rename_store_settings(bridge: &crate::testing::TestBridge, away: bool) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    let sql = if away {
        "ALTER TABLE settings RENAME TO settings_away;"
    } else {
        "ALTER TABLE settings_away RENAME TO settings;"
    };
    db.execute_batch(sql).unwrap();
}

#[tokio::test]
async fn s23a_broken_settings_table_surfaces_from_every_door() {
    // A missing settings table is a fault, not "unconfigured": doors
    // that answered defaults here would hide a broken store behind a
    // calm Settings screen and a daemon that silently never runs.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();

    s23a_rename_store_settings(&bridge, true);
    macro_rules! refused {
        ($label:expr, $call:expr) => {{
            let err = $call.await.expect_err($label);
            assert!(
                format!("{err:?}").contains("settings"),
                "{}: the fault must name the settings read: {err:?}",
                $label
            );
        }};
    }
    refused!("get settings", get_sync_settings_scoped(&ctx, &manage));
    refused!(
        "update settings",
        update_sync_settings_scoped(
            &ctx,
            &manage,
            UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.com".into()),
                api_key: None,
                enabled: true,
            },
        )
    );
    refused!(
        "get pg settings",
        get_pg_sync_settings_scoped(&ctx, &manage)
    );
    refused!(
        "update pg settings",
        update_pg_sync_settings_scoped(
            &ctx,
            &manage,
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
    );
    refused!("request token", request_sync_token_scoped(&ctx, &manage));
    refused!("get plan", get_sync_plan_scoped(&ctx, &manage));
    refused!("probe", test_sync_connection_scoped(&ctx, &manage));
    refused!("run", sync_run_scoped(&ctx, &manage));
    refused!(
        "pull",
        sync_pull_scoped(
            &ctx,
            &manage,
            SyncPullArgs {
                confirm_destructive: true
            },
            Path::new("/data/kasirmu/s23a-main.db"),
        )
    );
    let mut scoped_ctx = bridge.ctx();
    scoped_ctx.sync_conflict_credentials = crate::ctx::SyncConflictCredentials::ScopedStore;
    refused!(
        "list conflicts scoped",
        list_sync_conflicts_scoped(&scoped_ctx, &manage, ListSyncConflictsArgs::default())
    );
    s23a_rename_store_settings(&bridge, false);

    // The unscoped doors read the global connection: same contract.
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch("ALTER TABLE settings RENAME TO settings_away;")
            .unwrap();
    }
    let err = test_sync_connection(&ctx)
        .await
        .expect_err("broken global settings must surface on the probe");
    assert!(format!("{err:?}").contains("settings"), "{err:?}");
    let err = update_sync_settings(
        &ctx,
        UpdateSyncSettingsArgs {
            server_url: Some("https://sync.example.com".into()),
            api_key: None,
            enabled: true,
        },
    )
    .await
    .expect_err("broken global settings must surface on the save");
    assert!(format!("{err:?}").contains("settings"), "{err:?}");
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s23a".into()),
        device_secret: Some("secret-s23a".into()),
        reason: None,
    };
    let err = store_linked_terminal(&ctx, Some(&cred))
        .await
        .expect_err("a credential that cannot be stored is not stored");
    assert!(format!("{err:?}").contains("settings"), "{err:?}");
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch("ALTER TABLE settings_away RENAME TO settings;")
            .unwrap();
        // Nothing half-landed: no terminal id, sync not enabled.
        assert_eq!(Settings::get_sync_terminal_id(&global).unwrap(), None);
        assert!(!Settings::is_sync_enabled(&global).unwrap());
    }
}

#[tokio::test]
async fn s23a_corrupt_stored_secret_fails_closed_at_every_door() {
    // A ciphertext-shaped value that decrypts under no derivation must
    // refuse, never be handed to the transport as a bearer key and
    // never read as "no key configured" (which would downgrade the
    // probe/plan/conflict doors to unauthenticated answers).
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_server_url(&db, "http://127.0.0.1:1").unwrap();
        Settings::set_sync_enabled(&db, true).unwrap();
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('sync_api_key', 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('pg_sync.password', 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )
        .unwrap();
    }
    let ctx = bridge.ctx();
    assert!(get_sync_settings_scoped(&ctx, &manage).await.is_err());
    assert!(test_sync_connection_scoped(&ctx, &manage).await.is_err());
    assert!(get_sync_plan_scoped(&ctx, &manage).await.is_err());
    assert!(sync_run_scoped(&ctx, &manage).await.is_err());
    assert!(
        sync_pull_scoped(
            &ctx,
            &manage,
            SyncPullArgs {
                confirm_destructive: true
            },
            Path::new("/data/kasirmu/s23a-main.db"),
        )
        .await
        .is_err()
    );
    assert!(get_pg_sync_settings_scoped(&ctx, &manage).await.is_err());
    let mut scoped_ctx = bridge.ctx();
    scoped_ctx.sync_conflict_credentials = crate::ctx::SyncConflictCredentials::ScopedStore;
    let err = list_sync_conflicts_scoped(&scoped_ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("corrupt scoped key must refuse the conflict list");
    // The scoped-store arm propagates the typed core error; the
    // global arm below maps it to Internal. Either way it refuses.
    assert!(
        format!("{err:?}").contains("sync_api_key"),
        "the refusal names the corrupt setting: {err:?}"
    );

    // Global-DB policy twin: probe and conflict list read the global key.
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, "http://127.0.0.1:1").unwrap();
        global
            .execute(
                "INSERT INTO settings (key, value) VALUES ('sync_api_key', 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA') \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )
            .unwrap();
    }
    assert!(test_sync_connection(&ctx).await.is_err());
    let err = list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("corrupt global key must refuse the conflict list");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if !msg.is_empty()),
        "{err:?}"
    );

    // The PG DTO free function on its own connection.
    let conn = crate::testing::temp_conn();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('pg_sync.password', 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA')",
        [],
    )
    .unwrap();
    assert!(run_get_pg_sync_settings(&conn).is_err());
}

#[test]
fn s23a_settings_saves_roll_back_atomically_on_a_late_failure() {
    // Both saves claim one transaction. A failure on the LAST write
    // must roll the earlier writes back: a half-saved target (new URL,
    // old key, still disabled — or new PG host with the old password)
    // is a configuration nobody chose.
    let conn = crate::testing::temp_conn();
    update_sync_settings_data(
        &conn,
        &UpdateSyncSettingsArgs {
            server_url: Some("https://old.example.com".into()),
            api_key: Some("old-key".into()),
            enabled: false,
        },
    )
    .unwrap();
    // The enabled flag is written last, as the value '1'.
    conn.execute_batch(
        "CREATE TRIGGER s23a_boom_ins BEFORE INSERT ON settings \
         WHEN NEW.value = '1' BEGIN SELECT RAISE(ABORT, 's23a boom'); END; \
         CREATE TRIGGER s23a_boom_upd BEFORE UPDATE ON settings \
         WHEN NEW.value = '1' BEGIN SELECT RAISE(ABORT, 's23a boom'); END;",
    )
    .unwrap();
    let err = update_sync_settings_data(
        &conn,
        &UpdateSyncSettingsArgs {
            server_url: Some("https://new.example.com".into()),
            api_key: Some("new-key".into()),
            enabled: true,
        },
    )
    .expect_err("the late enabled write must fail the save");
    assert!(format!("{err:?}").contains("s23a boom"), "{err:?}");
    conn.execute_batch("DROP TRIGGER s23a_boom_ins; DROP TRIGGER s23a_boom_upd;")
        .unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://old.example.com"),
        "the URL write rolled back with the failed save"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("old-key")
    );
    assert!(!Settings::is_sync_enabled(&conn).unwrap());

    // PG twin: the user field is written after enabled/host/port/dbname.
    update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: false,
            host: Some("old-host".into()),
            port: Some("5432".into()),
            dbname: Some("old-db".into()),
            user: Some("old-user".into()),
            password: Some("old-pass".into()),
            require_tls: Some(true),
        },
    )
    .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER s23a_pg_boom_ins BEFORE INSERT ON settings \
         WHEN NEW.value = 's23a-boom-user' BEGIN SELECT RAISE(ABORT, 's23a pg boom'); END; \
         CREATE TRIGGER s23a_pg_boom_upd BEFORE UPDATE ON settings \
         WHEN NEW.value = 's23a-boom-user' BEGIN SELECT RAISE(ABORT, 's23a pg boom'); END;",
    )
    .unwrap();
    let err = update_pg_sync_settings_data(
        &conn,
        &UpdatePgSyncSettingsArgs {
            enabled: true,
            host: Some("new-host".into()),
            port: Some("6432".into()),
            dbname: Some("new-db".into()),
            user: Some("s23a-boom-user".into()),
            password: Some("new-pass".into()),
            require_tls: Some(false),
        },
    )
    .expect_err("the user write must fail the PG save");
    assert!(format!("{err:?}").contains("s23a pg boom"), "{err:?}");
    conn.execute_batch("DROP TRIGGER s23a_pg_boom_ins; DROP TRIGGER s23a_pg_boom_upd;")
        .unwrap();
    let dto = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!dto.enabled, "the enabled write rolled back");
    assert_eq!(dto.host.as_deref(), Some("old-host"));
    assert_eq!(dto.port.as_deref(), Some("5432"));
    assert_eq!(dto.dbname.as_deref(), Some("old-db"));
    assert_eq!(dto.user.as_deref(), Some("old-user"));
    assert!(dto.has_password);
    assert!(
        dto.require_tls,
        "the TLS requirement survived the failed save"
    );
    assert_eq!(
        Settings::get_pg_sync_password(&conn).unwrap().as_deref(),
        Some("old-pass")
    );
}

#[tokio::test]
async fn s23a_store_linked_terminal_mint_persist_failure_surfaces() {
    // The link earned a credential and the server minted a token, but
    // persisting that token fails: the caller must see the failure,
    // not Ok(true) over a half-configured install. The terminal
    // credential itself is already stored (the daemon can refresh
    // from it), which is exactly why surfacing — not rolling back —
    // is the contract pinned here.
    let (url, server) = s17_server(vec![(
        200,
        r#"{"token":{"token":"minted-s23a-key"}}"#.to_string(),
    )])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        global
            .execute_batch(
                "CREATE TRIGGER s23a_key_boom_ins BEFORE INSERT ON settings \
                 WHEN NEW.key = 'sync_api_key' BEGIN SELECT RAISE(ABORT, 's23a key boom'); END; \
                 CREATE TRIGGER s23a_key_boom_upd BEFORE UPDATE ON settings \
                 WHEN NEW.key = 'sync_api_key' BEGIN SELECT RAISE(ABORT, 's23a key boom'); END;",
            )
            .unwrap();
    }
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s23a".into()),
        device_secret: Some("secret-s23a".into()),
        reason: None,
    };
    let err = store_linked_terminal(&ctx, Some(&cred))
        .await
        .expect_err("the minted token could not be persisted");
    assert!(format!("{err:?}").contains("s23a key boom"), "{err:?}");
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch("DROP TRIGGER s23a_key_boom_ins; DROP TRIGGER s23a_key_boom_upd;")
            .unwrap();
        assert_eq!(
            Settings::get_sync_terminal_id(&global).unwrap().as_deref(),
            Some("term-s23a")
        );
        assert!(Settings::is_sync_enabled(&global).unwrap());
        assert_eq!(Settings::get_sync_api_key(&global).unwrap(), None);
    }
    assert_eq!(server.await.unwrap().len(), 1, "one mint request");
}

#[tokio::test]
async fn s23a_session_revoked_mid_sync_run_stops_the_cycle() {
    // Revocation during the refresh: the fresh key must NOT be
    // persisted under a session that no longer exists, and the queue
    // item stays pending.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let sessions = bridge.sessions();
    let revoked = manage.clone();
    let (url, server) = s21b_hooked_server(
        vec![
            (401, r#"{"error":"token_expired"}"#.to_string()),
            (200, r#"{"token":{"token":"fresh-s23a-key"}}"#.to_string()),
        ],
        1,
        move || {
            sessions.write().unwrap().remove(&revoked);
        },
    )
    .await;
    s17_configure(&bridge, &url, Some("stale-key"), true);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s23a").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s23a").unwrap();
    }
    let err = sync_run_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("a revoked session must stop the run");
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert_eq!(s17_pending(&bridge), 1, "the item stays queued");
    assert_eq!(
        s17_stored_key(&bridge).as_deref(),
        Some("stale-key"),
        "the fresh key is not persisted for a revoked session"
    );
    assert_eq!(server.await.unwrap().len(), 2, "push + refresh only");
}

#[tokio::test]
async fn s23a_session_revoked_after_accepted_push_leaves_item_pending() {
    // The server accepted the batch but the session died before the
    // write-back phase: the item must stay pending locally (the
    // re-push is absorbed by the duplicate-id outcome), never be
    // marked synced by a phase running without a session.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let sessions = bridge.sessions();
    let revoked = manage.clone();
    let (url, server) = s21b_hooked_server(
        vec![(200, r#"{"results":[{"outcome":"accepted"}]}"#.to_string())],
        0,
        move || {
            sessions.write().unwrap().remove(&revoked);
        },
    )
    .await;
    s17_configure(&bridge, &url, Some("key-1"), true);
    let err = sync_run_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("a revoked session must stop the write-back");
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert_eq!(
        s17_pending(&bridge),
        1,
        "not marked synced without a session"
    );
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn s23a_session_revoked_mid_sync_pull_applies_nothing() {
    // Pull twin: revocation during the refresh stops the cycle
    // before any backup is taken or snapshot applied, and the fresh
    // key is not persisted.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let sessions = bridge.sessions();
    let revoked = manage.clone();
    let (url, server) = s21b_hooked_server(
        vec![
            (401, r#"{"error":"token_expired"}"#.to_string()),
            (200, r#"{"token":{"token":"fresh-s23a-key"}}"#.to_string()),
        ],
        1,
        move || {
            sessions.write().unwrap().remove(&revoked);
        },
    )
    .await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s23a").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s23a").unwrap();
    }
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let err = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .expect_err("a revoked session must stop the pull");
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert_eq!(s17_stored_key(&bridge).as_deref(), Some("stale-key"));
    assert_eq!(s17_backup_count(&bridge), 0, "no backup for a stopped pull");
    assert_eq!(server.await.unwrap().len(), 2, "snapshot + refresh only");
}

#[tokio::test]
async fn s23a_conflict_list_truncated_body_is_a_read_failure() {
    // A body that ends before its Content-Length is a transport
    // failure, not an empty conflict queue: a manager must never be
    // told "no conflicts" because the answer was cut off.
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let _ = read_http_request(&mut socket).await;
            // Promise 100 bytes, send 2, then close.
            let _ = socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{}",
                )
                .await;
            let _ = socket.shutdown().await;
        }
    });
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        Settings::set_sync_api_key(&global, "key-1").unwrap();
    }
    let err = list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
        .await
        .expect_err("a truncated body must not read as an empty queue");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("conflict list read failed")),
        "{err:?}"
    );
    server.await.unwrap();
}

// ── Slice 24a: sync doors — store faults that arrive MID-CYCLE ────
//
// The scoped doors' first store access is already pinned against a
// poisoned lock (s23a), an unopenable store id (s22a) and a broken
// settings table (s23a). What none of those reach is the SECOND and
// later store accesses inside one push/pull cycle: the credentials
// read after a 401, the fresh-key persist after a refresh, the
// write-back after an accepted push, the backup and apply phases of
// a pull. Each carries its own open/lock error mapping, and a fault
// landing there must surface as Internal — never as a synced count,
// a persisted key, or an applied snapshot the store never took.
//
// The fault is injected from the loopback server's hook, at the exact
// HTTP boundary after which the phase under test runs: either the
// store mutex is poisoned (a previous holder panicked mid-write) or
// the store is closed out of the manager cache and its file replaced
// by a directory, so the next open fails the way a damaged data
// directory fails.

/// (label, scripted responses, hook index, expected request count)
type S24aScenario = (&'static str, Vec<(u16, String)>, usize, usize);

#[derive(Clone, Copy)]
enum S24aStoreFault {
    PoisonLock,
    BlockOpen,
}

impl S24aStoreFault {
    fn label(self) -> &'static str {
        match self {
            Self::PoisonLock => "poisoned store lock",
            Self::BlockOpen => "blocked store open",
        }
    }

    fn needle(self) -> &'static str {
        match self {
            Self::PoisonLock => "store db lock",
            Self::BlockOpen => "opening store db",
        }
    }
}

/// The hook that lands `fault` on the session store (`store-pin`)
/// while a sync cycle is between HTTP phases.
fn s24a_fault_hook(
    bridge: &crate::testing::TestBridge,
    fault: S24aStoreFault,
) -> Box<dyn FnOnce() + Send + 'static> {
    match fault {
        S24aStoreFault::PoisonLock => {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            Box::new(move || {
                let poisoner = std::thread::spawn(move || {
                    let _guard = conn.lock().unwrap();
                    panic!("s24a deliberate poison");
                });
                assert!(poisoner.join().is_err(), "the poisoning thread must panic");
            })
        }
        S24aStoreFault::BlockOpen => {
            let manager = bridge.db_manager().clone();
            let path = manager.checked_store_db_path("store-pin").unwrap();
            Box::new(move || {
                manager.close_store("store-pin");
                std::fs::rename(&path, path.with_extension("s24a-away")).unwrap();
                std::fs::create_dir(&path).unwrap();
            })
        }
    }
}

/// Undo `BlockOpen` so the store can be reopened and its state read:
/// the database file was renamed aside, never deleted, precisely so
/// the assertions below read the state the faulted cycle left.
fn s24a_restore_blocked_open(bridge: &crate::testing::TestBridge) {
    let manager = bridge.db_manager();
    let path = manager.checked_store_db_path("store-pin").unwrap();
    manager.close_store("store-pin");
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(path.with_extension("s24a-away"), &path).unwrap();
}

/// `(pending queue depth, stored sync key, pulled-product count)` as
/// the faulted cycle left them. A poisoned mutex cannot be read
/// through, so that arm reads the database file directly; a blocked
/// open is restored first and read through the manager.
fn s24a_store_state(
    bridge: &crate::testing::TestBridge,
    fault: S24aStoreFault,
) -> (usize, Option<String>, i64) {
    let read = |db: &Connection| {
        let pending = Store::new(db).list_pending_offline().unwrap().len();
        let key = Settings::get_sync_api_key(db).unwrap();
        let pulled: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM products WHERE sku = 'S24A-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        (pending, key, pulled)
    };
    match fault {
        S24aStoreFault::PoisonLock => {
            let path = bridge
                .db_manager()
                .checked_store_db_path("store-pin")
                .unwrap();
            let conn = Connection::open(&path).unwrap();
            read(&conn)
        }
        S24aStoreFault::BlockOpen => {
            s24a_restore_blocked_open(bridge);
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            read(&db)
        }
    }
}

fn s24a_seed_terminal_credentials(bridge: &crate::testing::TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    Settings::set_sync_terminal_id(&db, "term-s24a").unwrap();
    Settings::set_sync_terminal_secret(&db, "secret-s24a").unwrap();
}

#[tokio::test]
async fn s24a_sync_run_store_fault_mid_cycle_surfaces_and_keeps_queue() {
    // Three phases, each faulted at its own HTTP boundary. In every
    // case the answer is the Internal fault, the queue item stays
    // pending, and no fresh key is persisted: a cycle that could not
    // reach its store must not report progress it did not record.
    let scenarios: [S24aScenario; 3] = [
        (
            "credentials read after a 401",
            vec![(401, r#"{"error":"token_expired"}"#.to_string())],
            0,
            1,
        ),
        (
            "fresh-key persist after a refresh",
            vec![
                (401, r#"{"error":"token_expired"}"#.to_string()),
                (200, r#"{"token":{"token":"fresh-s24a-key"}}"#.to_string()),
            ],
            1,
            2,
        ),
        (
            "write-back after an accepted push",
            vec![(200, r#"{"results":[{"outcome":"accepted"}]}"#.to_string())],
            0,
            1,
        ),
    ];
    for fault in [S24aStoreFault::PoisonLock, S24aStoreFault::BlockOpen] {
        for (label, responses, hook_at, expected_requests) in &scenarios {
            let bridge = crate::testing::TestBridge::new();
            let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
            let (url, server) =
                s21b_hooked_server(responses.clone(), *hook_at, s24a_fault_hook(&bridge, fault))
                    .await;
            s17_configure(&bridge, &url, Some("stale-key"), true);
            s24a_seed_terminal_credentials(&bridge);

            let err = sync_run_scoped(&bridge.ctx(), &manage)
                .await
                .expect_err("a store fault mid-cycle must surface, not report a sync");
            assert!(
                matches!(&err, BridgeError::Internal(msg) if msg.contains(fault.needle())),
                "{} / {label}: {err:?}",
                fault.label()
            );
            assert_eq!(
                server.await.unwrap().len(),
                *expected_requests,
                "{} / {label}: the cycle stops at the faulted phase",
                fault.label()
            );
            let (pending, key, _) = s24a_store_state(&bridge, fault);
            assert_eq!(
                pending,
                1,
                "{} / {label}: the item stays queued",
                fault.label()
            );
            assert_eq!(
                key.as_deref(),
                Some("stale-key"),
                "{} / {label}: no fresh key is persisted past the fault",
                fault.label()
            );
        }
    }
}

#[tokio::test]
async fn s24a_sync_pull_store_fault_mid_cycle_applies_nothing() {
    // The pull twin: credentials, persist and backup phases faulted
    // at their HTTP boundaries. Nothing is applied, no recovery
    // backup is stranded beside the live database, and the stored
    // key is untouched.
    let snapshot = r#"{"version":1,"products":[{"id":null,"sku":"S24A-1","name":"Pulled Widget","price_minor":15000,"currency":"IDR","category_id":null,"barcode":null,"created_at":null,"updated_at":null,"price_updated_at":null,"track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#;
    let scenarios: [S24aScenario; 3] = [
        (
            "credentials read after a 401",
            vec![(401, r#"{"error":"token_expired"}"#.to_string())],
            0,
            1,
        ),
        (
            "fresh-key persist after a refresh",
            vec![
                (401, r#"{"error":"token_expired"}"#.to_string()),
                (200, r#"{"token":{"token":"fresh-s24a-key"}}"#.to_string()),
            ],
            1,
            2,
        ),
        (
            "backup phase after a fetched snapshot",
            vec![(200, snapshot.to_string())],
            0,
            1,
        ),
    ];
    for fault in [S24aStoreFault::PoisonLock, S24aStoreFault::BlockOpen] {
        for (label, responses, hook_at, expected_requests) in &scenarios {
            let bridge = crate::testing::TestBridge::new();
            let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
            let (url, server) =
                s21b_hooked_server(responses.clone(), *hook_at, s24a_fault_hook(&bridge, fault))
                    .await;
            s17_configure(&bridge, &url, Some("stale-key"), false);
            s24a_seed_terminal_credentials(&bridge);
            let main_db = bridge
                .db_manager()
                .checked_store_db_path("store-pin")
                .unwrap()
                .with_file_name("main.db");

            let err = sync_pull_scoped(
                &bridge.ctx(),
                &manage,
                SyncPullArgs {
                    confirm_destructive: true,
                },
                &main_db,
            )
            .await
            .expect_err("a store fault mid-pull must surface, not report a pull");
            assert!(
                matches!(&err, BridgeError::Internal(msg) if msg.contains(fault.needle())),
                "{} / {label}: {err:?}",
                fault.label()
            );
            assert_eq!(
                server.await.unwrap().len(),
                *expected_requests,
                "{} / {label}: the pull stops at the faulted phase",
                fault.label()
            );
            assert_eq!(
                s17_backup_count(&bridge),
                0,
                "{} / {label}: no backup is stranded by a faulted pull",
                fault.label()
            );
            let (_, key, pulled) = s24a_store_state(&bridge, fault);
            assert_eq!(
                pulled,
                0,
                "{} / {label}: the snapshot is not applied",
                fault.label()
            );
            assert_eq!(
                key.as_deref(),
                Some("stale-key"),
                "{} / {label}: no fresh key is persisted past the fault",
                fault.label()
            );
        }
    }
}

#[tokio::test]
async fn s24a_sync_pull_unopenable_store_refuses_before_any_fetch() {
    // The pull's first store access sits behind the checked-path
    // gate, so s22a's escaping store id never reaches it. A store id
    // that names a valid path whose file cannot be opened (a
    // directory sits where the database belongs) must refuse as
    // Internal naming the open — never as "not configured", which
    // would tell the operator to configure a store that is damaged.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    std::fs::create_dir_all(store_db.parent().unwrap()).unwrap();
    std::fs::create_dir(&store_db).unwrap();
    let main_db = store_db.with_file_name("main.db");

    let err = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .expect_err("an unopenable store must refuse the pull");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("opening store db")),
        "{err:?}"
    );
    assert_eq!(
        s17_backup_count(&bridge),
        0,
        "no backup is taken for a pull that never opened its store"
    );
}

#[tokio::test]
async fn s24a_probe_without_a_url_answers_not_configured_and_no_auth_verdict() {
    // The release build's unconfigured answer: a debug build always
    // falls back to the local probe URL, so this arm is pinned at
    // the shared helper both doors call. `auth: None` is the point —
    // no credential check was made, so the status bar must not draw
    // a verdict over a key that was never presented.
    let none = probe_resolved_sync_url(None, Some("key-1")).await;
    assert!(!none.ok, "{none:?}");
    assert_eq!(none.status, "No server URL configured");
    assert_eq!(none.latency_ms, None);
    assert_eq!(none.auth, None);

    // The Some arm really probes the URL it was given.
    let (url, server) = s17_server(vec![(200, r#"{"status":"ok"}"#.to_string())]).await;
    let some = probe_resolved_sync_url(Some(url), None).await;
    assert!(some.ok, "{some:?}");
    assert!(some.latency_ms.is_some(), "{some:?}");
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /health "), "{}", requests[0]);
}

/// The pre-session probe must never present credentials to a stored
/// URL the enabled-target validator would refuse. A disabled save
/// stores any spelling (operator mid-edit) while preserving the API
/// key, so a credential-bearing base can sit in settings; probing it
/// would send URL basic-auth plus the stored bearer to that host on
/// an unauthenticated lock-screen poll, and a transport error could
/// echo the embedded password back in the status line.
#[tokio::test]
async fn s33_probe_refuses_credential_bearing_stored_url_without_egress() {
    let (url, server) = s17_server(vec![
        (200, r#"{"status":"ok"}"#.to_string()),
        (200, r#"{"plan":"pro"}"#.to_string()),
    ])
    .await;
    let credential_url = url.replacen("http://", "http://probe-user:probe-pass@", 1);
    let probe = probe_resolved_sync_url(Some(credential_url), Some("probe-key")).await;
    assert!(!probe.ok, "{probe:?}");
    assert_eq!(probe.status, "Configured sync server URL is not usable");
    assert_eq!(probe.latency_ms, None);
    assert_eq!(probe.auth, None);
    assert!(!probe.status.contains("probe-pass"), "{probe:?}");
    // The probe is sequential: any request it was going to make has
    // already been made by the time it returns.
    let requests = tokio::time::timeout(std::time::Duration::from_millis(300), server).await;
    assert!(requests.is_err(), "unusable URL must see no egress");
}

// ── Slice 29b: sync target/credential spelling and conflict-id doors ──
//
// The enabled-target validators checked shape by prefix, so a
// hostless or credential-bearing URL and a whitespace-bearing PG
// host saved as "configured" and failed every cycle invisibly.
// The linked-terminal door accepted empty halves of an issued
// credential. And the conflict resolve interpolated its id into
// the request path raw, so a crafted id could address a different
// endpoint under the stored bearer key.

#[test]
fn s29b_enabling_sync_requires_a_real_host_without_credentials() {
    for bad in [
        "https://?tenant=1",
        "https://#frag",
        "http://a b",
        "http://:8080",
        "https://host:99999",
        "http://[::1",
        "https://user:pass@sync.example.com",
        "https://sync.example.com?tenant=1",
        "https://sync.example.com/prefix#frag",
    ] {
        let err = validate_sync_target(Some(bad), true)
            .expect_err("an unusable enabled target must refuse");
        assert!(matches!(err, BridgeError::Invalid(_)), "{bad:?}: {err:?}");
        // Disabled saves stay permissive: the operator may be mid-edit.
        assert!(validate_sync_target(Some(bad), false).is_ok(), "{bad:?}");
    }
    for good in [
        "http://127.0.0.1:8080",
        "https://sync.example.com",
        " https://sync.example.com/prefix ",
    ] {
        assert!(
            validate_sync_target(Some(good), true).is_ok(),
            "{good:?} is a usable target"
        );
    }
}

#[test]
fn s29b_enabling_pg_sync_refuses_whitespace_bearing_fields() {
    let conn = crate::testing::temp_conn();
    let args = |host: &str, port: &str, dbname: &str, user: &str| UpdatePgSyncSettingsArgs {
        enabled: true,
        host: Some(host.into()),
        port: Some(port.into()),
        dbname: Some(dbname.into()),
        user: Some(user.into()),
        password: None,
        require_tls: None,
    };
    for bad in [
        args("db host", "5432", "kasir", "sync"),
        args("db.example.com", "+5432", "kasir", "sync"),
        args("db.example.com", "54 32", "kasir", "sync"),
        args("db.example.com", "5432", "kasir db", "sync"),
        args("db.example.com", "5432", "kasir", "sync user"),
    ] {
        let err = update_pg_sync_settings_data(&conn, &bad)
            .expect_err("a whitespace-bearing PG target must refuse while enabled");
        assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    }
    assert!(
        !run_get_pg_sync_settings(&conn).unwrap().enabled,
        "no refused save enabled PG sync"
    );
    // Control: the same shape with clean fields saves.
    update_pg_sync_settings_data(&conn, &args("db.example.com", "5432", "kasir", "sync"))
        .expect("a clean PG target saves");
    assert!(run_get_pg_sync_settings(&conn).unwrap().enabled);
}

#[tokio::test]
async fn s29b_store_linked_terminal_empty_halves_refuse() {
    // issued:true with an empty half is the same server contract
    // violation as a missing half: storing it would enable sync
    // under a blank identity the daemon can never authenticate.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    for (terminal_id, device_secret) in [
        ("", "secret-s29b"),
        ("term-s29b", ""),
        ("   ", "secret-s29b"),
        ("term-s29b", "   "),
    ] {
        let cred = kasirmu_core::desktop_link::TerminalCredential {
            issued: true,
            terminal_id: Some(terminal_id.into()),
            device_secret: Some(device_secret.into()),
            reason: None,
        };
        let err = store_linked_terminal(&ctx, Some(&cred))
            .await
            .expect_err("an issued credential with an empty half must refuse");
        assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
    }
    let global = ctx.lock_global().await;
    assert!(
        !Settings::is_sync_enabled(&global).unwrap(),
        "a refused credential must not enable sync"
    );
    assert_eq!(Settings::get_sync_terminal_id(&global).unwrap(), None);
}

#[tokio::test]
async fn s29b_conflict_resolve_encodes_the_id_as_one_path_segment() {
    // The id is caller-supplied and the request carries the stored
    // bearer key: interpolated raw, "a/b?admin=1" or "../tokens"
    // would address a different endpoint than the conflict row.
    // Encoded as one segment, the server sees the id and only the id.
    let (url, server) = s17_server(vec![(200, "{}".to_string()), (200, "{}".to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        Settings::set_sync_api_key(&global, "key-s29b").unwrap();
    }
    for id in ["a/b?admin=1#frag", "../tokens"] {
        assert!(
            resolve_sync_conflict_scoped(
                &ctx,
                &manage,
                ResolveSyncConflictArgs {
                    id: id.into(),
                    resolution: "local".into(),
                },
            )
            .await
            .unwrap(),
            "{id:?} resolves as a conflict id, not a path"
        );
    }
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[0].starts_with("POST /api/sync/conflicts/a%2Fb%3Fadmin%3D1%23frag/resolve "),
        "{}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("POST /api/sync/conflicts/..%2Ftokens/resolve "),
        "{}",
        requests[1]
    );
}

#[tokio::test]
async fn s29b_partial_terminal_credentials_never_present_half_a_login() {
    // Only one half stored (a half-finished link, a cleared secret):
    // the refresh must fall back to the label-only mint, never
    // present a client_id without its secret or the reverse. Both
    // the push and pull twins carry the same credential read.
    for half in ["id-only", "secret-only"] {
        let (url, server) = s17_server(vec![
            (401, r#"{"error":"token_expired"}"#.to_string()),
            (500, r#"{"error":"mint down"}"#.to_string()),
        ])
        .await;
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s17_configure(&bridge, &url, Some("stale-key"), true);
        {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            if half == "id-only" {
                Settings::set_sync_terminal_id(&db, "term-s29b").unwrap();
            } else {
                Settings::set_sync_terminal_secret(&db, "secret-s29b").unwrap();
            }
        }
        let result = sync_run_scoped(&bridge.ctx(), &manage).await.unwrap();
        assert_eq!((result.synced, result.failed), (0, 0), "{half}: {result:?}");
        assert_eq!(s17_pending(&bridge), 1, "{half}: the item stays queued");
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2, "{half}: push + mint, no retry");
        assert!(
            !requests[1].contains("client_id") && !requests[1].contains("secret-s29b"),
            "{half}: half a credential must not be presented: {}",
            requests[1]
        );
    }

    // Pull twin, id-only.
    let (url, server) = s17_server(vec![
        (401, r#"{"error":"token_expired"}"#.to_string()),
        (500, r#"{"error":"mint down"}"#.to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_terminal_id(&db, "term-s29b").unwrap();
    }
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let result = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert_eq!(
        (
            result.products_pulled,
            result.tax_rates_pulled,
            result.users_pulled
        ),
        (0, 0, 0),
        "{result:?}"
    );
    assert!(result.error.is_some(), "{result:?}");
    assert_eq!(
        s17_backup_count(&bridge),
        0,
        "a failed fetch retains no backup"
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2, "snapshot + mint, no retry");
    assert!(
        !requests[1].contains("client_id"),
        "half a credential must not be presented: {}",
        requests[1]
    );
}

// ── Slice 30b: sync fault doors ─────────────────────────────────────
//
// The slice-23a sweep broke the whole settings table, which only ever
// faults the FIRST write/read of each door. The arms behind it — the
// API-key and PG password/TLS writes, the linked-terminal secret and
// enabled writes, the refresh-phase credential/persist/retry-config
// reads — had never faulted. A fault there swallowed or half-applied
// would leave a configuration nobody chose: a new URL under an old
// key, a terminal id with no secret, a push reported synced while
// its queue never moved.

/// Fault every write of one settings key, leaving the others writable.
fn s30b_fail_setting_key(conn: &Connection, key: &str) {
    conn.execute_batch(&format!(
        "CREATE TRIGGER s30b_boom_ins BEFORE INSERT ON settings \
         WHEN NEW.key = '{key}' BEGIN SELECT RAISE(ABORT, 's30b boom {key}'); END; \
         CREATE TRIGGER s30b_boom_upd BEFORE UPDATE ON settings \
         WHEN NEW.key = '{key}' BEGIN SELECT RAISE(ABORT, 's30b boom {key}'); END;"
    ))
    .unwrap();
}

fn s30b_unfail_setting_key(conn: &Connection) {
    conn.execute_batch("DROP TRIGGER s30b_boom_ins; DROP TRIGGER s30b_boom_upd;")
        .unwrap();
}

#[test]
fn s30b_settings_saves_fault_at_each_write_roll_back() {
    // Every write position of both saves, faulted one at a time: the
    // save must refuse naming the fault and the stored configuration
    // must remain exactly the old one — no prefix of the new save may
    // land. The transaction-begin arm is pinned too: a save attempted
    // inside an already-open transaction refuses rather than joining
    // (and being rolled back by) somebody else's unit of work.
    let conn = crate::testing::temp_conn();
    let sync_args = |url: &str, key: &str, enabled: bool| UpdateSyncSettingsArgs {
        server_url: Some(url.into()),
        api_key: Some(key.into()),
        enabled,
    };
    update_sync_settings_data(
        &conn,
        &sync_args("https://old.example.com", "old-key", false),
    )
    .unwrap();
    for key in ["sync_server_url", "sync_api_key", "sync_enabled"] {
        s30b_fail_setting_key(&conn, key);
        let err = update_sync_settings_data(
            &conn,
            &sync_args("https://new.example.com", "new-key", true),
        )
        .expect_err("a faulted write must fail the whole save");
        assert!(
            format!("{err:?}").contains(&format!("s30b boom {key}")),
            "{key}: {err:?}"
        );
        s30b_unfail_setting_key(&conn);
        assert_eq!(
            Settings::get_sync_server_url(&conn).unwrap().as_deref(),
            Some("https://old.example.com"),
            "{key}: the URL write must roll back"
        );
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap().as_deref(),
            Some("old-key"),
            "{key}: the key write must roll back"
        );
        assert!(
            !Settings::is_sync_enabled(&conn).unwrap(),
            "{key}: the enabled write must roll back"
        );
    }
    conn.execute_batch("BEGIN").unwrap();
    let err = update_sync_settings_data(
        &conn,
        &sync_args("https://new.example.com", "new-key", true),
    )
    .expect_err("a save inside an open transaction must refuse");
    conn.execute_batch("ROLLBACK").unwrap();
    assert!(
        format!("{err:?}").contains("transaction"),
        "the refusal names the transaction fault: {err:?}"
    );
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://old.example.com"),
        "the refused save wrote nothing"
    );

    // PG twin: seven write positions, same contract. The password and
    // require_tls writes sit last, so a fault there is exactly the
    // half-saved target (new host, old password, TLS stripped) the
    // single transaction exists to prevent.
    let pg_args = |tag: &str, enabled: bool, tls: bool| UpdatePgSyncSettingsArgs {
        enabled,
        host: Some(format!("{tag}-host")),
        port: Some("5432".into()),
        dbname: Some(format!("{tag}-db")),
        user: Some(format!("{tag}-user")),
        password: Some(format!("{tag}-pass")),
        require_tls: Some(tls),
    };
    update_pg_sync_settings_data(&conn, &pg_args("old", false, true)).unwrap();
    for key in [
        "pg_sync.enabled",
        "pg_sync.host",
        "pg_sync.port",
        "pg_sync.dbname",
        "pg_sync.user",
        "pg_sync.password",
        "pg_sync.require_tls",
    ] {
        s30b_fail_setting_key(&conn, key);
        let err = update_pg_sync_settings_data(&conn, &pg_args("new", true, false))
            .expect_err("a faulted PG write must fail the whole save");
        assert!(
            format!("{err:?}").contains(&format!("s30b boom {key}")),
            "{key}: {err:?}"
        );
        s30b_unfail_setting_key(&conn);
        let dto = run_get_pg_sync_settings(&conn).unwrap();
        assert!(!dto.enabled, "{key}: enabled rolled back");
        assert_eq!(dto.host.as_deref(), Some("old-host"), "{key}");
        assert_eq!(dto.dbname.as_deref(), Some("old-db"), "{key}");
        assert_eq!(dto.user.as_deref(), Some("old-user"), "{key}");
        assert!(dto.require_tls, "{key}: TLS requirement survived");
        assert_eq!(
            Settings::get_pg_sync_password(&conn).unwrap().as_deref(),
            Some("old-pass"),
            "{key}: password rolled back"
        );
    }
    conn.execute_batch("BEGIN").unwrap();
    let err = update_pg_sync_settings_data(&conn, &pg_args("new", true, false))
        .expect_err("a PG save inside an open transaction must refuse");
    conn.execute_batch("ROLLBACK").unwrap();
    assert!(
        format!("{err:?}").contains("transaction"),
        "the refusal names the transaction fault: {err:?}"
    );
}

#[tokio::test]
async fn s30b_pg_require_tls_corrupt_value_refuses_not_defaults() {
    // require_tls is the one boolean whose false direction is unsafe:
    // a corrupt stored value must refuse the read, never default to
    // "no TLS" and let the daemon connect in the clear.
    let conn = crate::testing::temp_conn();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('pg_sync.require_tls', 'yes')",
        [],
    )
    .unwrap();
    let err = run_get_pg_sync_settings(&conn)
        .expect_err("a corrupt require_tls value must refuse, not default");
    assert!(
        format!("{err:?}").contains("require_tls"),
        "the refusal names the corrupt setting: {err:?}"
    );
    // Control: the two spellings the writer produces read back exactly.
    conn.execute(
        "UPDATE settings SET value = '1' WHERE key = 'pg_sync.require_tls'",
        [],
    )
    .unwrap();
    assert!(run_get_pg_sync_settings(&conn).unwrap().require_tls);
    conn.execute(
        "UPDATE settings SET value = '0' WHERE key = 'pg_sync.require_tls'",
        [],
    )
    .unwrap();
    assert!(!run_get_pg_sync_settings(&conn).unwrap().require_tls);

    // The scoped door surfaces the same refusal instead of a DTO.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('pg_sync.require_tls', 'yes') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )
        .unwrap();
    }
    let err = get_pg_sync_settings_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("the scoped PG read must refuse a corrupt require_tls");
    assert!(
        format!("{err:?}").contains("require_tls"),
        "the refusal names the corrupt setting: {err:?}"
    );
}

#[tokio::test]
async fn s30b_store_linked_terminal_late_fault_stores_nothing() {
    // The credential store is three writes (id, secret, enabled). A
    // fault on the second or third must not strand a prefix: a
    // terminal id with no secret (or a secret with sync still off)
    // is a half-linked install the daemon can never authenticate,
    // and the link reply that earned the credential is gone.
    for key in ["sync_terminal_secret", "sync_enabled"] {
        let bridge = crate::testing::TestBridge::new();
        let ctx = bridge.ctx();
        {
            let global = ctx.lock_global().await;
            s30b_fail_setting_key(&global, key);
        }
        let cred = kasirmu_core::desktop_link::TerminalCredential {
            issued: true,
            terminal_id: Some("term-s30b".into()),
            device_secret: Some("secret-s30b".into()),
            reason: None,
        };
        let err = store_linked_terminal(&ctx, Some(&cred))
            .await
            .expect_err("a faulted credential write must surface");
        assert!(
            format!("{err:?}").contains(&format!("s30b boom {key}")),
            "{key}: {err:?}"
        );
        let global = ctx.lock_global().await;
        s30b_unfail_setting_key(&global);
        assert_eq!(
            Settings::get_sync_terminal_id(&global).unwrap(),
            None,
            "{key}: no terminal id may strand without its secret"
        );
        assert_eq!(
            Settings::get_sync_terminal_secret(&global).unwrap(),
            None,
            "{key}: no secret may strand from a refused store"
        );
        assert!(
            !Settings::is_sync_enabled(&global).unwrap(),
            "{key}: a refused store must not enable sync"
        );
        drop(global);
        // Control: the same credential stores cleanly once the fault
        // is gone, so the refusal above was the fault, not the shape.
        assert!(
            store_linked_terminal(&ctx, Some(&cred)).await.unwrap(),
            "{key}: control store succeeds"
        );
    }
}

#[test]
fn s30b_prune_undeletable_backup_is_kept_and_not_fatal() {
    // Rotation runs after a pull that already succeeded: a stale
    // backup that cannot be removed (read-only directory) is a
    // disk-space nuisance, never a reason to fail the pull — and it
    // must not be reported as removed while it still sits there.
    use std::os::unix::fs::PermissionsExt;
    let (dir, _scratch) = unique_backup_dir();
    let store_db = store_db_in(&dir, "store-a");
    let stale = write_backup(&store_db, "20260101000000");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let removed = prune_pre_pull_backups(&store_db, 0, None);
    assert!(
        removed.is_empty(),
        "an undeletable backup is not reported removed: {removed:?}"
    );
    assert!(stale.exists(), "the stuck backup is still on disk");
    // Control: once the directory is writable the same prune removes it.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let removed = prune_pre_pull_backups(&store_db, 0, None);
    assert_eq!(removed, vec![stale.clone()]);
    assert!(!stale.exists());
}

/// Seed a ciphertext-shaped terminal secret that decrypts under no
/// derivation, beside a readable terminal id.
fn s30b_seed_corrupt_terminal_secret(bridge: &crate::testing::TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    Settings::set_sync_terminal_id(&db, "term-s30b").unwrap();
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('sync_terminal_secret', \
         'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA') \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn s30b_sync_refresh_corrupt_terminal_secret_surfaces() {
    // After a 401 the refresh reads the terminal credential. A
    // corrupt stored secret must surface as a fault — never be
    // presented to the mint, never read as "no credential" (which
    // would silently downgrade to a label-only mint), and never
    // report a sync that did not happen. Push and pull twins.
    let (url, server) = s17_server(vec![(401, r#"{"error":"token_expired"}"#.to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), true);
    s30b_seed_corrupt_terminal_secret(&bridge);
    let err = sync_run_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("a corrupt terminal secret must fault the push cycle");
    assert!(
        format!("{err:?}").contains("sync_terminal_secret"),
        "the refusal names the corrupt setting: {err:?}"
    );
    assert_eq!(s17_pending(&bridge), 1, "the item stays queued");
    assert_eq!(
        server.await.unwrap().len(),
        1,
        "no mint is attempted with a corrupt secret"
    );

    let (url, server) = s17_server(vec![(401, r#"{"error":"token_expired"}"#.to_string())]).await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    s30b_seed_corrupt_terminal_secret(&bridge);
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let err = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .expect_err("a corrupt terminal secret must fault the pull cycle");
    assert!(
        format!("{err:?}").contains("sync_terminal_secret"),
        "the refusal names the corrupt setting: {err:?}"
    );
    assert_eq!(s17_backup_count(&bridge), 0, "no backup is stranded");
    assert_eq!(
        server.await.unwrap().len(),
        1,
        "no mint is attempted with a corrupt secret"
    );
}

#[tokio::test]
async fn s30b_sync_refresh_persist_fault_surfaces_and_keeps_old_key() {
    // The mint succeeded but persisting the fresh key faults: the
    // cycle must surface the fault and stop — retrying with a key
    // that was never stored, or reporting the queue drained, would
    // both be lies. The old key remains the stored one.
    for pull in [false, true] {
        let (url, server) = s17_server(vec![
            (401, r#"{"error":"token_expired"}"#.to_string()),
            (200, r#"{"token":{"token":"fresh-s30b-key"}}"#.to_string()),
        ])
        .await;
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s17_configure(&bridge, &url, Some("stale-key"), !pull);
        s24a_seed_terminal_credentials(&bridge);
        {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            s30b_fail_setting_key(&db, "sync_api_key");
        }
        let ctx = bridge.ctx();
        let err = if pull {
            let main_db = bridge
                .db_manager()
                .checked_store_db_path("store-pin")
                .unwrap()
                .with_file_name("main.db");
            sync_pull_scoped(
                &ctx,
                &manage,
                SyncPullArgs {
                    confirm_destructive: true,
                },
                &main_db,
            )
            .await
            .map(|_| ())
            .expect_err("a persist fault must fault the pull cycle")
        } else {
            sync_run_scoped(&ctx, &manage)
                .await
                .map(|_| ())
                .expect_err("a persist fault must fault the push cycle")
        };
        assert!(
            format!("{err:?}").contains("s30b boom sync_api_key"),
            "pull={pull}: {err:?}"
        );
        assert_eq!(
            server.await.unwrap().len(),
            2,
            "pull={pull}: push/fetch + mint, no retry past the fault"
        );
        assert_eq!(
            s17_stored_key(&bridge).as_deref(),
            Some("stale-key"),
            "pull={pull}: the old key remains stored"
        );
        if pull {
            assert_eq!(s17_backup_count(&bridge), 0, "no backup is stranded");
        } else {
            assert_eq!(s17_pending(&bridge), 1, "the item stays queued");
        }
    }
}

#[tokio::test]
async fn s30b_sync_refresh_retry_config_fault_surfaces() {
    // The fresh key persists, but the stored config becomes
    // unreadable before the retry read (here a trigger corrupts the
    // key row the persist just wrote). The retry must not proceed
    // on a config it cannot read, and the fault must surface rather
    // than be reported as the original 401 or a drained queue.
    for pull in [false, true] {
        let (url, server) = s17_server(vec![
            (401, r#"{"error":"token_expired"}"#.to_string()),
            (200, r#"{"token":{"token":"fresh-s30b-key"}}"#.to_string()),
        ])
        .await;
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s17_configure(&bridge, &url, Some("stale-key"), !pull);
        s24a_seed_terminal_credentials(&bridge);
        {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            db.execute_batch(
                "CREATE TRIGGER s30b_corrupt_key_ins AFTER INSERT ON settings \
                 WHEN NEW.key = 'sync_api_key' BEGIN \
                 UPDATE settings SET value = \
                 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA' \
                 WHERE key = 'sync_api_key'; END; \
                 CREATE TRIGGER s30b_corrupt_key_upd AFTER UPDATE ON settings \
                 WHEN NEW.key = 'sync_api_key' BEGIN \
                 UPDATE settings SET value = \
                 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA' \
                 WHERE key = 'sync_api_key'; END;",
            )
            .unwrap();
        }
        let ctx = bridge.ctx();
        let err = if pull {
            let main_db = bridge
                .db_manager()
                .checked_store_db_path("store-pin")
                .unwrap()
                .with_file_name("main.db");
            sync_pull_scoped(
                &ctx,
                &manage,
                SyncPullArgs {
                    confirm_destructive: true,
                },
                &main_db,
            )
            .await
            .map(|_| ())
            .expect_err("an unreadable retry config must fault the pull cycle")
        } else {
            sync_run_scoped(&ctx, &manage)
                .await
                .map(|_| ())
                .expect_err("an unreadable retry config must fault the push cycle")
        };
        assert!(
            format!("{err:?}").contains("sync_api_key"),
            "pull={pull}: the refusal names the corrupt setting: {err:?}"
        );
        assert_eq!(
            server.await.unwrap().len(),
            2,
            "pull={pull}: push/fetch + mint, no retry on an unreadable config"
        );
        if pull {
            assert_eq!(s17_backup_count(&bridge), 0, "no backup is stranded");
        } else {
            assert_eq!(s17_pending(&bridge), 1, "the item stays queued");
        }
    }
}

// ── Slice 31d: sync doors — fake-server framing, remaining faults ──
//
// The slice-30 measurement left sync.rs at 861/873 lines: the only
// wholly unexecuted lines were the bounded-conflict-client build
// fallback, and the uncovered regions were fault arms no scenario
// had reached — revocation at the credentials/backup phases, plain
// (unencrypted) settings rows holding a non-text value, a commit
// that itself fails, and a linked-terminal store attempted inside
// an already-open transaction. The same measurement also flaked on
// a fake server that read its request with a single socket read;
// every server in this file now reads through `read_http_request`,
// pinned directly below.

#[tokio::test]
async fn s31d_fake_server_reads_requests_split_across_packets() {
    // The framing contract every fake server in this file relies on:
    // a request is complete only when its headers AND its declared
    // body have arrived, however TCP segments them. Each case keeps
    // the client socket open while the server reads, so a reader
    // that waits for EOF (or answers after one segment) fails here
    // rather than flaking a sync assertion elsewhere.
    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpStream};

    async fn serve_one() -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_http_request(&mut socket).await
        });
        (addr, handle)
    }

    // Content-Length body larger than the read buffer, delivered in
    // pieces, with the header terminator itself split across writes.
    let (addr, server) = serve_one().await;
    let mut client = TcpStream::connect(&addr).await.unwrap();
    let body = "x".repeat(20_000);
    client
        .write_all(
            format!(
                "POST /api/sync/push HTTP/1.1\r\nContent-Length: {}\r",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    client
        .write_all(format!("\n\r\n{}", &body[..9_000]).as_bytes())
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    client.write_all(&body.as_bytes()[9_000..]).await.unwrap();
    let request = tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("a split request must complete without EOF")
        .unwrap();
    assert!(
        request.ends_with(&body),
        "the whole declared body arrived: {} bytes captured",
        request.len()
    );
    drop(client);

    // No body declared: the header block alone completes the
    // request, again without waiting for the client to close.
    let (addr, server) = serve_one().await;
    let mut client = TcpStream::connect(&addr).await.unwrap();
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .await
        .unwrap();
    let request = tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("a bodyless request must complete at its headers")
        .unwrap();
    assert!(request.starts_with("GET /health "), "{request:?}");
    drop(client);

    // Chunked body, split inside a chunk and before the terminator.
    let (addr, server) = serve_one().await;
    let mut client = TcpStream::connect(&addr).await.unwrap();
    client
        .write_all(b"POST /x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel")
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    client.write_all(b"lo\r\n0\r\n\r\n").await.unwrap();
    let request = tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("a split chunked request must complete without EOF")
        .unwrap();
    assert!(
        request.ends_with("5\r\nhello\r\n0\r\n\r\n"),
        "the whole chunked body arrived: {request:?}"
    );
    drop(client);

    // A body that never completes: EOF returns the partial request
    // promptly, so the owning test fails on its captured bytes
    // instead of hanging the suite.
    let (addr, server) = serve_one().await;
    let mut client = TcpStream::connect(&addr).await.unwrap();
    client
        .write_all(b"POST /x HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc")
        .await
        .unwrap();
    client.shutdown().await.unwrap();
    let request = tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("EOF must end an incomplete request")
        .unwrap();
    assert!(request.ends_with("abc"), "{request:?}");
    drop(client);

    // An unparsable Content-Length can never be counted out; EOF is
    // the only end, and what arrived is still returned verbatim.
    let (addr, server) = serve_one().await;
    let mut client = TcpStream::connect(&addr).await.unwrap();
    client
        .write_all(b"POST /x HTTP/1.1\r\nContent-Length: nope\r\n\r\nabc")
        .await
        .unwrap();
    client.shutdown().await.unwrap();
    let request = tokio::time::timeout(std::time::Duration::from_secs(30), server)
        .await
        .expect("EOF must end a request with an unparsable length")
        .unwrap();
    assert!(request.ends_with("abc"), "{request:?}");
}

#[tokio::test]
async fn s31d_conflict_client_build_failure_fails_closed() {
    // A TLS backend that will not initialise must not panic inside
    // the conflict commands, and must not fall back to a plain
    // `Client::new()` either: that fallback was unbounded,
    // proxy-honouring and redirect-following, so the bearer token
    // could be re-aimed exactly when the TLS stack was broken.
    // Failure is `None` (the commands surface an error); the bounded
    // arm is pinned beside it so the helper cannot silently swap
    // which client a successful build returns.
    assert!(
        finish_conflict_client_build::<&str>(Err("tls backend unavailable")).is_none(),
        "a builder failure must fail closed, never fall back to a plain client"
    );

    let (url, server) = s17_server(vec![(200, r#"{"status":"ok"}"#.to_string())]).await;
    let bounded = finish_conflict_client_build::<&str>(Ok(
        bounded_conflict_client().expect("the bounded client must build")
    ))
    .expect("a successful build must keep the bounded client");
    let response = bounded
        .get(format!("{url}/health"))
        .send()
        .await
        .expect("the bounded client must reach the server");
    assert!(response.status().is_success(), "{}", response.status());

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(requests[0].starts_with("GET /health "), "{requests:?}");
}

#[test]
fn conflict_client_builder_is_hardened() {
    // Behavioural proxy proof would need mutating process env, which
    // races parallel tests; reqwest exposes neither proxy nor
    // redirect config at runtime. Pin the builder shape on source,
    // as the image-download client pin does.
    let src = include_str!("sync.rs");
    assert!(
        src.contains(".no_proxy()"),
        "the conflict client must not honour env/system proxies"
    );
    assert!(
        src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the conflict client must not follow redirects with the bearer token"
    );
    assert!(
        !src.contains("reqwest::Client::new()"),
        "no plain Client::new() fallback may return to the conflict path"
    );
}

#[tokio::test]
async fn s31d_session_revoked_at_credentials_and_backup_phases_stops_cycle() {
    // Revocation landing one phase earlier than the s23a scenarios:
    // during the 401 itself, before the terminal credentials are
    // read (push and pull), and during a successful snapshot fetch,
    // before the pre-pull backup. No mint may be attempted for a
    // dead session, and no backup or apply may run under one.
    for pull in [false, true] {
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        let sessions = bridge.sessions();
        let revoked = manage.clone();
        let (url, server) = s21b_hooked_server(
            vec![(401, r#"{"error":"token_expired"}"#.to_string())],
            0,
            move || {
                sessions.write().unwrap().remove(&revoked);
            },
        )
        .await;
        s17_configure(&bridge, &url, Some("stale-key"), !pull);
        s24a_seed_terminal_credentials(&bridge);
        let ctx = bridge.ctx();
        let err = if pull {
            let main_db = bridge
                .db_manager()
                .checked_store_db_path("store-pin")
                .unwrap()
                .with_file_name("main.db");
            sync_pull_scoped(
                &ctx,
                &manage,
                SyncPullArgs {
                    confirm_destructive: true,
                },
                &main_db,
            )
            .await
            .map(|_| ())
            .expect_err("a revoked session must stop the pull before the mint")
        } else {
            sync_run_scoped(&ctx, &manage)
                .await
                .map(|_| ())
                .expect_err("a revoked session must stop the run before the mint")
        };
        assert!(
            matches!(err, BridgeError::InvalidSession),
            "pull={pull}: {err:?}"
        );
        assert_eq!(
            server.await.unwrap().len(),
            1,
            "pull={pull}: the 401 only, no mint for a dead session"
        );
        assert_eq!(
            s17_stored_key(&bridge).as_deref(),
            Some("stale-key"),
            "pull={pull}: the stored key is untouched"
        );
        if pull {
            assert_eq!(s17_backup_count(&bridge), 0, "no backup is stranded");
        } else {
            assert_eq!(s17_pending(&bridge), 1, "the item stays queued");
        }
    }

    // Backup phase: the snapshot arrived, but the session died
    // while it was in flight.
    let snapshot = r#"{"version":1,"products":[{"id":null,"sku":"S31D-1","name":"Pulled Widget","price_minor":15000,"currency":"IDR","category_id":null,"barcode":null,"created_at":null,"updated_at":null,"price_updated_at":null,"track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let sessions = bridge.sessions();
    let revoked = manage.clone();
    let (url, server) = s21b_hooked_server(vec![(200, snapshot.to_string())], 0, move || {
        sessions.write().unwrap().remove(&revoked);
    })
    .await;
    s17_configure(&bridge, &url, Some("key-1"), false);
    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let err = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .expect_err("a revoked session must stop the pull before its backup");
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert_eq!(server.await.unwrap().len(), 1, "one snapshot fetch");
    assert_eq!(
        s17_backup_count(&bridge),
        0,
        "no backup is taken under a dead session"
    );
    let landed: i64 = {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'S31D-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(landed, 0, "the snapshot is not applied");
}

/// Store a non-text (blob) value under a settings key: the shape a
/// corrupted or foreign-written settings row takes. Plain getters
/// must refuse it, never read it as absent or as a default.
fn s31d_blob_setting(conn: &Connection, key: &str) {
    conn.execute(
        &format!(
            "INSERT INTO settings (key, value) VALUES ('{key}', x'00ff') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value"
        ),
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn s31d_blob_corrupt_plain_settings_refuse_not_default() {
    // The encrypted settings already fail closed on a corrupt value
    // (s23a/s30b). The plain rows beside them — PG target fields,
    // the sync-enabled flag, the terminal id, the server URL — read
    // through the same typed getter, and a blob there must surface
    // as a fault at every door that reads it: read as absent, a PG
    // target would silently lose its host, sync would read disabled
    // over a configured install, and a refresh would present half a
    // credential.
    for key in [
        "pg_sync.host",
        "pg_sync.port",
        "pg_sync.dbname",
        "pg_sync.user",
    ] {
        let conn = crate::testing::temp_conn();
        update_pg_sync_settings_data(
            &conn,
            &UpdatePgSyncSettingsArgs {
                enabled: false,
                host: Some("old-host".into()),
                port: Some("5432".into()),
                dbname: Some("old-db".into()),
                user: Some("old-user".into()),
                password: Some("old-pass".into()),
                require_tls: Some(true),
            },
        )
        .unwrap();
        s31d_blob_setting(&conn, key);
        let err = run_get_pg_sync_settings(&conn)
            .expect_err("a blob PG target field must refuse, not read as absent");
        assert!(
            format!("{err:?}").contains("Blob"),
            "{key}: the refusal names the corrupt value type: {err:?}"
        );
        // Control: a text value under the same key reads back.
        conn.execute(
            &format!("UPDATE settings SET value = 'restored' WHERE key = '{key}'"),
            [],
        )
        .unwrap();
        let dto = run_get_pg_sync_settings(&conn).unwrap();
        let field = match key {
            "pg_sync.host" => dto.host.as_deref(),
            "pg_sync.port" => dto.port.as_deref(),
            "pg_sync.dbname" => dto.dbname.as_deref(),
            _ => dto.user.as_deref(),
        };
        assert_eq!(field, Some("restored"), "{key}: control read succeeds");
    }

    // The sync-enabled flag through the scoped settings door.
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s17_configure(&bridge, "https://sync.example.com", Some("key-1"), false);
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        s31d_blob_setting(&db, "sync_enabled");
    }
    let err = get_sync_settings_scoped(&bridge.ctx(), &manage)
        .await
        .expect_err("a blob sync-enabled flag must refuse, not read disabled");
    assert!(format!("{err:?}").contains("Blob"), "{err:?}");
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_enabled(&db, true).unwrap();
    }
    let dto = get_sync_settings_scoped(&bridge.ctx(), &manage)
        .await
        .unwrap();
    assert!(dto.enabled, "control: the repaired flag reads enabled");

    // The terminal id at the refresh credentials read, both cycles:
    // the secret beside it is valid, so only the id read can fault.
    for pull in [false, true] {
        let (url, server) =
            s17_server(vec![(401, r#"{"error":"token_expired"}"#.to_string())]).await;
        let bridge = crate::testing::TestBridge::new();
        let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s17_configure(&bridge, &url, Some("stale-key"), !pull);
        {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            Settings::set_sync_terminal_secret(&db, "secret-s31d").unwrap();
            s31d_blob_setting(&db, "sync_terminal_id");
        }
        let ctx = bridge.ctx();
        let err = if pull {
            let main_db = bridge
                .db_manager()
                .checked_store_db_path("store-pin")
                .unwrap()
                .with_file_name("main.db");
            sync_pull_scoped(
                &ctx,
                &manage,
                SyncPullArgs {
                    confirm_destructive: true,
                },
                &main_db,
            )
            .await
            .map(|_| ())
            .expect_err("a blob terminal id must fault the pull cycle")
        } else {
            sync_run_scoped(&ctx, &manage)
                .await
                .map(|_| ())
                .expect_err("a blob terminal id must fault the push cycle")
        };
        assert!(format!("{err:?}").contains("Blob"), "pull={pull}: {err:?}");
        assert_eq!(
            server.await.unwrap().len(),
            1,
            "pull={pull}: no mint is attempted past the corrupt id"
        );
        if pull {
            assert_eq!(s17_backup_count(&bridge), 0, "no backup is stranded");
        } else {
            assert_eq!(s17_pending(&bridge), 1, "the item stays queued");
        }
    }

    // The server URL read inside the linked-terminal transaction:
    // the credential writes precede it, so its fault must roll the
    // whole store back rather than strand a half-linked install.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        s31d_blob_setting(&global, "sync_server_url");
    }
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s31d".into()),
        device_secret: Some("secret-s31d".into()),
        reason: None,
    };
    let err = store_linked_terminal(&ctx, Some(&cred))
        .await
        .expect_err("a blob server URL must fault the credential store");
    assert!(format!("{err:?}").contains("Blob"), "{err:?}");
    {
        let global = ctx.lock_global().await;
        assert_eq!(
            Settings::get_sync_terminal_id(&global).unwrap(),
            None,
            "no terminal id may strand from the refused store"
        );
        assert_eq!(
            Settings::get_sync_terminal_secret(&global).unwrap(),
            None,
            "no secret may strand from the refused store"
        );
        assert!(
            !Settings::is_sync_enabled(&global).unwrap(),
            "a refused store must not enable sync"
        );
        Settings::set_sync_server_url(&global, "").unwrap();
    }
    assert!(
        store_linked_terminal(&ctx, Some(&cred)).await.unwrap(),
        "control: the same credential stores once the URL row is repaired"
    );
}

/// Arm a deferred foreign-key violation that only the COMMIT of
/// the next settings save can trip: a trigger on the save's last
/// write inserts a row referencing a settings key that does not
/// exist, deferrable until commit. Returns nothing; disarm with
/// `s31d_disarm_commit_fault`.
fn s31d_arm_commit_fault(conn: &Connection, last_write_key: &str) {
    conn.execute_batch(&format!(
        "PRAGMA foreign_keys = ON; \
         CREATE TABLE s31d_commit_fk (\
             k TEXT REFERENCES settings(key) DEFERRABLE INITIALLY DEFERRED); \
         CREATE TRIGGER s31d_commit_ins AFTER INSERT ON settings \
             WHEN NEW.key = '{last_write_key}' \
             BEGIN INSERT INTO s31d_commit_fk VALUES ('s31d-missing-key'); END; \
         CREATE TRIGGER s31d_commit_upd AFTER UPDATE ON settings \
             WHEN NEW.key = '{last_write_key}' \
             BEGIN INSERT INTO s31d_commit_fk VALUES ('s31d-missing-key'); END;"
    ))
    .unwrap();
}

fn s31d_disarm_commit_fault(conn: &Connection) {
    conn.execute_batch(
        "DROP TRIGGER s31d_commit_ins; DROP TRIGGER s31d_commit_upd; \
         DROP TABLE s31d_commit_fk;",
    )
    .unwrap();
}

#[tokio::test]
async fn s31d_commit_fault_rolls_back_settings_and_linked_terminal_saves() {
    // Every write of a save can succeed and the commit still fail
    // (a deferred constraint, a full disk at flush). That failure
    // must surface and leave the old configuration exactly as it
    // was — reporting a save the database rolled back is how an
    // operator ends up syncing against a target nobody chose.
    let conn = crate::testing::temp_conn();
    let sync_args = |url: &str, key: &str, enabled: bool| UpdateSyncSettingsArgs {
        server_url: Some(url.into()),
        api_key: Some(key.into()),
        enabled,
    };
    update_sync_settings_data(
        &conn,
        &sync_args("https://old.example.com", "old-key", false),
    )
    .unwrap();
    s31d_arm_commit_fault(&conn, "sync_enabled");
    let err = update_sync_settings_data(
        &conn,
        &sync_args("https://new.example.com", "new-key", true),
    )
    .expect_err("a failed commit must fail the whole save");
    assert!(
        format!("{err:?}").contains("FOREIGN KEY"),
        "the refusal names the commit fault: {err:?}"
    );
    s31d_disarm_commit_fault(&conn);
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://old.example.com"),
        "the URL write rolled back with the commit"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("old-key"),
        "the key write rolled back with the commit"
    );
    assert!(
        !Settings::is_sync_enabled(&conn).unwrap(),
        "the enabled write rolled back with the commit"
    );
    update_sync_settings_data(
        &conn,
        &sync_args("https://new.example.com", "new-key", true),
    )
    .unwrap();
    assert!(
        Settings::is_sync_enabled(&conn).unwrap(),
        "control save lands"
    );

    // PG twin, faulted at its last write (require_tls).
    let pg_args = |tag: &str, enabled: bool, tls: bool| UpdatePgSyncSettingsArgs {
        enabled,
        host: Some(format!("{tag}-host")),
        port: Some("5432".into()),
        dbname: Some(format!("{tag}-db")),
        user: Some(format!("{tag}-user")),
        password: Some(format!("{tag}-pass")),
        require_tls: Some(tls),
    };
    update_pg_sync_settings_data(&conn, &pg_args("old", false, true)).unwrap();
    s31d_arm_commit_fault(&conn, "pg_sync.require_tls");
    let err = update_pg_sync_settings_data(&conn, &pg_args("new", true, false))
        .expect_err("a failed commit must fail the whole PG save");
    assert!(
        format!("{err:?}").contains("FOREIGN KEY"),
        "the refusal names the commit fault: {err:?}"
    );
    s31d_disarm_commit_fault(&conn);
    let dto = run_get_pg_sync_settings(&conn).unwrap();
    assert!(!dto.enabled, "enabled rolled back with the commit");
    assert_eq!(dto.host.as_deref(), Some("old-host"));
    assert!(dto.require_tls, "the TLS requirement survived the rollback");
    assert_eq!(
        Settings::get_pg_sync_password(&conn).unwrap().as_deref(),
        Some("old-pass"),
        "the password rolled back with the commit"
    );

    // Linked-terminal twin: the credential store's commit fails, so
    // no half of the credential may remain.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        s31d_arm_commit_fault(&global, "sync_enabled");
    }
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s31d".into()),
        device_secret: Some("secret-s31d".into()),
        reason: None,
    };
    let err = store_linked_terminal(&ctx, Some(&cred))
        .await
        .expect_err("a failed commit must fail the credential store");
    assert!(
        format!("{err:?}").contains("FOREIGN KEY"),
        "the refusal names the commit fault: {err:?}"
    );
    {
        let global = ctx.lock_global().await;
        s31d_disarm_commit_fault(&global);
        assert_eq!(Settings::get_sync_terminal_id(&global).unwrap(), None);
        assert_eq!(Settings::get_sync_terminal_secret(&global).unwrap(), None);
        assert!(!Settings::is_sync_enabled(&global).unwrap());
    }
    assert!(
        store_linked_terminal(&ctx, Some(&cred)).await.unwrap(),
        "control: the same credential stores once the fault is disarmed"
    );
}

#[tokio::test]
async fn s31d_store_linked_terminal_inside_open_transaction_refuses() {
    // The credential store opens its own transaction; attempted
    // inside somebody else's, it must refuse rather than join a
    // unit of work whose rollback would silently un-store the
    // credential the link reply earned (the settings-save twin is
    // pinned in s30b).
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        global.execute_batch("BEGIN").unwrap();
    }
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s31d".into()),
        device_secret: Some("secret-s31d".into()),
        reason: None,
    };
    let err = store_linked_terminal(&ctx, Some(&cred))
        .await
        .expect_err("a credential store inside an open transaction must refuse");
    assert!(
        format!("{err:?}").contains("transaction"),
        "the refusal names the transaction fault: {err:?}"
    );
    {
        let global = ctx.lock_global().await;
        global.execute_batch("ROLLBACK").unwrap();
        assert_eq!(Settings::get_sync_terminal_id(&global).unwrap(), None);
        assert_eq!(Settings::get_sync_terminal_secret(&global).unwrap(), None);
        assert!(!Settings::is_sync_enabled(&global).unwrap());
    }
    assert!(
        store_linked_terminal(&ctx, Some(&cred)).await.unwrap(),
        "control: the same credential stores outside the transaction"
    );
}

// ── Slice 32c: sync phases no fault injection could reach ───────────
//
// The slice-31 ranking left sync.rs at 870/878 lines. s24a faulted
// the mid-cycle phases an HTTP boundary precedes, but three phases
// have no such boundary: the push loop's next pending read, the
// post-refresh config re-read in both cycles, and the pull's apply
// after its backup — a store fault there could only be raced, not
// injected, and each phase carried its own copy of the open/lock
// mapping. Those mappings and the two re-read/apply bodies are now
// one named helper each, pinned directly below; the pre-pull backup
// failing in its own right (open and lock answering, the clone
// itself refused) is driven at the door.

#[tokio::test]
async fn s32c_open_and_lock_store_helpers_name_their_faults() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();

    // Control: the session store opens and locks, and the guard
    // answers queries.
    let conn = open_store_conn(&ctx, "store-pin").unwrap();
    {
        let db = lock_store_db(&conn).unwrap();
        let one: i64 = db.query_row("SELECT 1", [], |row| row.get(0)).unwrap();
        assert_eq!(one, 1);
    }

    // A poisoned lock is the Internal fault, named as a lock fault —
    // never a panic propagated into the command, never a silent
    // recovery that reads a half-written store.
    let poisoner = {
        let conn = conn.clone();
        std::thread::spawn(move || {
            let _guard = conn.lock().unwrap();
            panic!("s32c deliberate poison");
        })
    };
    assert!(poisoner.join().is_err(), "the poisoning thread must panic");
    let err = lock_store_db(&conn).expect_err("a poisoned lock must fault");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("store db lock")),
        "{err:?}"
    );

    // A store whose file cannot be opened (a directory sits where
    // the database belongs) is the Internal fault, named as an open
    // fault — never "not configured".
    let blocked = bridge
        .db_manager()
        .checked_store_db_path("store-s32c-blocked")
        .unwrap();
    std::fs::create_dir_all(blocked.parent().unwrap()).unwrap();
    std::fs::create_dir(&blocked).unwrap();
    let err =
        open_store_conn(&ctx, "store-s32c-blocked").expect_err("an unopenable store must fault");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("opening store db")),
        "{err:?}"
    );
}

#[tokio::test]
async fn s32c_refreshed_sync_config_resolves_the_session_afresh() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();

    // A session revoked while the refresh was in flight must not
    // retry under the fresh key.
    assert!(
        matches!(
            refreshed_sync_config(&ctx, "s32c-revoked-token"),
            Err(BridgeError::InvalidSession)
        ),
        "an unknown session refuses the retry config read"
    );

    // Unconfigured: no config to retry under, answered as None so
    // the cycle reports its original expiry.
    assert!(refreshed_sync_config(&ctx, &manage).unwrap().is_none());

    // Configured: the re-read answers the stored target and key the
    // retry must run under.
    s17_configure(&bridge, "http://127.0.0.1:9", Some("fresh-s32c-key"), false);
    let config = refreshed_sync_config(&ctx, &manage)
        .unwrap()
        .expect("a configured store answers its config");
    assert_eq!(config.server_url, "http://127.0.0.1:9");
    assert_eq!(config.api_key.as_deref(), Some("fresh-s32c-key"));
}

#[tokio::test]
async fn s32c_apply_pull_snapshot_resolves_the_session_afresh() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();

    // A session revoked while the fetch and backup ran must not
    // mutate the store — even when the fetch itself failed and
    // there is nothing to apply.
    assert!(
        matches!(
            apply_pull_snapshot(
                &ctx,
                "s32c-revoked-token",
                Err(sync_client::SyncHttpError::AuthExpired)
            ),
            Err(BridgeError::InvalidSession)
        ),
        "an unknown session refuses the apply phase"
    );

    // A failed fetch under a live session is an Ok result carrying
    // the error, with nothing pulled.
    let failed =
        apply_pull_snapshot(&ctx, &manage, Err(sync_client::SyncHttpError::AuthExpired)).unwrap();
    assert_eq!(failed.products_pulled, 0);
    assert_eq!(failed.tax_rates_pulled, 0);
    assert_eq!(failed.users_pulled, 0);
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|e| e.contains("token expired")),
        "{failed:?}"
    );

    // An empty snapshot under a live session applies cleanly.
    let applied = apply_pull_snapshot(&ctx, &manage, Ok(sync_client::Snapshot::default())).unwrap();
    assert_eq!(applied.products_pulled, 0);
    assert_eq!(applied.error, None);
}

/// The pre-pull backup itself failing — the store opens and locks,
/// but the clone cannot be written beside it — must refuse the pull
/// as Internal before anything is applied: pulling without the
/// recovery clone would trade the H-2 guarantee for a snapshot.
#[tokio::test]
async fn s32c_sync_pull_backup_failure_applies_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let store_dir = store_db.parent().unwrap().to_path_buf();
    let hook_dir = store_dir.clone();
    let snapshot = r#"{"version":1,"products":[{"id":null,"sku":"S32C-1","name":"Pulled Widget","price_minor":15000,"currency":"IDR","category_id":null,"barcode":null,"created_at":null,"updated_at":null,"price_updated_at":null,"track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#;
    let (url, server) = s21b_hooked_server(vec![(200, snapshot.to_string())], 0, move || {
        // The snapshot is in flight; make the store directory
        // read-only so the backup clone cannot be created in it.
        std::fs::set_permissions(&hook_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    })
    .await;
    s17_configure(&bridge, &url, Some("stale-key"), false);
    let main_db = store_db.with_file_name("main.db");

    let result = sync_pull_scoped(
        &bridge.ctx(),
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await;
    // Restore writability before any assertion reads the directory,
    // so a failure below never strands a read-only scratch tree.
    std::fs::set_permissions(&store_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    let err = result.expect_err("a failed pre-pull backup must refuse the pull");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("sync-pull backup failed")),
        "{err:?}"
    );
    assert_eq!(
        server.await.unwrap().len(),
        1,
        "one snapshot fetch, no retry"
    );
    assert_eq!(s17_backup_count(&bridge), 0, "no backup clone was stranded");
    let pulled: i64 = {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'S32C-1'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(pulled, 0, "the snapshot was not applied without its backup");
}

/// Blank is unconfigured at the token door too: a whitespace-only
/// stored server URL must answer "No server URL configured", never
/// be handed to the token request as a nonsense base (the twin of
/// the conflict doors' whitespace-URL verdict).
#[tokio::test]
async fn blank_sync_url_reads_unconfigured_at_token_door() {
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_server_url(&db, "   ").unwrap();
    }
    let token = request_sync_token_scoped(&bridge.ctx(), &manage)
        .await
        .unwrap();
    assert!(!token.ok, "{token:?}");
    assert!(token.token.is_none());
    assert_eq!(token.status, "No server URL configured");
}

/// Blank is unconfigured for the conflict bearer: a whitespace-only
/// stored API key must send no Authorization header at all (never
/// `Bearer    `), while a padded real key is still presented.
#[tokio::test]
async fn blank_sync_key_sends_no_bearer_at_conflict_doors() {
    let (url, server) = s17_server(vec![
        (200, r#"{"conflicts":[]}"#.to_string()),
        (200, "{}".to_string()),
    ])
    .await;
    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        Settings::set_sync_api_key(&global, "   ").unwrap();
    }
    assert!(
        list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        resolve_sync_conflict_scoped(
            &ctx,
            &manage,
            ResolveSyncConflictArgs {
                id: "conf-blank-key".into(),
                resolution: "local".into(),
            },
        )
        .await
        .unwrap()
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(
            !request.to_ascii_lowercase().contains("authorization:"),
            "whitespace key must send no auth header: {request}"
        );
    }

    // A padded real key is a credential, not blank: still presented.
    let (url, server) = s17_server(vec![(200, r#"{"conflicts":[]}"#.to_string())]).await;
    {
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &url).unwrap();
        Settings::set_sync_api_key(&global, " pad-key ").unwrap();
    }
    assert!(
        list_sync_conflicts_scoped(&ctx, &manage, ListSyncConflictsArgs::default())
            .await
            .unwrap()
            .is_empty()
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].to_ascii_lowercase().contains("authorization:"),
        "padded real key must still be presented: {}",
        requests[0]
    );
    assert!(
        requests[0].contains("pad-key"),
        "padded real key must reach the wire: {}",
        requests[0]
    );
}

/// Every sync egress door must refuse a stored URL the enabled-target
/// validator would refuse, without presenting the stored key, the
/// admin key, terminal secret, or URL basic-auth to that host. A
/// disabled save stores any spelling while preserving the key, and
/// the linked-terminal door flips sync on over whatever spelling is
/// stored, so the egress doors — not only the settings save — own
/// this verdict. The probe doors already refuse; this pins the
/// SYNC_MANAGE doors and their config-sharing twins.
#[tokio::test]
async fn s34_manage_egress_doors_refuse_unusable_stored_url_without_egress() {
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    // Capture server: answers anything, records every request, so
    // "zero egress" is a count, not a timeout.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let captured = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&captured);
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_http_request(&mut socket).await;
            sink.lock().unwrap().push(request);
            let body = r#"{"token":{"token":"minted-key"},"plan":"pro","results":[{"outcome":"accepted"}],"conflicts":[]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    let bridge = crate::testing::TestBridge::new();
    let manage = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let sales = bridge.token_granting(permissions::SALES_PROCESS).await;
    let ctx = bridge.ctx();
    let credential_url = url.replacen("http://", "http://sync-user:sync-pass@", 1);

    // Query, fragment, and non-http spellings refuse at the token
    // door (the admin-key presenter) with the not-usable verdict.
    for bad in [
        format!("{url}?tenant=1"),
        format!("{url}#frag"),
        url.replacen("http://", "ftp://", 1),
    ] {
        {
            let conn = bridge.db_manager().open_store("store-pin").unwrap();
            let db = conn.lock().unwrap();
            Settings::set_sync_server_url(&db, &bad).unwrap();
        }
        let token = request_sync_token_scoped(&ctx, &manage).await.unwrap();
        assert!(!token.ok && token.token.is_none(), "{bad}: {token:?}");
        assert_eq!(
            token.status, "Configured sync server URL is not usable",
            "{bad}"
        );
    }

    // The full census over a credential-bearing stored URL, sync
    // enabled and key preserved, one item queued: every door answers
    // its not-configured shape and nothing leaves the machine.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_server_url(&db, &credential_url).unwrap();
        Settings::set_sync_api_key(&db, "stored-key").unwrap();
        Settings::set_sync_enabled(&db, true).unwrap();
        Settings::set_sync_terminal_id(&db, "term-s34").unwrap();
        Settings::set_sync_terminal_secret(&db, "secret-s34").unwrap();
        Store::new(&db)
            .enqueue_offline_priority(
                "s34-action",
                r#"{"n":1}"#,
                kasirmu_core::offline::SyncPriority::Normal,
            )
            .unwrap();
    }
    {
        // Conflict credentials and the linked-terminal mint read the
        // global DB on this ctx.
        let global = ctx.lock_global().await;
        Settings::set_sync_server_url(&global, &credential_url).unwrap();
        Settings::set_sync_api_key(&global, "stored-key").unwrap();
    }

    let token = request_sync_token_scoped(&ctx, &manage).await.unwrap();
    assert!(!token.ok && token.token.is_none(), "{token:?}");
    assert_eq!(token.status, "Configured sync server URL is not usable");
    assert!(!token.status.contains("sync-pass"), "{token:?}");

    let plan = get_sync_plan_scoped(&ctx, &manage).await.unwrap();
    assert!(!plan.ok && plan.plan.is_none(), "{plan:?}");
    assert!(plan.status.contains("not configured"), "{plan:?}");

    let run = sync_run_scoped(&ctx, &manage).await.unwrap();
    assert_eq!((run.synced, run.failed), (0, 0), "{run:?}");
    assert!(
        run.error
            .as_deref()
            .is_some_and(|e| e.contains("not configured")),
        "{run:?}"
    );

    let main_db = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap()
        .with_file_name("main.db");
    let pull = sync_pull_scoped(
        &ctx,
        &manage,
        SyncPullArgs {
            confirm_destructive: true,
        },
        &main_db,
    )
    .await
    .unwrap();
    assert!(
        pull.error
            .as_deref()
            .is_some_and(|e| e.contains("not configured")),
        "{pull:?}"
    );
    assert_eq!(s17_backup_count(&bridge), 0, "no backup for a refused pull");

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
                id: "conf-s34".into(),
                resolution: "local".into(),
            },
        )
        .await
        .unwrap()
    );

    let retry_err = crate::offline::retry_offline_sync_scoped(&ctx, &manage)
        .await
        .expect_err("retry must refuse an unusable stored URL");
    assert!(
        matches!(&retry_err, BridgeError::Invalid(msg) if msg.contains("not configured")),
        "{retry_err:?}"
    );
    assert_eq!(s17_pending(&bridge), 1, "the queued item stays pending");

    let qris_err = crate::qris_auto::qris_auto_status_scoped(&ctx, &sales, "order-s34")
        .await
        .expect_err("QRIS status must refuse an unusable stored URL");
    assert!(
        matches!(&qris_err, BridgeError::Invalid(msg) if msg.contains("not configured")),
        "{qris_err:?}"
    );

    // The linked-terminal mint presents the device secret: it must
    // not fire over the credential-bearing stored URL, and the
    // preserved key must survive untouched.
    let cred = kasirmu_core::desktop_link::TerminalCredential {
        issued: true,
        terminal_id: Some("term-s34".into()),
        device_secret: Some("secret-s34".into()),
        reason: None,
    };
    assert!(store_linked_terminal(&ctx, Some(&cred)).await.unwrap());
    {
        let global = ctx.lock_global().await;
        assert_eq!(
            Settings::get_sync_api_key(&global).unwrap().as_deref(),
            Some("stored-key"),
            "no mint overwrote the preserved key"
        );
    }

    assert!(
        captured.lock().unwrap().is_empty(),
        "unusable stored URL must see zero egress: {:?}",
        captured.lock().unwrap()
    );

    // Control: a legitimate padded URL still works — the gate trims
    // the spelling it approved instead of refusing or mangling it.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_sync_server_url(&db, &format!("  {url}  ")).unwrap();
    }
    let plan = get_sync_plan_scoped(&ctx, &manage).await.unwrap();
    assert!(plan.ok, "{plan:?}");
    assert_eq!(plan.plan.as_deref(), Some("pro"));
    let token = request_sync_token_scoped(&ctx, &manage).await.unwrap();
    assert!(token.ok, "{token:?}");
    assert_eq!(token.token.as_deref(), Some("minted-key"));
    let requests = captured.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[0].starts_with("GET /api/v1/tenants/me/plan "),
        "{}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("POST /api/v1/tokens "),
        "{}",
        requests[1]
    );
    server.abort();
}
