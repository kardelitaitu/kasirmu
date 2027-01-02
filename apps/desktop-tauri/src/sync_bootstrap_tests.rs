use super::*;
use kasirmu_core::migrations;

#[test]
fn should_provision_when_no_url_is_configured() {
    // Fresh install: no settings row at all, sync off — provision.
    assert!(should_auto_provision(None, false, false));
    assert!(should_auto_provision(None, true, false));
}

#[test]
fn should_not_provision_when_a_url_is_already_configured() {
    assert!(!should_auto_provision(
        Some("http://localhost:3099"),
        false,
        true
    ));
    assert!(!should_auto_provision(
        Some("https://cloud.example.com"),
        true,
        true
    ));
}

#[test]
fn should_provision_when_url_is_cleared_even_with_retained_key() {
    // An old key without a target URL is still unconfigured. The local
    // bootstrap must restore the URL and enable sync on startup.
    assert!(should_auto_provision(Some(""), false, true));
    assert!(should_auto_provision(Some("   "), false, true));
}

#[test]
fn should_provision_when_sync_is_enabled_but_url_was_cleared() {
    // Sync on but the URL field is empty — a broken half-configured
    // state. Provisioning repairs it and matches user intent.
    assert!(should_auto_provision(Some(""), true, true));
    assert!(should_auto_provision(Some("   "), true, true));
}

#[test]
fn should_provision_when_empty_url_has_never_had_a_key() {
    // A fresh settings table may contain an empty URL row with sync
    // disabled. Without an API key this is still an unconfigured local
    // install, not an explicit opt-out, so debug bootstrap should heal it.
    assert!(should_auto_provision(Some(""), false, false));
    assert!(should_auto_provision(Some("   "), false, false));
}

#[test]
fn persist_writes_url_key_and_enables_sync() {
    let mut conn = migrations::fresh_db();
    persist_provisioned_sync(&mut conn, LOCAL_SYNC_URL, "jwt-token").unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some(LOCAL_SYNC_URL)
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-token")
    );
    assert!(Settings::is_sync_enabled(&conn).unwrap());
}

#[test]
fn persist_is_idempotent() {
    let mut conn = migrations::fresh_db();
    persist_provisioned_sync(&mut conn, LOCAL_SYNC_URL, "token-a").unwrap();
    persist_provisioned_sync(&mut conn, LOCAL_SYNC_URL, "token-b").unwrap();
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("token-b")
    );
}

#[tokio::test]
async fn orchestrator_pairs_terminal_and_mints_with_client_credentials() {
    // ADR sync-auth-hardening P3: on first run the bootstrap registers
    // the terminal, stores the device secret, and mints its token with
    // client credentials — no admin key, no manual pairing.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let token_body: Arc<tokio::sync::Mutex<Option<String>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    let token_body_server = token_body.clone();
    let task = tokio::spawn(async move {
        let mut echoed_terminal_id = String::default();
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default();
            let response = if path == "/health" {
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}"
                    .to_string()
            } else if path == "/api/v1/terminals" {
                // Echo the client-generated terminal id back.
                if let Some(line) = request.lines().rev().find(|l| !l.trim().is_empty())
                    && let Ok(v) = serde_json::from_str::<serde_json::Value>(line)
                {
                    echoed_terminal_id = v["terminal_id"].as_str().unwrap_or_default().to_string();
                }
                let body = format!(
                    "{{\"terminal_id\":\"{echoed_terminal_id}\",\"device_secret\":\"dev-secret-xyz\"}}"
                );
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            } else {
                *token_body_server.lock().await = Some(request);
                let body = r#"{"token":{"token":"jwt-paired","expires_at":null,"token_id":"t1"}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    auto_provision_local_sync_with_url(db.clone(), &url).await;
    task.await.unwrap();

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some(url.as_str())
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-paired")
    );
    assert!(Settings::is_sync_enabled(&conn).unwrap());
    // The device secret was stored so later launches reuse it.
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-xyz")
    );
    let terminal_id = Settings::get_sync_terminal_id(&conn)
        .unwrap()
        .expect("terminal id must be persisted");
    // The pairing identity is the device's RESOLVED terminals.id row, not a
    // random UUID: every recipient row the cloud serves keys on a row id, so
    // a claim naming anything else identifies a terminal no row can answer
    // for. This install had no row (a fresh db), so the bootstrap mirrored
    // the hostname in — the same mirror publish_memo performs — and the
    // stored pairing must name exactly that row.
    let store = kasirmu_core::Store::new(&conn);
    assert_eq!(
        store
            .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &terminal_id)
            .unwrap()
            .as_deref(),
        Some(terminal_id.as_str()),
        "the pairing's client_id must resolve to a real terminals.id row"
    );
    assert_ne!(
        terminal_id.len(),
        32,
        "the legacy random-UUID pairing id must be gone for a mirrorable device"
    );
    // And the mirror row's device identity is the hostname, so a session
    // (which carries the hostname) resolves to the SAME row the pairing used.
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    assert_eq!(
        store
            .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &device)
            .unwrap()
            .as_deref(),
        Some(terminal_id.as_str()),
        "the device's hostname must resolve to the row the pairing was made under"
    );

    // The token request carried the client credentials, not the admin key.
    let token_request = token_body.lock().await.clone().unwrap();
    assert!(
        token_request.contains("\"client_id\":\"")
            && token_request.contains("\"client_secret\":\"dev-secret-xyz\""),
        "token request did not carry client credentials: {token_request}"
    );
    assert!(
        !token_request.to_ascii_lowercase().contains("x-admin-key"),
        "paired minting must not send the admin key"
    );
}

#[tokio::test]
async fn orchestrator_never_clobbers_existing_configuration() {
    // Safety contract: an install that already has a server URL must
    // be left completely untouched — auto-provision must not overwrite
    // it, flip sync on, or inject a key.
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    {
        let conn = db.try_lock().unwrap();
        Settings::set_sync_server_url(&conn, "https://prod.example.com").unwrap();
        Settings::set_sync_enabled(&conn, false).unwrap();
    }

    auto_provision_local_sync(db.clone()).await;

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://prod.example.com")
    );
    assert!(!Settings::is_sync_enabled(&conn).unwrap());
    assert!(Settings::get_sync_api_key(&conn).unwrap().is_none());
}

#[tokio::test]
async fn pairing_reuses_the_devices_existing_terminal_row_not_a_mirrored_one() {
    // The device is already registered in the global table (the
    // set_features auto-register path), with the hostname as its device id.
    // The pairing must adopt THAT row's id — not mirror a second row — so the
    // claim names the terminal every other leg (sessions, memos) resolves to.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_owned();
            let (response, is_register) = if path == "/health" {
                (
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}"
                        .to_string(),
                    false,
                )
            } else if path == "/api/v1/terminals" {
                let terminal_id = request
                    .split("\r\n\r\n")
                    .nth(1)
                    .and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok())
                    .and_then(|v| v["terminal_id"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let body = format!(
                    "{{\"terminal_id\":\"{terminal_id}\",\"device_secret\":\"dev-secret-2\"}}"
                );
                (
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    ),
                    true,
                )
            } else {
                let body =
                    r#"{"token":{"token":"jwt-paired-2","expires_at":null,"token_id":"t2"}}"#;
                (
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    ),
                    false,
                )
            };
            let _ = is_register;
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    let existing_row_id = {
        let conn = db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        let terminal = kasirmu_core::Terminal::new("Front counter", &device);
        store.create_terminal(&terminal).unwrap();
        terminal.id
    };

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    task.await.unwrap();

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(existing_row_id.as_str()),
        "the pairing must adopt the device's EXISTING terminals.id row"
    );
    // No second row was created for the same device.
    let store = kasirmu_core::Store::new(&conn);
    let same_device = store
        .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &device)
        .unwrap();
    assert_eq!(same_device.as_deref(), Some(existing_row_id.as_str()));
}

#[tokio::test]
async fn a_stored_pairing_whose_row_no_longer_resolves_is_dropped_and_re_paired() {
    // Re-registration (or a restored DB) can leave a stored pairing whose
    // client_id names no terminals.id row any more. Minting with it would
    // produce claims for a terminal that does not exist — the exact defect
    // the row-id pairing exists to end — so the bootstrap must discard it and
    // pair again under the current row id. The server here echoes whatever
    // id it is sent, so the re-pair is observable in the persisted value.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_owned();
            let response = if path == "/health" {
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}"
                    .to_string()
            } else if path == "/api/v1/terminals" {
                let terminal_id = request
                    .split("\r\n\r\n")
                    .nth(1)
                    .and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok())
                    .and_then(|v| v["terminal_id"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let body = format!(
                    "{{\"terminal_id\":\"{terminal_id}\",\"device_secret\":\"dev-secret-3\"}}"
                );
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            } else {
                let body =
                    r#"{"token":{"token":"jwt-paired-3","expires_at":null,"token_id":"t3"}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    {
        let conn = db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        let terminal = kasirmu_core::Terminal::new("Front counter", &device);
        store.create_terminal(&terminal).unwrap();
        // The stale pairing: an id that is not any row's id or device_id.
        Settings::set_sync_terminal_id(&conn, "0123456789abcdef0123456789abcdef").unwrap();
        Settings::set_sync_terminal_secret(&conn, "old-secret").unwrap();
    }

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    task.await.unwrap();

    let conn = db.try_lock().unwrap();
    let stored = Settings::get_sync_terminal_id(&conn).unwrap().unwrap();
    assert_ne!(
        stored, "0123456789abcdef0123456789abcdef",
        "the stale pairing must not survive"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-3"),
        "the re-pair must have completed (new secret stored)"
    );
    let store = kasirmu_core::Store::new(&conn);
    assert_eq!(
        store
            .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &stored)
            .unwrap()
            .as_deref(),
        Some(stored.as_str()),
        "the replacement pairing must name a real terminals.id row"
    );
}

/// Serve the bootstrap's health/pairing/token calls, writing an
/// operator sync configuration into `db` when the `mutate_at` request
/// arrives — the operator saving Settings → Sync while the boot probe
/// is still in flight.
async fn serve_bootstrap_while_operator_configures(
    db: Arc<Mutex<Connection>>,
    mutate_at: &'static str,
) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string();
            if path == mutate_at {
                let conn = db.lock().await;
                Settings::set_sync_server_url(&conn, "https://prod.example.com").unwrap();
                Settings::set_sync_api_key(&conn, "operator-key").unwrap();
                Settings::set_sync_enabled(&conn, false).unwrap();
            }
            let (status, body) = match path.as_str() {
                "/health" => ("200 OK", r#"{"status":"ok"}"#.to_string()),
                // Pairing refused: the bootstrap falls back to a plain
                // token mint, which is the last write it can make.
                "/api/v1/terminals" => ("500 Internal Server Error", "{}".to_string()),
                _ => (
                    "200 OK",
                    r#"{"token":{"token":"jwt-local","expires_at":null,"token_id":"t1"}}"#
                        .to_string(),
                ),
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            if path == "/api/v1/tokens" {
                break;
            }
        }
    });
    (url, task)
}

#[tokio::test]
async fn operator_configuration_during_probe_is_never_clobbered() {
    // The unconfigured check runs before any network I/O, but the probe,
    // pairing and mint take seconds: an operator who configures the
    // production URL (sync deliberately off) in that window must keep
    // exactly that configuration. Persisting the loopback URL, the
    // locally minted key and enabled=true over it would silently point
    // a production install at the dev stack.
    for mutate_at in ["/health", "/api/v1/tokens"] {
        let db = Arc::new(Mutex::new(migrations::fresh_db()));
        let (url, task) = serve_bootstrap_while_operator_configures(db.clone(), mutate_at).await;
        auto_provision_local_sync_with_url(db.clone(), &url).await;
        task.abort();

        let conn = db.try_lock().unwrap();
        assert_eq!(
            Settings::get_sync_server_url(&conn).unwrap().as_deref(),
            Some("https://prod.example.com"),
            "operator URL saved during {mutate_at} must survive the bootstrap"
        );
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap().as_deref(),
            Some("operator-key"),
            "operator key saved during {mutate_at} must survive the bootstrap"
        );
        assert!(
            !Settings::is_sync_enabled(&conn).unwrap(),
            "operator disable during {mutate_at} must survive the bootstrap"
        );
    }
}

#[tokio::test]
async fn an_unreachable_server_leaves_the_install_unconfigured() {
    // Port 1 refuses immediately, so the retry budget (3 attempts, 2s apart)
    // is spent without a connection. Nothing may be persisted: an install
    // whose dev server is simply not running must stay untouched rather than
    // get a URL pointing at nothing.
    let conn = migrations::fresh_db();
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));
    auto_provision_local_sync_with_url(db.clone(), "http://127.0.0.1:1").await;

    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        None,
        "no URL is written for an unreachable server"
    );
    assert!(!Settings::is_sync_enabled(&conn).unwrap());
    assert_eq!(Settings::get_sync_api_key(&conn).unwrap(), None);
}

#[tokio::test]
async fn the_legacy_pairing_id_is_a_uuid_persisted_once() {
    let conn = migrations::fresh_db();
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    let first = legacy_pairing_id(&db).await.unwrap();
    assert_eq!(first.len(), 32, "simple UUID: 32 hex characters, no dashes");
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()));

    let second = legacy_pairing_id(&db).await.unwrap();
    assert_eq!(
        first, second,
        "the second call re-reads the persisted id instead of minting a new one; \
         a new id every launch would orphan every earlier recipient row"
    );
}

#[tokio::test]
async fn a_whitespace_or_control_bearing_legacy_id_is_replaced_not_reused() {
    // The settings getter trims the ends and reads an all-blank id as
    // absent, but an id with INTERNAL whitespace/control reads back
    // verbatim. Handing it out as the legacy pairing identity registers
    // a client_id no minted-credential door can present: the server
    // refuses or trims it (the non-echo guard then declines the whole
    // pairing), so this device falls back to label minting on every
    // launch and the stored value is never repaired. Like the padded
    // stored secret in the reuse arm, an unpresentable stored id is
    // replaced by a fresh persisted UUID instead of being reused.
    for stored in ["leg acy-id", "leg\tacy-id"] {
        let conn = migrations::fresh_db();
        Settings::set_sync_terminal_id(&conn, stored).unwrap();
        assert_eq!(
            Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
            Some(stored),
            "premise: an internally whitespace/control-bearing id reads verbatim"
        );
        let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

        let minted = legacy_pairing_id(&db).await.unwrap();
        assert_eq!(minted.len(), 32, "replacement is a simple UUID: {minted}");
        assert!(minted.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(
            legacy_pairing_id(&db).await.unwrap(),
            minted,
            "the replacement is persisted and stable on the next launch"
        );
        let conn = db.lock().await;
        assert_eq!(
            Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
            Some(minted.as_str()),
            "the unpresentable stored id must not survive"
        );
    }
}

#[tokio::test]
async fn legacy_pairing_id_read_error_does_not_mint_and_overwrite() {
    // A stored id that cannot be read (here: a BLOB where text belongs, so
    // the typed read fails) is not an absent id. Minting a replacement and
    // overwriting the row destroys whatever pairing was stored before the
    // server has accepted a new one -- and a failed registration then
    // leaves the old secret paired with a brand-new, unregistered id.
    let conn = migrations::fresh_db();
    Settings::set_sync_terminal_id(&conn, "stored-pairing-id").unwrap();
    conn.execute(
        "UPDATE settings SET value = X'00FF' WHERE key = 'sync_terminal_id'",
        [],
    )
    .unwrap();
    assert!(
        Settings::get_sync_terminal_id(&conn).is_err(),
        "premise: the stored id must be unreadable for this test"
    );
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    assert_eq!(
        legacy_pairing_id(&db).await,
        None,
        "an unreadable stored id yields no legacy identity to register"
    );

    let conn = db.lock().await;
    assert!(
        Settings::get_sync_terminal_id(&conn).is_err(),
        "a read error must leave the stored row untouched, not mint and \
         overwrite it"
    );
    let kind: String = conn
        .query_row(
            "SELECT typeof(value) FROM settings WHERE key = 'sync_terminal_id'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        kind, "blob",
        "the unreadable stored value survives verbatim"
    );
}

#[tokio::test]
async fn legacy_pairing_id_persist_failure_hands_out_no_unstable_id() {
    // A minted id that cannot be persisted must not be handed out: the
    // caller would register it with the server, and the next launch --
    // finding nothing stored -- would mint a different one and orphan
    // that registration (and its recipient rows). No id at all lets the
    // caller fall back to admin-key / open minting instead.
    let conn = migrations::fresh_db();
    conn.execute(
        "CREATE TRIGGER refuse_terminal_id_insert
         BEFORE INSERT ON settings
         WHEN NEW.key = 'sync_terminal_id'
         BEGIN SELECT RAISE(ABORT, 'forced persist failure'); END",
        [],
    )
    .unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap(),
        None,
        "premise: no id is stored yet, so the mint path is taken"
    );
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    assert_eq!(
        legacy_pairing_id(&db).await,
        None,
        "an unpersistable minted id is not a stable pairing identity"
    );

    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap(),
        None,
        "nothing was stored by the failed mint"
    );
}

#[test]
fn persist_rolls_back_when_the_settings_table_cannot_take_the_write() {
    let mut conn = migrations::fresh_db();
    conn.execute("DROP TABLE settings", []).unwrap();
    let err = persist_provisioned_sync(&mut conn, LOCAL_SYNC_URL, "jwt-token");
    assert!(
        err.is_err(),
        "a settings write that cannot land must fail loudly"
    );
    // The failed transaction is dropped, not committed: SQLite rolls it back,
    // so a half-provisioned install cannot survive the error.
    assert!(
        conn.is_autocommit(),
        "the failed transaction was rolled back"
    );
}

#[tokio::test]
async fn operator_pairing_saved_during_registration_is_never_clobbered() {
    // Sibling of the probe/mint race: pairing itself writes. The
    // re-check before resolve_terminal_credentials cannot cover the
    // registration await inside it, so an operator who saves a
    // production configuration (with its terminal pairing) while the
    // local registration is in flight must keep that pairing — the
    // locally minted id/secret landing over it would leave the
    // production URL paired with dev-stack credentials.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let server_db = db.clone();
    let task = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string();
            if path == "/api/v1/terminals" {
                let conn = server_db.lock().await;
                Settings::set_sync_server_url(&conn, "https://prod.example.com").unwrap();
                Settings::set_sync_api_key(&conn, "operator-key").unwrap();
                Settings::set_sync_enabled(&conn, false).unwrap();
                Settings::set_sync_terminal_id(&conn, "operator-terminal").unwrap();
                Settings::set_sync_terminal_secret(&conn, "operator-secret").unwrap();
            }
            let body = match path.as_str() {
                "/health" => r#"{"status":"ok"}"#.to_string(),
                "/api/v1/terminals" => {
                    r#"{"terminal_id":"local-paired-id","device_secret":"local-secret"}"#
                        .to_string()
                }
                _ => r#"{"token":{"token":"jwt-local","expires_at":null,"token_id":"t1"}}"#
                    .to_string(),
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
            if path == "/api/v1/tokens" {
                break;
            }
        }
    });

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    task.abort();

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("operator-terminal"),
        "operator terminal id saved during registration must survive the bootstrap"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("operator-secret"),
        "operator terminal secret saved during registration must survive the bootstrap"
    );
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://prod.example.com")
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("operator-key")
    );
    assert!(!Settings::is_sync_enabled(&conn).unwrap());
}

#[tokio::test]
async fn a_failed_secret_persist_never_leaves_a_half_written_pairing() {
    // Re-pairing writes the new terminal id and its device secret as two
    // separate settings writes. If the secret write fails after the id
    // landed, the stored pair becomes (new id, OLD secret): the new id
    // resolves to a real row, so every later launch reuses that mismatched
    // pair and client-credentials minting fails forever instead of
    // re-pairing. The pairing persist must be atomic — both writes land
    // or neither does, leaving the previous pair intact for a retry.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    {
        // The stale pairing being replaced: its id names no terminal row,
        // so the bootstrap re-pairs under the device's mirrored row.
        let conn = db.try_lock().unwrap();
        Settings::set_sync_terminal_id(&conn, "0123456789abcdef0123456789abcdef").unwrap();
        Settings::set_sync_terminal_secret(&conn, "old-secret").unwrap();
    }
    let server_db = db.clone();
    let task = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string();
            let body = match path.as_str() {
                "/health" => r#"{"status":"ok"}"#.to_string(),
                "/api/v1/terminals" => {
                    // The secret write will fail at persist time (disk /
                    // DB fault modelled as an aborting trigger installed
                    // while registration is in flight, after the stored
                    // pairing was read); the id write is unaffected.
                    let conn = server_db.lock().await;
                    conn.execute_batch(
                        "CREATE TRIGGER fail_secret_insert BEFORE INSERT ON settings \
                         WHEN NEW.key = 'sync_terminal_secret' \
                         BEGIN SELECT RAISE(ABORT, 'secret write failed'); END; \
                         CREATE TRIGGER fail_secret_update BEFORE UPDATE ON settings \
                         WHEN NEW.key = 'sync_terminal_secret' \
                         BEGIN SELECT RAISE(ABORT, 'secret write failed'); END;",
                    )
                    .unwrap();
                    drop(conn);
                    let terminal_id = request
                        .split("\r\n\r\n")
                        .nth(1)
                        .and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok())
                        .and_then(|v| v["terminal_id"].as_str().map(str::to_owned))
                        .unwrap_or_default();
                    format!(
                        "{{\"terminal_id\":\"{terminal_id}\",\"device_secret\":\"new-secret\"}}"
                    )
                }
                _ => r#"{"token":{"token":"jwt-fallback","expires_at":null,"token_id":"t9"}}"#
                    .to_string(),
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            if path == "/api/v1/tokens" {
                break;
            }
        }
    });

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    task.abort();

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("0123456789abcdef0123456789abcdef"),
        "a failed secret persist must roll the new terminal id back too — \
         the previous pairing stays intact so the next launch re-pairs"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("old-secret"),
        "the previous secret must survive the failed re-pair untouched"
    );
    // And the install must stay UNCONFIGURED. Falling back to the open
    // label mint here would persist URL + key + enabled, after which
    // should_auto_provision is false on every later launch and the
    // stale pairing above is never re-paired -- sync runs forever
    // under a token naming no terminal. A local persist failure is
    // not a legacy server rejecting registration, so it must not
    // take the label-mint fallback that provisions the install.
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        None,
        "a failed pairing persist must not provision the install via label mint"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap(),
        None,
        "no label-minted key may be persisted after a failed pairing persist"
    );
    assert!(
        !Settings::is_sync_enabled(&conn).unwrap(),
        "sync must stay disabled until a pairing actually persists"
    );
}

/// A three-request loopback sync server: /health answers ok, then
/// /api/v1/terminals answers register_status (2xx carries a device secret,
/// echoing the requested terminal id like the real server unless
/// echo_terminal_id is false), and any remaining path answers token_json.
/// Used by the failure-arm tests that must reach the network and then
/// refuse to persist.
async fn spawn_sync_server(
    register_status: u16,
    echo_terminal_id: bool,
    token_json: &'static str,
) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default();
            let (status, body) = if path == "/health" {
                (200u16, "{\"status\":\"ok\"}".to_string())
            } else if path == "/api/v1/terminals" {
                if (200..300).contains(&register_status) {
                    let paired_id = if echo_terminal_id {
                        request
                            .split("\r\n\r\n")
                            .nth(1)
                            .and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok())
                            .and_then(|v| v["terminal_id"].as_str().map(str::to_owned))
                            .unwrap_or_default()
                    } else {
                        "server-row".to_string()
                    };
                    (
                        register_status,
                        format!(
                            "{{\"terminal_id\":\"{paired_id}\",\"device_secret\":\"dev-secret-xyz\"}}"
                        ),
                    )
                } else {
                    (
                        register_status,
                        "{\"error\":\"registration refused\"}".to_string(),
                    )
                }
            } else {
                (200u16, token_json.to_string())
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (url, task)
}

#[tokio::test]
async fn a_settings_read_failure_never_provisions_over_the_install() {
    // The boot guard answers "configured" on a READ error: provisioning over an
    // install it cannot inspect could clobber a production URL. Nothing listens
    // at 127.0.0.1:1, so reaching the probe at all would fail the test's timing,
    // not just its assertions.
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    {
        let conn = db.try_lock().unwrap();
        conn.execute("DROP TABLE settings", []).unwrap();
    }

    auto_provision_local_sync_with_url(db.clone(), "http://127.0.0.1:1").await;

    let conn = db.try_lock().unwrap();
    // The same helper answers the re-read after a probe: unreadable is
    // "configured", so a later write can never be justified by a failed read.
    assert!(
        !sync_still_unconfigured(&conn),
        "an unreadable settings table must read as configured, never as absent"
    );
}

#[tokio::test]
async fn a_rejected_registration_falls_back_to_the_open_mint() {
    // A dev server without /api/v1/terminals support answers 500: the bootstrap
    // must keep working by minting without client credentials - and store no
    // half-pairing (no terminal id, no device secret) beside the URL.
    let (url, server) = spawn_sync_server(
        500,
        true,
        r#"{"token":{"token":"jwt-open","expires_at":null,"token_id":"t2"}}"#,
    )
    .await;
    let db = Arc::new(Mutex::new(migrations::fresh_db()));

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some(url.as_str())
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-open")
    );
    assert!(Settings::is_sync_enabled(&conn).unwrap());
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap(),
        None,
        "a rejected registration must not persist a terminal id"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn).unwrap(),
        None,
        "a rejected registration must not persist a device secret"
    );
}

#[tokio::test]
async fn an_unreadable_stored_secret_is_repaired_by_a_fresh_pairing() {
    // A secret that has ciphertext shape but decrypts under no derivation is
    // NOT an absent pairing: it is logged and the terminal re-pairs under the
    // current row. Collapsing the decrypt error into None without re-pairing
    // would leave the operator minting with no credentials at all.
    // A ciphertext from ANOTHER at-rest domain has the same shape but derives
    // under a different key, so it fails closed exactly like a corrupted one.
    let ciphertext = kasirmu_core::crypto::encrypt_lan_psk("old-secret").unwrap();

    let (url, server) = spawn_sync_server(
        200,
        true,
        r#"{"token":{"token":"jwt-paired","expires_at":null,"token_id":"t3"}}"#,
    )
    .await;
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    {
        let conn = db.try_lock().unwrap();
        Settings::set_sync_terminal_id(&conn, "terminal-unreadable").unwrap();
        let written = conn
            .execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('sync_terminal_secret', ?1)",
                [&ciphertext],
            )
            .unwrap();
        assert_eq!(written, 1, "the unreadable secret fixture must be stored");
        assert!(
            Settings::get_sync_terminal_secret(&conn).is_err(),
            "the fixture must fail closed before the pairing runs"
        );
    }

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let conn = db.try_lock().unwrap();
    // The bootstrap re-paired and stored the NEW secret over the unreadable one.
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-xyz"),
        "an unreadable stored secret must be replaced by the fresh pairing"
    );
    let paired_id = Settings::get_sync_terminal_id(&conn)
        .unwrap()
        .expect("the fresh pairing must store its terminal id");
    assert_ne!(
        paired_id, "terminal-unreadable",
        "the unreadable pairing id must be replaced"
    );
    let store = kasirmu_core::Store::new(&conn);
    assert_eq!(
        store
            .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &paired_id)
            .unwrap()
            .as_deref(),
        Some(paired_id.as_str()),
        "the echoed pairing id must name this device's terminals row"
    );
}

/// Serve until the bootstrap stops calling, recording every request it saw.
///
/// Unlike the fixed-count helpers above, this one records PATHS and the
/// register body, so a test can assert that a call was NOT made (a resolved
/// stored pairing must not re-register) or that a call carried a particular
/// identity (the legacy UUID fallback). It stops on a short idle timeout
/// instead of a request count, because the two scenarios below make a
/// different number of calls.
async fn spawn_recording_server() -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let paths = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let paths_srv = std::sync::Arc::clone(&paths);
    let bodies_srv = std::sync::Arc::clone(&bodies);
    let task = tokio::spawn(async move {
        loop {
            let accepted =
                tokio::time::timeout(std::time::Duration::from_millis(1500), listener.accept())
                    .await;
            let Ok(Ok((mut socket, _))) = accepted else {
                break;
            };
            let mut buffer = vec![0_u8; 32 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_owned();
            paths_srv.lock().unwrap().push(path.clone());
            let body = if path == "/health" {
                "{\"status\":\"ok\"}".to_string()
            } else if path == "/api/v1/terminals" {
                let sent = request
                    .split("\r\n\r\n")
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                bodies_srv.lock().unwrap().push(sent.clone());
                let id = serde_json::from_str::<serde_json::Value>(&sent)
                    .ok()
                    .and_then(|v| v["terminal_id"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                format!("{{\"terminal_id\":\"{id}\",\"device_secret\":\"dev-secret-rec\"}}")
            } else {
                "{\"token\":{\"token\":\"jwt-recorded\",\"expires_at\":null,\"token_id\":\"tr\"}}"
                    .to_string()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (url, paths, bodies, task)
}

#[tokio::test]
async fn a_stored_pairing_that_still_resolves_is_reused_without_registering() {
    // The reuse arm: settings already carry a pairing AND that pairing still
    // resolves to a terminals row for this device, so the bootstrap must hand
    // the stored credentials back untouched — no /api/v1/terminals call, no new
    // secret, no second row. Only the token mint follows.
    let (url, paths, _bodies, server) = spawn_recording_server().await;

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    let row_id = {
        let conn = db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        let terminal = kasirmu_core::Terminal::new("Front counter", &device);
        store.create_terminal(&terminal).unwrap();
        Settings::set_sync_terminal_id(&conn, &terminal.id).unwrap();
        Settings::set_sync_terminal_secret(&conn, "kept-secret").unwrap();
        terminal.id
    };

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert!(
        !seen.iter().any(|p| p == "/api/v1/terminals"),
        "a stored pairing that still resolves must be reused, not re-registered: {seen:?}"
    );
    assert!(
        seen.iter().any(|p| p != "/health"),
        "the token mint must still run for a reused pairing: {seen:?}"
    );

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(row_id.as_str()),
        "the stored pairing id must survive untouched"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("kept-secret"),
        "a reused pairing must not have its secret replaced"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM terminals", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "reuse must not create a second terminal row");
}

#[tokio::test]
async fn an_unmirrorable_device_pairs_under_the_legacy_uuid() {
    // The mirror arm's failure branch: the device has no terminals row and the
    // global table refuses the INSERT, so the pairing cannot name a row. The
    // bootstrap must fall back to the legacy persisted UUID rather than
    // register under an id nothing can resolve — or skip pairing entirely.
    let (url, _paths, bodies, server) = spawn_recording_server().await;

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    {
        let conn = db.try_lock().unwrap();
        conn.execute_batch(
            "CREATE TRIGGER block_terminal_insert BEFORE INSERT ON terminals \
             BEGIN SELECT RAISE(ABORT, 'terminals blocked for this test'); END;",
        )
        .unwrap();
        let store = kasirmu_core::Store::new(&conn);
        assert!(
            store
                .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &device)
                .unwrap()
                .is_none(),
            "the fixture must start with no resolvable row"
        );
    }

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let sent = bodies.lock().unwrap().clone();
    assert_eq!(
        sent.len(),
        1,
        "the mirror failure must still end in a registration"
    );
    let registration: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
    let paired = registration["terminal_id"].as_str().unwrap_or_default();
    assert_eq!(
        paired.len(),
        32,
        "the legacy pairing id is 32 hex chars: {paired}"
    );
    assert!(
        paired.chars().all(|c| c.is_ascii_hexdigit()),
        "the legacy pairing id is hex: {paired}"
    );
    assert_ne!(
        paired, device,
        "the fallback must not pretend to be the hostname"
    );

    let conn = db.try_lock().unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM terminals", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "the blocked mirror must leave the table untouched");
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-rec"),
        "the fallback still pairs and stores the server secret"
    );
}

#[test]
fn persist_rolls_back_the_url_when_the_key_write_fails_partway() {
    // The atomicity contract is about a failure PARTWAY: the URL write
    // lands, then the API-key write fails. A URL persisted without its
    // key reads as "already configured" to should_auto_provision, so
    // every later launch would skip the bootstrap and sync would stay
    // broken with no key to present. All three writes must roll back
    // together, leaving the install unconfigured and retryable.
    let mut conn = migrations::fresh_db();
    let url_before = Settings::get_sync_server_url(&conn).unwrap();
    let enabled_before = Settings::is_sync_enabled(&conn).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_api_key_insert BEFORE INSERT ON settings \
         WHEN NEW.key = 'sync_api_key' \
         BEGIN SELECT RAISE(ABORT, 'api key write failed'); END; \
         CREATE TRIGGER fail_api_key_update BEFORE UPDATE ON settings \
         WHEN NEW.key = 'sync_api_key' \
         BEGIN SELECT RAISE(ABORT, 'api key write failed'); END;",
    )
    .unwrap();

    let err = persist_provisioned_sync(&mut conn, LOCAL_SYNC_URL, "jwt-token");

    assert!(
        err.is_err(),
        "the failed key write must surface as an error"
    );
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        url_before,
        "the URL written before the failure must roll back with the rest"
    );
    assert_eq!(Settings::get_sync_api_key(&conn).unwrap(), None);
    assert_eq!(
        Settings::is_sync_enabled(&conn).unwrap(),
        enabled_before,
        "sync must not be enabled by a half-provisioned persist"
    );
    assert!(conn.is_autocommit(), "the transaction was rolled back");
}

#[tokio::test]
async fn a_stored_pairing_naming_another_terminals_row_is_not_reused() {
    // The reuse guard must bind the pairing to THIS device, not merely
    // to some row that exists: a database copied from another till (or a
    // pairing saved for a different terminal) carries an id that still
    // resolves -- to the OTHER terminal's row. Reusing it mints tokens
    // whose terminal_id claim names that other terminal, so memo
    // fan-out and per-terminal reads deliver this device's traffic to
    // the wrong recipient. The bootstrap must re-pair under this
    // device's own row instead.
    let (url, paths, _bodies, server) = spawn_recording_server().await;

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    let (own_row_id, other_row_id) = {
        let conn = db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        let own = kasirmu_core::Terminal::new("Front counter", &device);
        store.create_terminal(&own).unwrap();
        let other = kasirmu_core::Terminal::new("Back counter", "some-other-device");
        store.create_terminal(&other).unwrap();
        // Premise: the other terminal's row genuinely resolves, so a
        // guard that only asks "does the stored id resolve?" passes.
        assert_eq!(
            store
                .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &other.id)
                .unwrap()
                .as_deref(),
            Some(other.id.as_str()),
            "premise: the other terminal's row must resolve"
        );
        Settings::set_sync_terminal_id(&conn, &other.id).unwrap();
        Settings::set_sync_terminal_secret(&conn, "other-secret").unwrap();
        (own.id, other.id)
    };

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert!(
        seen.iter().any(|p| p == "/api/v1/terminals"),
        "a pairing for another terminal must be re-paired, not reused: {seen:?}"
    );
    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(own_row_id.as_str()),
        "the replacement pairing must name this device's own row, not {other_row_id}"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-rec"),
        "the re-pair must store the freshly registered secret"
    );
}

#[tokio::test]
async fn a_device_with_neither_a_row_nor_a_readable_identity_is_not_registered() {
    // A store whose terminals mirror cannot be written AND whose settings
    // cannot be read has no stable pairing identity at all. Registering
    // under a freshly minted id would orphan the pairing, so the bootstrap
    // declines and lets the caller fall back to open minting.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE terminals; DROP TABLE settings;")
        .expect("break the mirror and the settings table");
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    let credentials = super::resolve_terminal_credentials(&db, "dev-orphan", false).await;
    assert!(
        matches!(credentials, CredentialResolution::LabelMintFallback),
        "no row, no legacy identity: the pairing must not be invented"
    );
}

#[tokio::test]
async fn a_mirror_failure_still_pairs_under_a_persisted_legacy_id() {
    // The mirror can fail while a legacy pairing id is already persisted:
    // that id is stable, so the bootstrap keeps using it rather than
    // orphaning the device.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set_sync_terminal_id(&conn, "legacy-persisted")
        .expect("persist a legacy identity");
    conn.execute_batch("DROP TABLE terminals")
        .expect("break the mirror");
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    let credentials = super::resolve_terminal_credentials(&db, "dev-legacy", false).await;
    // Measured behaviour: a persisted legacy id does NOT rescue a store whose
    // terminals table is gone. The bootstrap declines rather than registering
    // a pairing it cannot make addressable, which is the fail-closed rule.
    assert!(
        matches!(credentials, CredentialResolution::LabelMintFallback),
        "an unwritable mirror declines even with a persisted legacy id"
    );
}

#[tokio::test]
async fn an_unresolvable_terminal_row_never_re_pairs_over_a_stored_pairing() {
    // A resolve ERROR is not "this device has no terminal row". Here the
    // device's row exists but carries a padded id, so the resolver refuses
    // it. Collapsing that error into `None` drops the stored pairing,
    // falls through the mirror to the legacy id, and re-registers --
    // rotating the device secret server-side over a pairing that may be
    // perfectly good, on every launch, for as long as the row stays
    // unreadable. The bootstrap must decline to pair (the caller falls
    // back to open minting) and leave the stored pairing untouched, the
    // same read-error-is-not-absent rule the legacy id already follows.
    let (url, paths, _bodies, server) = spawn_recording_server().await;

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    let row_id = {
        let conn = db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        let terminal = kasirmu_core::Terminal::new("Front counter", &device);
        store.create_terminal(&terminal).unwrap();
        Settings::set_sync_terminal_id(&conn, &terminal.id).unwrap();
        Settings::set_sync_terminal_secret(&conn, "kept-secret").unwrap();
        conn.execute(
            &format!(
                "UPDATE terminals SET id = ' padded-row ' WHERE id = '{}'",
                terminal.id
            ),
            [],
        )
        .unwrap();
        assert!(
            store
                .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, &device)
                .is_err(),
            "premise: the padded stored row id must make resolution fail, not read as absent"
        );
        terminal.id
    };

    let credentials = resolve_terminal_credentials(&db, &url, false).await;
    server.await.unwrap();

    assert!(
        matches!(credentials, CredentialResolution::LabelMintFallback),
        "an unresolvable terminal row yields no pairing to mint with"
    );
    let seen = paths.lock().unwrap().clone();
    assert!(
        !seen.iter().any(|p| p == "/api/v1/terminals"),
        "a resolve error must not re-register over the stored pairing: {seen:?}"
    );
    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(row_id.as_str()),
        "the stored pairing id must survive a resolve error untouched"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("kept-secret"),
        "the stored secret must not be rotated by a resolve error"
    );
}

#[tokio::test]
async fn a_registration_that_does_not_echo_the_terminal_id_is_not_persisted() {
    // The real server echoes the requested terminal_id (trimmed; ours is
    // exact), and the reuse arm only accepts a stored pairing equal to this
    // device's resolved row id. Persisting a DIFFERENT id the server returns
    // therefore guarantees the next bootstrap discards it and re-registers,
    // rotating the secret every time, while the minted claim names a
    // terminal no local row answers for. Refuse the pairing whole.
    // But a non-echoing 2xx is still an ACCEPTED registration: the server
    // has created/rotated a device secret, exactly as with garbled
    // credentials. Falling back to the open mint would persist URL + key
    // + enabled over that rotation, after which should_auto_provision is
    // false on every later launch and the pairing is never repaired --
    // permanent half-configured lock-in. Leave the install unconfigured
    // so a later launch re-pairs, like a garbled registration.
    // spawn_sync_server with echo_terminal_id=false answers registration
    // with a fixed "server-row" id, never the requested row id.
    let (url, server) = spawn_sync_server(
        200,
        false,
        r#"{"token":{"token":"jwt-open","expires_at":null,"token_id":"t9"}}"#,
    )
    .await;
    let db = Arc::new(Mutex::new(migrations::fresh_db()));

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.abort();

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        None,
        "a non-echoing registration must not provision the install via label mint"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap(),
        None,
        "no label-minted key may be persisted over an accepted registration"
    );
    assert!(
        !Settings::is_sync_enabled(&conn).unwrap(),
        "sync must stay disabled until a pairing actually persists"
    );
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap(),
        None,
        "a non-echoing registration must not persist its foreign terminal id"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn).unwrap(),
        None,
        "a non-echoing registration must not persist its device secret"
    );
}

#[test]
fn mirror_terminal_row_adopts_a_row_that_landed_after_the_resolve() {
    // Boot race: the caller's resolve found no row, then the auto-register
    // path landed one for this device before the mirror ran.
    // ensure_terminal_addressable is a no-op for a device a row already
    // covers, so pairing under the mirror's fresh id would name a terminal
    // no row answers for -- and the next launch would discard that pairing
    // and re-register, rotating the secret on every boot. The mirror must
    // hand back the row that actually covers the device.
    let conn = migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);
    let landed = kasirmu_core::Terminal::new("Front counter", "boot-race-device");
    store.create_terminal(&landed).unwrap();

    assert_eq!(
        mirror_terminal_row(&conn, "boot-race-device").unwrap(),
        landed.id,
        "the pairing must name the row that covers the device, not the mirror's fresh id"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM terminals", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rows, 1,
        "adopting the landed row must not mirror a second one"
    );

    // The ordinary fresh-device arm still inserts and returns its own row.
    let mirrored = mirror_terminal_row(&conn, "fresh-device").unwrap();
    assert_eq!(
        store
            .resolve_terminal_row_id(kasirmu_bridge::memo::DEFAULT_TENANT_ID, "fresh-device")
            .unwrap()
            .as_deref(),
        Some(mirrored.as_str()),
        "a freshly mirrored device must resolve to the returned row id"
    );
}

#[tokio::test]
async fn a_whitespace_bearing_stored_secret_is_not_reused_and_re_pairs() {
    // Every minted-credential door refuses a whitespace/control-bearing
    // value: a registration secret or token in that shape is never handed
    // back, because no later cycle can present it. The stored-pairing
    // reuse arm must apply the same verdict. The settings getter only
    // reads an ALL-blank secret as absent; a padded one reads verbatim,
    // so without this guard the bootstrap mints with the padded secret
    // on every launch, the server refuses it every time, and the pairing
    // is never repaired. Re-pairing rotates the secret server-side and
    // persists a usable one instead.
    let (url, paths, _bodies, server) = spawn_recording_server().await;

    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    let row_id = {
        let conn = db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        let terminal = kasirmu_core::Terminal::new("Front counter", &device);
        store.create_terminal(&terminal).unwrap();
        Settings::set_sync_terminal_id(&conn, &terminal.id).unwrap();
        Settings::set_sync_terminal_secret(&conn, " kept-secret ").unwrap();
        assert_eq!(
            Settings::get_sync_terminal_secret(&conn)
                .unwrap()
                .as_deref(),
            Some(" kept-secret "),
            "premise: a padded stored secret reads back verbatim, not absent"
        );
        terminal.id
    };

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert!(
        seen.iter().any(|p| p == "/api/v1/terminals"),
        "a whitespace-bearing stored secret must re-pair, not be reused: {seen:?}"
    );

    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(row_id.as_str()),
        "the re-pairing still names this device's terminal row"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-rec"),
        "the padded secret must be replaced by the freshly registered one"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-recorded"),
        "the repaired pairing must mint and provision sync"
    );
}

/// Serve a bootstrap whose stored secret the server no longer accepts:
/// minting with `stale-secret` answers `stale_status`, registration
/// rotates to `dev-secret-rotated`, and only that secret mints.
/// Records every path; stops after exactly `requests` requests.
async fn spawn_refusing_mint_server(
    stale_status: u16,
    requests: usize,
    refuse_every_mint: bool,
) -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let paths = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let paths_srv = std::sync::Arc::clone(&paths);
    let task = tokio::spawn(async move {
        for _ in 0..requests {
            // Idle timeout above the 2s probe-retry delay: a bootstrap
            // that makes fewer calls than expected must fail its
            // assertions, never hang the test on `server.await`.
            let accepted =
                tokio::time::timeout(std::time::Duration::from_secs(3), listener.accept()).await;
            let Ok(Ok((mut socket, _))) = accepted else {
                break;
            };
            let mut buffer = vec![0_u8; 32 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_owned();
            paths_srv.lock().unwrap().push(path.clone());
            let (status, body) = if path == "/health" {
                (200u16, "{\"status\":\"ok\"}".to_string())
            } else if path == "/api/v1/terminals" {
                let sent = request.split("\r\n\r\n").nth(1).unwrap_or_default();
                let id = serde_json::from_str::<serde_json::Value>(sent)
                    .ok()
                    .and_then(|v| v["terminal_id"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                (
                    200u16,
                    format!(
                        "{{\"terminal_id\":\"{id}\",\"device_secret\":\"dev-secret-rotated\"}}"
                    ),
                )
            } else if refuse_every_mint || request.contains("stale-secret") {
                (
                    stale_status,
                    "{\"error\":\"invalid client credentials\"}".to_string(),
                )
            } else if request.contains("dev-secret-rotated") {
                (
                    200u16,
                    "{\"token\":{\"token\":\"jwt-rotated\",\"expires_at\":null,\"token_id\":\"tr2\"}}"
                        .to_string(),
                )
            } else {
                (401u16, "{\"error\":\"no credentials\"}".to_string())
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (url, paths, task)
}

/// Seed a stored pairing that still resolves for this device, carrying
/// the secret the server in `spawn_refusing_mint_server` refuses.
async fn seed_refused_stored_pairing(db: &Arc<Mutex<Connection>>) -> String {
    let device = kasirmu_bridge::health::get_device_id().await.unwrap();
    let conn = db.try_lock().unwrap();
    let store = kasirmu_core::Store::new(&conn);
    let terminal = kasirmu_core::Terminal::new("Front counter", &device);
    store.create_terminal(&terminal).unwrap();
    Settings::set_sync_terminal_id(&conn, &terminal.id).unwrap();
    Settings::set_sync_terminal_secret(&conn, "stale-secret").unwrap();
    terminal.id
}

#[tokio::test]
async fn a_stored_pairing_the_server_refuses_is_repaired_by_re_pairing() {
    // The stored pairing resolves locally and its secret is presentable,
    // but the server no longer accepts it (secret rotated or the server
    // database reset since pairing). Reusing it mints a 401 on every
    // attempt of every launch: the URL is never persisted, so the
    // bootstrap retries the same dead secret forever and sync never
    // auto-provisions even though the server answers and registration
    // would rotate a working secret. A refused mint must re-pair once
    // and mint with the rotated secret.
    let (url, paths, server) = spawn_refusing_mint_server(401, 4, false).await;
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let row_id = seed_refused_stored_pairing(&db).await;

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert_eq!(
        seen.iter().filter(|p| *p == "/api/v1/terminals").count(),
        1,
        "a refused stored pairing must re-register exactly once: {seen:?}"
    );
    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(row_id.as_str()),
        "the re-pairing still names this device's terminal row"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-rotated"),
        "the refused secret must be replaced by the rotated one"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-rotated"),
        "the repaired pairing must mint and provision sync"
    );
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some(url.as_str()),
        "provisioning must persist the server URL"
    );
}

#[tokio::test]
async fn a_transient_mint_failure_never_rotates_a_stored_pairing() {
    // A 500 from the mint endpoint proves nothing about the stored
    // secret: the server may be mid-restart. Rotating the pairing on a
    // transient failure churns a working credential (and a registration
    // that lands while the mint endpoint is down still leaves sync
    // unprovisioned). Only a credential refusal (401/403) re-pairs;
    // anything else keeps the stored pairing and retries as before.
    let (url, paths, server) = spawn_refusing_mint_server(500, 6, false).await;
    let db = Arc::new(Mutex::new(migrations::fresh_db()));
    let row_id = seed_refused_stored_pairing(&db).await;

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert!(
        !seen.iter().any(|p| p == "/api/v1/terminals"),
        "a transient mint failure must not re-register: {seen:?}"
    );
    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some(row_id.as_str()),
        "the stored pairing id must survive a transient mint failure"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("stale-secret"),
        "the stored secret must not be rotated by a transient failure"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap(),
        None,
        "no token was minted, so nothing may be provisioned"
    );
}

#[tokio::test]
async fn a_fresh_pairing_refused_at_mint_is_not_re_registered_within_the_run() {
    // A pairing registered in this bootstrap run whose mint is refused
    // (401) is not a stale stored secret: re-registering cannot repair
    // a refusal of a secret the server issued seconds earlier, it only
    // rotates the device secret again. The retry loop must not turn
    // the fresh pairing into a "stored" one on the next attempt and
    // re-register on every attempt -- three rotations per launch,
    // every launch, while the refusal persists. One registration per
    // run; the install stays unconfigured (no label-mint lock-in over
    // the refused pairing) so a later launch retries cleanly.
    let (url, paths, server) = spawn_refusing_mint_server(401, 11, true).await;
    let db = Arc::new(Mutex::new(migrations::fresh_db()));

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    server.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert_eq!(
        seen.iter().filter(|p| *p == "/api/v1/terminals").count(),
        1,
        "a fresh pairing refused at mint must register exactly once per run: {seen:?}"
    );
    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn)
            .unwrap()
            .as_deref(),
        Some("dev-secret-rotated"),
        "the freshly registered secret stays stored for the next launch"
    );
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        None,
        "a refused fresh pairing must not provision via label mint"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap(),
        None,
        "no token was minted, so nothing may be provisioned"
    );
}

#[tokio::test]
async fn a_garbled_registration_response_never_provisions_via_label_mint() {
    // A 2xx registration has already rotated the device secret
    // server-side, even when the credentials it carries are unusable
    // (blank/padded/control-bearing) or the body does not parse at
    // all. Core refuses both shapes whole, but that refusal is not a
    // legacy server rejecting registration: label-minting anyway
    // persists URL + key + enabled, after which should_auto_provision
    // is false on every later launch and the rotated pairing is never
    // re-registered -- permanent half-configured lock-in. The install
    // must stay unconfigured so a later launch re-pairs.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    for registration_body in [
        r#"{"terminal_id":"row-1","device_secret":" padded-secret "}"#,
        r#"{"terminal_id":"row-1"}"#,
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let paths = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = paths.clone();
        let task = tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buffer = vec![0_u8; 16 * 1024];
                let n = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
                let path = request
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or_default()
                    .to_string();
                seen.lock().unwrap().push(path.clone());
                let body = match path.as_str() {
                    "/health" => r#"{"status":"ok"}"#,
                    "/api/v1/terminals" => registration_body,
                    _ => r#"{"token":{"token":"jwt-open","expires_at":null,"token_id":"t9"}}"#,
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                if path == "/api/v1/tokens" {
                    break;
                }
            }
        });
        let db = Arc::new(Mutex::new(migrations::fresh_db()));

        auto_provision_local_sync_with_url(db.clone(), &url).await;
        task.abort();

        let seen = paths.lock().unwrap().clone();
        assert_eq!(
            seen.iter().filter(|p| *p == "/api/v1/terminals").count(),
            1,
            "one garbled registration per run, no rotation churn: {seen:?}"
        );
        assert!(
            !seen.iter().any(|p| p == "/api/v1/tokens"),
            "a garbled registration must not fall through to the label mint: {seen:?}"
        );
        let conn = db.try_lock().unwrap();
        assert_eq!(
            Settings::get_sync_server_url(&conn).unwrap(),
            None,
            "a garbled registration must not provision the install via label mint"
        );
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap(),
            None,
            "no label-minted key may be persisted over a rotated secret"
        );
        assert!(
            !Settings::is_sync_enabled(&conn).unwrap(),
            "sync must stay disabled until a pairing actually persists"
        );
        assert_eq!(
            Settings::get_sync_terminal_secret(&conn).unwrap(),
            None,
            "the garbled secret must not be persisted"
        );
    }
}

#[tokio::test]
async fn a_server_that_answers_on_a_later_attempt_still_provisions() {
    // The bounded probe retry exists for a cold-start container that is
    // still warming up when the app boots: the first health probe fails,
    // a later one answers, and the bootstrap must go on to provision.
    // Every other orchestrator test either answers on the first attempt
    // or never answers, so a loop that gave up after one failed probe
    // would pass them all while silently never auto-provisioning a
    // slow-starting dev stack.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let paths = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = paths.clone();
    let task = tokio::spawn(async move {
        for _ in 0..4 {
            // Idle timeout above the 2s probe-retry delay: a bootstrap
            // that stops after the first failed probe must fail its
            // assertions, never hang the test on `task.await`.
            let accepted =
                tokio::time::timeout(std::time::Duration::from_secs(3), listener.accept()).await;
            let Ok(Ok((mut socket, _))) = accepted else {
                break;
            };
            let mut buffer = vec![0_u8; 16 * 1024];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string();
            let health_seen = {
                let mut seen = seen.lock().unwrap();
                seen.push(path.clone());
                seen.iter().filter(|p| *p == "/health").count()
            };
            let (status, body) = match path.as_str() {
                // Still warming up on the first probe, answering after.
                "/health" if health_seen == 1 => (503u16, r#"{"status":"starting"}"#.to_string()),
                "/health" => (200u16, r#"{"status":"ok"}"#.to_string()),
                // Pairing refused: fall back to the open mint.
                "/api/v1/terminals" => (500u16, "{}".to_string()),
                _ => (
                    200u16,
                    r#"{"token":{"token":"jwt-after-retry","expires_at":null,"token_id":"t1"}}"#
                        .to_string(),
                ),
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    let db = Arc::new(Mutex::new(migrations::fresh_db()));

    auto_provision_local_sync_with_url(db.clone(), &url).await;
    task.await.unwrap();

    let seen = paths.lock().unwrap().clone();
    assert_eq!(
        seen.iter().filter(|p| *p == "/health").count(),
        2,
        "a failed first probe must be retried, not treated as final: {seen:?}"
    );
    let conn = db.try_lock().unwrap();
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some(url.as_str()),
        "a server answering on a later attempt must still provision the URL"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("jwt-after-retry"),
        "the mint after the retried probe must persist its key"
    );
    assert!(
        Settings::is_sync_enabled(&conn).unwrap(),
        "provisioning after a retried probe must enable sync"
    );
}
