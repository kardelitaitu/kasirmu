//! ADR-88 Slice 4 LAN listener tests: settings validation matrix,
//! save-time bind test, and real-socket TLS end-to-end over the LAN
//! mount (verification against the exported PEM, never disabled).

use super::*;
use crate::{
    ApiKeyMount, LocalApiHandle, StoreAuditSink, api_key_doors, load_or_create_secret, mint_token,
    open_api_store_connection, start_with_audit_and_keys,
};
use std::future::Future;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

const STORE_ID: &str = "store-a";
const LAN_BIND: &str = "192.168.1.50";

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

// ── Validation matrix (ADR-88 D2) ───────────────────────────────────

#[test]
fn validate_lan_config_accepts_rfc1918_and_ula() {
    for bind in [
        "10.0.0.1",
        "10.255.255.254",
        "172.16.0.1",
        "172.31.255.254",
        "192.168.1.50",
        "fd00::1",
        "fc00::1",
        "fd12:3456::1",
    ] {
        let config = validate_lan_config(bind, DEFAULT_LAN_PORT, 3099)
            .unwrap_or_else(|e| panic!("{bind} must be accepted: {e}"));
        assert_eq!(config.bind, ip(bind));
        assert_eq!(config.port, DEFAULT_LAN_PORT);
    }
    // Surrounding whitespace from a settings field is trimmed.
    assert!(validate_lan_config(" 192.168.1.50 ", 3100, 3099).is_ok());
}

#[test]
fn validate_lan_config_refuses_non_private_binds_with_reason_named() {
    for (bind, reason) in [
        ("", "empty"),
        ("   ", "empty"),
        ("kasirmu.local", "hostname"),
        ("localhost", "hostname"),
        ("register.lan", "hostname"),
        ("192.168.1", "IP literal"),
        ("192.168.001.50", "IP literal"),
        ("fe80::1%eth0", "zone"),
        ("127.0.0.1", "loopback"),
        ("127.5.0.1", "loopback"),
        ("::1", "loopback"),
        ("0.0.0.0", "unspecified"),
        ("::", "unspecified"),
        ("224.0.0.1", "multicast"),
        ("ff02::1", "multicast"),
        ("169.254.1.1", "link-local"),
        ("fe80::1", "link-local"),
        ("8.8.8.8", "public"),
        ("1.1.1.1", "public"),
        ("172.32.0.1", "public"),
        ("192.169.1.1", "public"),
        ("2606:4700:4700::1111", "public"),
        ("100.64.0.1", "CGNAT"),
        ("100.127.255.254", "CGNAT"),
        ("192.0.2.1", "documentation"),
        ("198.51.100.1", "documentation"),
        ("203.0.113.1", "documentation"),
        ("2001:db8::1", "documentation"),
        ("::ffff:192.168.1.50", "IPv4-mapped"),
        ("::ffff:c0a8:0132", "IPv4-mapped"),
        ("255.255.255.255", "broadcast"),
        ("198.18.0.1", "benchmarking"),
        ("240.0.0.1", "reserved"),
        ("0.1.2.3", "reserved"),
    ] {
        let err = validate_lan_config(bind, DEFAULT_LAN_PORT, 3099)
            .unwrap_err_or_else(|c| panic!("{bind:?} must be refused, got {c:?}"));
        assert!(
            err.to_lowercase().contains(&reason.to_lowercase()),
            "bind {bind:?}: error must name {reason:?}, got: {err}"
        );
    }
}

trait UnwrapErrOrElse<T, E> {
    fn unwrap_err_or_else<F: FnOnce(T) -> E>(self, f: F) -> E;
}

impl<T, E> UnwrapErrOrElse<T, E> for Result<T, E> {
    fn unwrap_err_or_else<F: FnOnce(T) -> E>(self, f: F) -> E {
        match self {
            Ok(v) => f(v),
            Err(e) => e,
        }
    }
}

#[test]
fn validate_lan_config_refuses_bad_ports() {
    for (port, loopback, reason) in [
        (0_u16, 3099_u16, "1024"),
        (80, 3099, "1024"),
        (1023, 3099, "1024"),
        (3099, 3099, "loopback"),
        (9180, 3099, "9180"),
        (9180, 9180, "9180"),
    ] {
        let err = validate_lan_config(LAN_BIND, port, loopback)
            .unwrap_err_or_else(|c| panic!("port {port} must be refused, got {c:?}"));
        assert!(
            err.contains(reason),
            "port {port}: error must name {reason:?}, got: {err}"
        );
    }
    assert!(validate_lan_config(LAN_BIND, 1024, 3099).is_ok());
    assert!(validate_lan_config(LAN_BIND, 65535, 3099).is_ok());
    // A non-default loopback port frees 3099 for LAN.
    assert!(validate_lan_config(LAN_BIND, 3099, 4000).is_ok());
}

// ── Settings read ───────────────────────────────────────────────────

fn migrated_conn() -> rusqlite::Connection {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn
}

#[test]
fn read_lan_settings_defaults_off_none_3100() {
    let conn = migrated_conn();
    let settings = read_lan_settings(&conn).unwrap();
    assert!(!settings.enabled);
    assert_eq!(settings.bind, None);
    assert_eq!(settings.port, DEFAULT_LAN_PORT);
    assert_eq!(DEFAULT_LAN_PORT, 3100);
}

#[test]
fn read_lan_settings_reads_stored_values() {
    let conn = migrated_conn();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_ENABLED, "1").unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_BIND, " 192.168.1.50 ").unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_PORT, "3200").unwrap();
    let settings = read_lan_settings(&conn).unwrap();
    assert!(settings.enabled);
    assert_eq!(settings.bind.as_deref(), Some(LAN_BIND));
    assert_eq!(settings.port, 3200);

    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_ENABLED, "0").unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_BIND, "   ").unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_PORT, "garbage").unwrap();
    let settings = read_lan_settings(&conn).unwrap();
    assert!(!settings.enabled);
    assert_eq!(settings.bind, None, "blank bind reads as unset");
    assert_eq!(settings.port, DEFAULT_LAN_PORT, "unparseable port defaults");

    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_PORT, "80").unwrap();
    assert_eq!(read_lan_settings(&conn).unwrap().port, DEFAULT_LAN_PORT);
}

#[test]
fn read_lan_settings_propagates_read_errors() {
    // No settings table: a failed read must not answer "disabled".
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let err = read_lan_settings(&conn).unwrap_err();
    assert!(err.contains("local_api.lan_"), "got: {err}");
}

// ── Save validation ─────────────────────────────────────────────────

#[test]
fn validate_lan_save_disabled_still_refuses_garbage() {
    // Garbage persisted while disabled would be inherited on enable.
    for (bind, port) in [
        (Some("8.8.8.8"), 3100_u16),
        (Some("kasirmu.local"), 3100),
        (Some("127.0.0.1"), 3100),
        (Some(LAN_BIND), 80),
        (Some(LAN_BIND), 3099),
        (Some(LAN_BIND), 9180),
        (None, 80),
    ] {
        assert!(
            validate_lan_save(false, bind, port, 3099).is_err(),
            "disabled save bind={bind:?} port={port} must refuse garbage"
        );
    }
    // Valid shape while disabled: no config, and NO bind test — an
    // unassigned private address saves fine while LAN is off.
    assert_eq!(
        validate_lan_save(false, Some("10.255.255.1"), 3100, 3099).unwrap(),
        None
    );
    assert_eq!(validate_lan_save(false, None, 3100, 3099).unwrap(), None);
    assert_eq!(
        validate_lan_save(false, Some("  "), 3100, 3099).unwrap(),
        None
    );
}

#[test]
fn validate_lan_save_enabled_requires_assigned_bind() {
    let err = validate_lan_save(true, None, 3100, 3099).unwrap_err();
    assert!(err.contains("bind"), "got: {err}");
    let err = validate_lan_save(true, Some("  "), 3100, 3099).unwrap_err();
    assert!(err.contains("bind"), "got: {err}");

    // Unassigned private address (DHCP moved): bind test refuses and
    // names the reason.
    match validate_lan_save(true, Some("10.255.255.1"), 3100, 3099) {
        Err(err) => assert!(
            err.contains("not assigned") || err.contains("cannot assign"),
            "got: {err}"
        ),
        Ok(config) => panic!("unassigned bind must refuse at save, got {config:?}"),
    }
}

#[test]
fn validate_lan_save_enabled_bind_tests_in_use_and_free() {
    // Needs a real assigned private address; the suggestion is the
    // only portable source. No suggestion (offline sandbox) skips.
    let Some(bind) = suggested_bind() else {
        eprintln!("no private default-route address; skipping bind-test arms");
        return;
    };
    let held = std::net::TcpListener::bind((bind, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    if port >= 1024 && port != 3099 && port != 9180 {
        let err = validate_lan_save(true, Some(&bind.to_string()), port, 3099).unwrap_err();
        assert!(err.contains("in use"), "got: {err}");
    }
    drop(held);
    // The just-freed port (or another ephemeral) validates enabled.
    let probe = std::net::TcpListener::bind((bind, 0)).unwrap();
    let free = probe.local_addr().unwrap().port();
    drop(probe);
    if free >= 1024 && free != 3099 && free != 9180 {
        let config = validate_lan_save(true, Some(&bind.to_string()), free, 3099)
            .unwrap()
            .expect("enabled save yields a config");
        assert_eq!(config, LanConfig { bind, port: free });
    }
}

#[test]
fn suggested_bind_is_private_or_none() {
    if let Some(bind) = suggested_bind() {
        let private = match bind {
            IpAddr::V4(v4) => v4.is_private(),
            IpAddr::V6(v6) => v6.is_unique_local(),
        };
        assert!(private, "suggestion must be RFC1918/ULA, got {bind}");
        assert!(!bind.is_loopback());
    }
}

// ── Real-socket fixture ─────────────────────────────────────────────

struct Fixture {
    _scratch: kasirmu_test_support::ScratchDir,
    dir: PathBuf,
    global_path: PathBuf,
    api_db: Arc<Mutex<rusqlite::Connection>>,
    api_path: PathBuf,
    secret: String,
    accounting_key: String,
}

async fn fixture(name: &str) -> Fixture {
    let scratch = kasirmu_test_support::ScratchDir::new(name);
    let dir = scratch.path().to_path_buf();
    let global_path = dir.join("global.sqlite");
    let mut global = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global.pragma_update(None, "journal_mode", "WAL").unwrap();
    global
        .busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    global
        .execute("UPDATE locations SET is_primary = 0", [])
        .unwrap();
    global
        .execute(
            "INSERT INTO locations (id, name, timezone, is_primary)
             VALUES (?1, 'Store A', '+07:00', 1)",
            rusqlite::params![STORE_ID],
        )
        .unwrap();
    let secret = load_or_create_secret(&global).unwrap();

    let manager =
        platform_core::StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    let (api_db, api_path) = open_api_store_connection(&manager, STORE_ID).unwrap();
    {
        let db = api_db.lock().await;
        db.execute("UPDATE locations SET is_primary = 0", [])
            .unwrap();
        db.execute(
            "INSERT INTO locations (id, name, timezone, is_primary)
             VALUES ('default', 'Main Store', '+07:00', 1)
             ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone, is_primary = 1",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor,
                                customer_id, version, tenant_id, tip_minor, service_charge_minor)
             VALUES ('sale-lan-1', 100000, 'IDR', 1, 'completed', 'cash', 100000, 0, NULL,
                     'cashier-1', '2026-12-29T01:00:00.000Z', '2026-12-29T01:00:00.000Z',
                     100000, 0, NULL, 1, 'default', 0, 0)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                     line_position, tax_minor, tenant_id)
             VALUES ('sale-lan-1-line', 'sale-lan-1', 'LAN-001', 1, 100000, 100000, 'IDR', 1, 0,
                     'default')",
            [],
        )
        .unwrap();
    }

    let created = api_key_doors::create_key(
        &global,
        "accounting-lan",
        STORE_ID,
        Some("accounting"),
        None,
        false,
        None,
        "user-lan",
        chrono::Utc::now(),
    )
    .unwrap();
    assert!(created.plaintext.starts_with("kasir_"));

    Fixture {
        _scratch: scratch,
        dir,
        global_path,
        api_db,
        api_path,
        secret,
        accounting_key: created.plaintext,
    }
}

/// The fixture shop is on a paid Pro+ plan unless a test says
/// otherwise: tier refusal is the tier tests' subject, not every
/// lifecycle test's (ADR-88 D10).
fn paid_tier() -> Arc<dyn kasirmu_api::lan_tier::LanTierProvider> {
    Arc::new(kasirmu_api::lan_tier::FixedLanTierProvider(
        kasirmu_api::lan_tier::LanTierAccess::ReadWrite,
    ))
}

impl Fixture {
    fn audit(&self) -> Option<Arc<dyn kasirmu_api::api_audit::AuditSink>> {
        Some(Arc::new(StoreAuditSink::new(
            self.api_db.clone(),
            STORE_ID.to_string(),
        )))
    }

    fn lan_future(&self) -> impl Future<Output = Result<LanApiHandle, String>> + Send + 'static {
        self.lan_future_with_tier(paid_tier())
    }

    fn lan_future_with_tier(
        &self,
        tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
    ) -> impl Future<Output = Result<LanApiHandle, String>> + Send + 'static {
        let db = self.api_db.clone();
        let db_path = self.api_path.clone();
        let image_dir = self.dir.join("images");
        let secret = self.secret.clone();
        let audit = self.audit();
        let keys = ApiKeyMount::new(self.global_path.clone(), STORE_ID);
        async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .map_err(|e| e.to_string())?;
            start_lan_on_listener(
                db,
                db_path,
                image_dir,
                secret,
                audit,
                keys,
                LanConfig {
                    bind: ip(LAN_BIND),
                    port: DEFAULT_LAN_PORT,
                },
                tier,
                listener,
            )
            .await
        }
    }

    fn loopback_future(
        &self,
    ) -> impl Future<Output = Result<LocalApiHandle, String>> + Send + 'static {
        let db = self.api_db.clone();
        let db_path = self.api_path.clone();
        let image_dir = self.dir.join("images");
        let secret = self.secret.clone();
        let audit = self.audit();
        let keys = ApiKeyMount::new(self.global_path.clone(), STORE_ID);
        async move { start_with_audit_and_keys(db, db_path, image_dir, secret, 0, audit, keys).await }
    }
}

/// One raw HTTP/1.1 request over TLS verified against `cert_pem`
/// (the exported pairing PEM as the sole root; SNI `kasirmu.local`).
#[allow(clippy::too_many_arguments)]
async fn tls_request(
    port: u16,
    cert_pem: &str,
    method: &str,
    path: &str,
    host: &str,
    bearer: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let der: Vec<u8> = {
        use base64::Engine;
        let b64: String = cert_pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap()
    };
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(der))
        .unwrap();
    // Ring provider explicitly, the tls_identity precedent: the
    // tree keeps one crypto provider and no aws-lc-rs.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let server_name = rustls::pki_types::ServerName::try_from("kasirmu.local").unwrap();
    let mut stream = connector.connect(server_name, tcp).await.unwrap();

    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if let Some(token) = bearer {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    for (name, value) in extra_headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    request.push_str("\r\n");
    if let Some(body) = body {
        request.push_str(body);
    }
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stream.read_to_end(&mut raw),
    )
    .await
    .expect("response within 10s")
    .unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no HTTP status line in: {text:.200}"));
    let (headers, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let body = if headers
        .to_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body)
    } else {
        body.to_string()
    };
    (status, body)
}

fn decode_chunked(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some((size_line, after)) = rest.split_once("\r\n") {
        let Ok(size) = usize::from_str_radix(size_line.trim(), 16) else {
            break;
        };
        if size == 0 {
            break;
        }
        let chunk = &after[..size.min(after.len())];
        out.push_str(chunk);
        rest = after[size.min(after.len())..]
            .strip_prefix("\r\n")
            .unwrap_or("");
    }
    out
}

#[tokio::test]
async fn lan_tls_end_to_end_keys_only() {
    let fx = fixture("kasirmu-local-api-lan-e2e").await;
    let handle = fx.lan_future().await.unwrap();
    let port = handle.port;
    assert_ne!(port, 0, "handle reports the actual bound port");
    assert_eq!(handle.bind, ip(LAN_BIND));
    assert_eq!(handle.base_url, format!("https://{LAN_BIND}:{port}/api/v1"));
    assert_eq!(handle.store_id, STORE_ID);
    assert!(handle.fingerprint.contains(':'), "grouped fingerprint");
    assert!(handle.cert_pem.contains("BEGIN CERTIFICATE"));
    let cert = handle.cert_pem.clone();
    let host = format!("kasirmu.local:{port}");
    let key = fx.accounting_key.as_str();

    // Accounting key reads sales over verified TLS.
    let (status, body) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/sales",
        &host,
        Some(key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("sale-lan-1"), "{body}");

    // Bind-IP Host spelling is equally accepted (SAN pair).
    let (status, _) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/sales",
        &format!("{LAN_BIND}:{port}"),
        Some(key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200);

    // No credential: 401, nothing learned.
    let (status, _) =
        tls_request(port, &cert, "GET", "/api/v1/sales", &host, None, &[], None).await;
    assert_eq!(status, 401);

    // Legacy JWT (valid on loopback) refused on LAN (D1).
    let legacy = mint_token(&fx.secret, "legacy-lan", Some(1)).unwrap();
    let (status, body) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/sales",
        &host,
        Some(&legacy.token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("invalid_token"), "{body}");

    // Public mint absent by construction: 404 with and without a key.
    for bearer in [Some(key), None] {
        let (status, _) = tls_request(
            port,
            &cert,
            "POST",
            "/api/v1/tokens",
            &host,
            bearer,
            &[],
            Some("{}"),
        )
        .await;
        assert_eq!(status, 404, "mint must be absent on LAN");
    }

    // Admin surface absent: the dev-open trap (admin_key None) is
    // unreachable — settings answers 404 even presenting the secret.
    for headers in [
        vec![],
        vec![("X-Admin-Key", fx.secret.as_str())],
        vec![("X-Admin-Key", "")],
    ] {
        let (status, _) = tls_request(
            port,
            &cert,
            "GET",
            "/api/v1/settings",
            &host,
            Some(key),
            &headers,
            None,
        )
        .await;
        assert_eq!(status, 404, "admin settings must be absent on LAN");
    }

    // No public health route.
    let (status, _) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/health",
        &host,
        Some(key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 404);

    // Spec is key-gated (D5): inventory is reconnaissance material.
    let (status, _) = tls_request(
        port,
        &cert,
        "GET",
        "/api/openapi.json",
        &host,
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, 401);
    let (status, body) = tls_request(
        port,
        &cert,
        "GET",
        "/api/openapi.json",
        &host,
        Some(key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200, "{body:.200}");
    assert!(body.contains("\"openapi\""), "{body:.200}");

    // Wrong Host refused before routing (DNS rebinding).
    let (status, body) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/sales",
        "evil.example",
        Some(key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("invalid_host"), "{body}");

    // Plain HTTP gets no HTTP response: TLS-only, no redirect.
    {
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        tcp.write_all(
            format!("GET /api/v1/sales HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut buf = [0_u8; 512];
        let read = tcp.read(&mut buf);
        let received = match read {
            Ok(n) => String::from_utf8_lossy(&buf[..n]).into_owned(),
            Err(_) => String::new(),
        };
        assert!(
            !received.contains("HTTP/"),
            "plain HTTP must not be answered, got: {received:?}"
        );
    }

    handle.stop_async().await;
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "listener socket released after stop_async"
    );
}

/// ADR-88 D6/D7 end to end over real TLS: the failure bucket
/// (20 per 5 minutes per peer) throttles credential probing
/// pre-auth, rotating forwarding headers mints no fresh bucket,
/// and the burst lands as an aggregated security audit row.
#[tokio::test]
async fn lan_failure_bucket_throttles_probing_over_tls() {
    let fx = fixture("kasirmu-local-api-lan-rate").await;
    let handle = fx.lan_future().await.unwrap();
    let port = handle.port;
    let cert = handle.cert_pem.clone();
    let host = format!("kasirmu.local:{port}");
    let bad_key = format!("kasir_{}", "0".repeat(64));

    // A legitimate poller passes first (successes consume no
    // failure allowance).
    let (status, _) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/sales",
        &host,
        Some(fx.accounting_key.as_str()),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200);

    for i in 0..20 {
        let xff = format!("203.0.113.{i}");
        let (status, _) = tls_request(
            port,
            &cert,
            "GET",
            "/api/v1/sales",
            &host,
            Some(&bad_key),
            &[("X-Forwarded-For", &xff)],
            None,
        )
        .await;
        assert_eq!(status, 401, "probe {i} is an auth failure, not yet shed");
    }
    // 21st probe: failure bucket exhausted, shed pre-auth.
    let (status, body) = tls_request(
        port,
        &cert,
        "GET",
        "/api/v1/sales",
        &host,
        Some(&bad_key),
        &[("X-Forwarded-For", "198.51.100.9")],
        None,
    )
    .await;
    assert_eq!(status, 429, "{body}");
    assert!(body.contains("rate_limited"), "{body}");

    handle.stop_async().await;
    crate::await_audit_writers().await;
    let db = fx.api_db.lock().await;
    let rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = ?1 AND details LIKE ?2",
            rusqlite::params!["local_api.lan_security", "%auth_failure%"],
            |row| row.get(0),
        )
        .unwrap();
    assert!(rows >= 1, "auth-failure burst audited, got {rows} rows");
}

#[tokio::test]
async fn loopback_unaffected_by_lan_start_and_stop() {
    let fx = fixture("kasirmu-local-api-lan-loopback").await;
    let loopback = fx.loopback_future().await.unwrap();
    let lan = fx.lan_future().await.unwrap();
    let client = reqwest::Client::new();

    let health = format!("{}/health", loopback.base_url);
    assert_eq!(client.get(&health).send().await.unwrap().status(), 200);
    let (status, _) = tls_request(
        lan.port,
        &lan.cert_pem,
        "GET",
        "/api/v1/sales",
        &format!("kasirmu.local:{}", lan.port),
        Some(&fx.accounting_key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200, "LAN answers beside loopback");

    lan.stop_async().await;
    assert_eq!(
        client.get(&health).send().await.unwrap().status(),
        200,
        "loopback still answers after LAN stops"
    );
    // Legacy JWT still works on loopback (surfaces are independent).
    let legacy = mint_token(&fx.secret, "legacy-loopback", Some(1)).unwrap();
    let resp = client
        .get(format!("{}/sales", loopback.base_url))
        .header("Authorization", format!("Bearer {}", legacy.token))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    loopback.stop_async().await;
}

#[tokio::test]
async fn dhcp_moved_bind_fails_closed_at_start() {
    let fx = fixture("kasirmu-local-api-lan-dhcp").await;
    // Fresh global DB so identity generation for the moved address
    // does not poison the fixture identity.
    let moved_global = fx.dir.join("moved-global.sqlite");
    {
        let mut conn = rusqlite::Connection::open(&moved_global).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let result = start_lan(
        fx.api_db.clone(),
        fx.api_path.clone(),
        fx.dir.join("images"),
        fx.secret.clone(),
        None,
        ApiKeyMount::new(moved_global, STORE_ID),
        LanConfig {
            bind: ip("10.255.255.1"),
            port: DEFAULT_LAN_PORT,
        },
        paid_tier(),
    )
    .await;
    match result {
        Err(err) => assert!(
            err.contains("not assigned")
                || err.contains("cannot assign")
                || err.contains("binding"),
            "start must fail closed naming the bind failure, got: {err}"
        ),
        Ok(handle) => {
            // This machine really has 10.255.255.1 assigned; the
            // fail-closed arm cannot be exercised here.
            eprintln!("10.255.255.1 is assigned on this machine; skipping DHCP arm");
            handle.stop_async().await;
        }
    }
}

#[tokio::test]
async fn start_lan_refuses_empty_secret_and_public_bind() {
    let fx = fixture("kasirmu-local-api-lan-refusals").await;
    let err = start_lan(
        fx.api_db.clone(),
        fx.api_path.clone(),
        fx.dir.join("images"),
        "   ".to_string(),
        None,
        ApiKeyMount::new(fx.global_path.clone(), STORE_ID),
        LanConfig {
            bind: ip(LAN_BIND),
            port: DEFAULT_LAN_PORT,
        },
        paid_tier(),
    )
    .await
    .unwrap_err_or_else(|_| panic!("empty secret must refuse"));
    assert!(err.contains("empty secret"), "got: {err}");

    // A hand-built config cannot smuggle a public bind past start.
    let err = start_lan(
        fx.api_db.clone(),
        fx.api_path.clone(),
        fx.dir.join("images"),
        fx.secret.clone(),
        None,
        ApiKeyMount::new(fx.global_path.clone(), STORE_ID),
        LanConfig {
            bind: ip("8.8.8.8"),
            port: DEFAULT_LAN_PORT,
        },
        paid_tier(),
    )
    .await
    .unwrap_err_or_else(|_| panic!("public bind must refuse"));
    assert!(err.contains("public"), "got: {err}");
}

#[tokio::test]
async fn restart_lan_failure_rolls_back_and_surfaces_original() {
    let fx = fixture("kasirmu-local-api-lan-restart").await;
    let mut servers = LocalApiServers {
        loopback: None,
        lan: Some(fx.lan_future().await.unwrap()),
    };

    let err = servers
        .restart_lan(
            async { Err::<LanApiHandle, String>("new bind exploded".to_string()) },
            Some(fx.lan_future()),
        )
        .await
        .unwrap_err();
    assert!(err.contains("new bind exploded"), "original error: {err}");
    let lan = servers.lan.as_ref().expect("rollback restored LAN");
    let (status, _) = tls_request(
        lan.port,
        &lan.cert_pem,
        "GET",
        "/api/v1/sales",
        &format!("kasirmu.local:{}", lan.port),
        Some(&fx.accounting_key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200, "rolled-back listener answers");

    // Successful restart replaces the handle; no rollback needed.
    servers
        .restart_lan(
            fx.lan_future(),
            None::<std::future::Ready<Result<LanApiHandle, String>>>,
        )
        .await
        .unwrap();
    assert!(servers.lan.is_some());

    // Failure with no rollback leaves LAN down and surfaces the error.
    let err = servers
        .restart_lan(
            async { Err::<LanApiHandle, String>("still broken".to_string()) },
            None::<std::future::Ready<Result<LanApiHandle, String>>>,
        )
        .await
        .unwrap_err();
    assert!(err.contains("still broken"));
    assert!(servers.lan.is_none());

    servers.stop_all_async().await;
}

#[tokio::test]
async fn restart_all_replaces_both_and_keeps_loopback_on_lan_failure() {
    let fx = fixture("kasirmu-local-api-lan-restart-all").await;
    let mut servers = LocalApiServers {
        loopback: Some(fx.loopback_future().await.unwrap()),
        lan: Some(fx.lan_future().await.unwrap()),
    };
    let client = reqwest::Client::new();

    servers
        .restart_all(async { fx.loopback_future().await.map(Some) }, async {
            fx.lan_future().await.map(Some)
        })
        .await
        .unwrap();
    let loopback = servers.loopback.as_ref().unwrap();
    assert_eq!(
        client
            .get(format!("{}/health", loopback.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    let lan = servers.lan.as_ref().unwrap();
    let (status, _) = tls_request(
        lan.port,
        &lan.cert_pem,
        "GET",
        "/api/v1/sales",
        &format!("kasirmu.local:{}", lan.port),
        Some(&fx.accounting_key),
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200);

    // LAN failure during a store switch keeps the new loopback up.
    let err = servers
        .restart_all(async { fx.loopback_future().await.map(Some) }, async {
            Err::<Option<LanApiHandle>, String>("lan down".to_string())
        })
        .await
        .unwrap_err();
    assert!(err.contains("lan down"));
    assert!(servers.lan.is_none());
    let loopback = servers.loopback.as_ref().expect("loopback survives");
    assert_eq!(
        client
            .get(format!("{}/health", loopback.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    servers.stop_all_async().await;
    assert!(servers.loopback.is_none() && servers.lan.is_none());
}

// ── ADR-88 D7: LAN lifecycle security events ─────────────────────────

/// Collecting sink: write events are irrelevant here, security events
/// are the subject.
#[derive(Default)]
struct SecurityCollector {
    security: std::sync::Mutex<Vec<kasirmu_api::api_audit::LanSecurityEvent>>,
}

impl kasirmu_api::api_audit::AuditSink for SecurityCollector {
    fn record(&self, _event: &kasirmu_api::api_audit::ApiWriteEvent) {}

    fn record_security(&self, event: &kasirmu_api::api_audit::LanSecurityEvent) {
        self.security.lock().unwrap().push(event.clone());
    }
}

impl SecurityCollector {
    fn take(&self) -> Vec<kasirmu_api::api_audit::LanSecurityEvent> {
        std::mem::take(&mut *self.security.lock().unwrap())
    }
}

/// A successful start records `lan_enabled` with the bind:port it
/// actually bound — the audit trail answers "when did this register
/// open itself to the segment, and where".
#[tokio::test]
async fn a_successful_lan_start_records_lan_enabled() {
    let fx = fixture("kasirmu-local-api-lan-audit-enabled").await;
    let collector = Arc::new(SecurityCollector::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let handle = start_lan_on_listener(
        fx.api_db.clone(),
        fx.api_path.clone(),
        fx.dir.join("images"),
        fx.secret.clone(),
        Some(collector.clone() as Arc<dyn kasirmu_api::api_audit::AuditSink>),
        ApiKeyMount::new(fx.global_path.clone(), STORE_ID),
        LanConfig {
            bind: ip(LAN_BIND),
            port: DEFAULT_LAN_PORT,
        },
        paid_tier(),
        listener,
    )
    .await
    .unwrap();

    let events = collector.take();
    // First start mints the identity: cert_generated precedes
    // lan_enabled (ADR-88 D7); both are lifecycle events.
    assert_eq!(events.len(), 2, "cert + lifecycle events: {events:?}");
    assert_eq!(events[0].kind, "cert_generated");
    assert_eq!(
        events[0].detail.as_deref(),
        Some(handle.fingerprint_sha256.as_str())
    );
    assert_eq!(events[1].kind, "lan_enabled");
    assert_eq!(events[1].surface, "lan");
    assert_eq!(events[1].peer_ip, None);
    assert_eq!(events[1].count, 1);
    assert_eq!(events[1].first_at, events[1].last_at);
    assert!(events[1].first_at > 0, "timestamps are unix seconds");
    assert_eq!(
        events[1].detail.as_deref(),
        Some(format!("{LAN_BIND}:{}", handle.port).as_str()),
        "detail names the bound bind:port and nothing secret"
    );
    handle.stop_async().await;
}

/// A refused start records `lan_start_failed` with the (capped)
/// reason — fail-closed must not also mean fail-silent in the trail.
#[tokio::test]
async fn a_refused_lan_start_records_lan_start_failed() {
    let fx = fixture("kasirmu-local-api-lan-audit-failed").await;
    let collector = Arc::new(SecurityCollector::default());
    let result = start_lan(
        fx.api_db.clone(),
        fx.api_path.clone(),
        fx.dir.join("images"),
        String::new(),
        Some(collector.clone() as Arc<dyn kasirmu_api::api_audit::AuditSink>),
        ApiKeyMount::new(fx.global_path.clone(), STORE_ID),
        LanConfig {
            bind: ip(LAN_BIND),
            port: DEFAULT_LAN_PORT,
        },
        paid_tier(),
    )
    .await;
    assert!(result.is_err(), "empty secret must refuse the start");

    let events = collector.take();
    assert_eq!(events.len(), 1, "exactly one lifecycle event: {events:?}");
    assert_eq!(events[0].kind, "lan_start_failed");
    assert_eq!(events[0].surface, "lan");
    assert_eq!(events[0].count, 1);
    let detail = events[0].detail.as_deref().unwrap_or_default();
    assert!(
        detail.contains("empty secret"),
        "detail carries the refusal reason, got: {detail}"
    );
    assert!(detail.chars().count() <= 256, "detail is capped");
}

/// The detail cap is by chars, not bytes, so a multi-byte error
/// string truncates on a char boundary instead of panicking.
#[test]
fn security_detail_truncates_to_256_chars() {
    let long = "é".repeat(300);
    let capped = truncate_security_detail(&long);
    assert_eq!(capped.chars().count(), 256);
    assert_eq!(truncate_security_detail("short"), "short");
}

/// A tier provider whose answer flips mid-flight, standing in for
/// an entitlement row changing under a running listener (ADR-88
/// D10: downgrade/lapse lands without a restart).
#[derive(Debug)]
struct FlippingTier(std::sync::atomic::AtomicU8);

impl FlippingTier {
    fn set(&self, access: kasirmu_api::lan_tier::LanTierAccess) {
        use kasirmu_api::lan_tier::LanTierAccess;
        let code = match access {
            LanTierAccess::NoAccess => 0,
            LanTierAccess::Read => 1,
            LanTierAccess::ReadWrite => 2,
        };
        self.0.store(code, std::sync::atomic::Ordering::SeqCst);
    }
}

impl kasirmu_api::lan_tier::LanTierProvider for FlippingTier {
    fn lan_tier_access(&self) -> kasirmu_api::lan_tier::LanTierAccess {
        use kasirmu_api::lan_tier::LanTierAccess;
        match self.0.load(std::sync::atomic::Ordering::SeqCst) {
            1 => LanTierAccess::Read,
            2 => LanTierAccess::ReadWrite,
            _ => LanTierAccess::NoAccess,
        }
    }
}

/// ADR-88 D10 over the real TLS surface: Pro write passes the
/// tier gate, Plus read continues while the grantable write
/// refuses 403 naming Pro, lapse to free refuses reads too — all
/// on ONE listener, flipping only the provider's answer.
#[tokio::test]
async fn tier_downgrade_and_lapse_apply_without_restart() {
    use kasirmu_api::lan_tier::LanTierAccess;
    let fx = fixture("kasirmu-local-api-lan-tier").await;
    let tier = Arc::new(FlippingTier(std::sync::atomic::AtomicU8::new(2)));
    let lan = fx
        .lan_future_with_tier(tier.clone() as Arc<dyn kasirmu_api::lan_tier::LanTierProvider>)
        .await
        .unwrap();
    let host = format!("kasirmu.local:{}", lan.port);
    let write = |lan: &LanApiHandle, host: &str, key: &str| {
        let port = lan.port;
        let pem = lan.cert_pem.clone();
        let host = host.to_string();
        let key = key.to_string();
        async move {
            tls_request(
                port,
                &pem,
                "PATCH",
                "/api/v1/products/prod-1/stock",
                &host,
                Some(&key),
                &[],
                Some(r#"{"quantity":1}"#),
            )
            .await
        }
    };
    let read = |lan: &LanApiHandle, host: &str, key: &str| {
        let port = lan.port;
        let pem = lan.cert_pem.clone();
        let host = host.to_string();
        let key = key.to_string();
        async move {
            tls_request(
                port,
                &pem,
                "GET",
                "/api/v1/sales",
                &host,
                Some(&key),
                &[],
                None,
            )
            .await
        }
    };

    // Pro: read ok; the grantable write passes the TIER gate
    // (the accounting key's missing inventory scope may still
    // refuse downstream — never with the tier error).
    let (status, _) = read(&lan, &host, &fx.accounting_key).await;
    assert_eq!(status, 200, "Pro read");
    let (_, body) = write(&lan, &host, &fx.accounting_key).await;
    assert!(
        !body.contains("lan_tier_required"),
        "Pro write must not tier-refuse: {body}"
    );

    // Downgrade to Plus on the same listener: read continues,
    // grantable write refuses 403 naming the Pro remedy.
    tier.set(LanTierAccess::Read);
    let (status, _) = read(&lan, &host, &fx.accounting_key).await;
    assert_eq!(status, 200, "Plus read continues");
    let (status, body) = write(&lan, &host, &fx.accounting_key).await;
    assert_eq!(status, 403, "Plus write refuses: {body}");
    assert!(body.contains("lan_tier_required"), "{body}");
    assert!(body.contains("Pro"), "remedy named: {body}");

    // Lapse to free: the listener refuses reads as well.
    tier.set(LanTierAccess::NoAccess);
    let (status, body) = read(&lan, &host, &fx.accounting_key).await;
    assert_eq!(status, 403, "free read refuses: {body}");
    assert!(body.contains("paid plan"), "remedy named: {body}");

    // Upgrade back: service resumes, still no restart.
    tier.set(LanTierAccess::ReadWrite);
    let (status, _) = read(&lan, &host, &fx.accounting_key).await;
    assert_eq!(status, 200, "re-upgrade resumes");
    lan.stop_async().await;
}

/// ADR-88 D7 residual: the aggregated auth-failure summary
/// flushes on the flusher timer, with no next request to poll it.
#[tokio::test]
async fn summary_flusher_emits_without_a_next_request() {
    use kasirmu_api::lan_rate_limit::{LanRateLimitConfig, LanRateLimiter};
    let collector = Arc::new(SecurityCollector::default());
    let limiter = Arc::new(LanRateLimiter::with_config(LanRateLimitConfig {
        aggregation_window: std::time::Duration::from_millis(60),
        ..LanRateLimitConfig::default()
    }));
    let peer = ip("192.168.1.99");
    let now = std::time::Instant::now();
    // First failure reports immediately (returned, not queued);
    // the next two fold into the pending summary.
    assert!(limiter.record_failure(peer, now, 1_700_000_000).is_some());
    assert!(limiter.record_failure(peer, now, 1_700_000_001).is_none());
    assert!(limiter.record_failure(peer, now, 1_700_000_002).is_none());

    let flusher = super::spawn_summary_flusher(
        limiter.clone(),
        collector.clone() as Arc<dyn kasirmu_api::api_audit::AuditSink>,
        std::time::Duration::from_millis(10),
    );
    // No further requests: only the timer can deliver this.
    let mut events = Vec::new();
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        events = collector.take();
        if !events.is_empty() {
            break;
        }
    }
    flusher.abort();
    assert_eq!(events.len(), 1, "one summary flushed: {events:?}");
    assert_eq!(events[0].kind, "auth_failure_summary");
    assert_eq!(events[0].count, 2, "both folded failures counted");
    assert_eq!(events[0].peer_ip.as_deref(), Some("192.168.1.99"));
}
