use super::*;
use axum::routing::{get, post};
use std::time::Duration as StdDuration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn slow_app(timeout: StdDuration) -> Router {
    Router::new()
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(StdDuration::from_secs(60)).await;
                "done"
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            timeout,
            request_timeout_middleware,
        ))
}

#[tokio::test]
async fn request_timeout_cuts_a_hanging_handler() {
    let resp = slow_app(StdDuration::from_millis(50))
        .oneshot(Request::builder().uri("/slow").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::REQUEST_TIMEOUT);
}

#[tokio::test]
async fn concurrency_shed_refuses_past_the_ceiling_instead_of_queueing() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let app = Router::new()
        .route(
            "/hold",
            get({
                let entered = Arc::clone(&entered);
                let release = Arc::clone(&release);
                move || {
                    let entered = Arc::clone(&entered);
                    let release = Arc::clone(&release);
                    async move {
                        entered.notify_one();
                        release.notified().await;
                        "done"
                    }
                }
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            concurrency_semaphore(1),
            concurrency_shed_middleware,
        ));

    let first = tokio::spawn(
        app.clone()
            .oneshot(Request::builder().uri("/hold").body(Body::empty()).unwrap()),
    );
    entered.notified().await;

    // The single permit is held: the next request is shed, not queued.
    let shed = tokio::time::timeout(
        StdDuration::from_secs(2),
        app.clone()
            .oneshot(Request::builder().uri("/hold").body(Body::empty()).unwrap()),
    )
    .await
    .expect("shed response must not wait for the held permit")
    .unwrap();
    assert_eq!(shed.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(shed.headers().get("retry-after").unwrap(), "1");

    release.notify_one();
    let first = first.await.unwrap().unwrap();
    assert_eq!(first.status(), StatusCode::OK);
}

#[tokio::test]
async fn admin_middleware_runs_before_body_extraction() {
    let app = Router::new()
        .route(
            "/admin",
            post(|_body: axum::Json<serde_json::Value>| async { "ok" }),
        )
        .layer(axum::middleware::from_fn_with_state(
            (
                crate::mount::MountSurface::Cloud,
                Some("operator-key".to_string()),
            ),
            require_admin_middleware,
        ));
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin")
                .header("Content-Type", "application/json")
                .body(Body::from("{not json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

async fn spawn_door(limits: DoorLimits) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new().route("/health", get(|| async { "ok" }));
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(serve_with_limits(listener, app, limits, async move {
        let _ = rx.await;
    }));
    (addr, tx)
}

#[tokio::test]
async fn serve_with_limits_answers_and_shuts_down() {
    let (addr, shutdown) = spawn_door(DoorLimits::new(8)).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /health HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::default();
    stream.read_to_string(&mut buf).await.unwrap();
    assert!(buf.contains("200"), "unexpected response: {buf}");
    assert!(buf.ends_with("ok"), "unexpected response: {buf}");
    let _ = shutdown.send(());
}

#[tokio::test]
async fn header_drip_is_cut_by_the_header_read_timeout() {
    let mut limits = DoorLimits::new(8);
    limits.header_read_timeout = StdDuration::from_millis(200);
    let (addr, shutdown) = spawn_door(limits).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    // A partial header block, then silence: the door must close the
    // connection on its own deadline instead of holding it open.
    stream
        .write_all(b"GET /health HTTP/1.1\r\nhost: local")
        .await
        .unwrap();
    let mut buf = [0u8; 64];
    let read = tokio::time::timeout(StdDuration::from_secs(3), stream.read(&mut buf))
        .await
        .expect("server must close a dripping header block");
    match read {
        Ok(0) => {}
        Ok(n) => panic!("expected connection close, read {n} bytes"),
        Err(_) => {} // reset is also a close
    }
    let _ = shutdown.send(());
}

#[tokio::test]
async fn connection_ceiling_sheds_instead_of_queueing() {
    let mut limits = DoorLimits::new(1);
    limits.header_read_timeout = StdDuration::from_secs(30);
    let (addr, shutdown) = spawn_door(limits).await;

    // Hold the single connection slot with a partial request.
    let mut held = TcpStream::connect(addr).await.unwrap();
    held.write_all(b"GET /health HTTP/1.1\r\nhost: local")
        .await
        .unwrap();
    tokio::time::sleep(StdDuration::from_millis(100)).await;

    // The next connection is shed (closed without a response), not
    // parked in the backlog until the holder finishes.
    let mut shed = TcpStream::connect(addr).await.unwrap();
    shed.write_all(b"GET /health HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::default();
    let read = tokio::time::timeout(StdDuration::from_secs(3), shed.read_to_string(&mut buf))
        .await
        .expect("shed connection must close promptly");
    assert!(
        read.is_err() || buf.is_empty(),
        "shed connection must not be served, got: {buf}"
    );

    // Once the holder goes away the door serves again.
    drop(held);
    tokio::time::sleep(StdDuration::from_millis(100)).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /health HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::default();
    stream.read_to_string(&mut buf).await.unwrap();
    assert!(buf.contains("200"), "unexpected response: {buf}");
    let _ = shutdown.send(());
}

#[test]
fn door_limits_default_is_the_standalone_door() {
    let limits = DoorLimits::default();
    assert_eq!(limits.max_connections, 256);
    assert_eq!(limits.header_read_timeout, HEADER_READ_TIMEOUT);
    assert_eq!(limits.drain_timeout, StdDuration::from_secs(10));
}

/// Shutdown must not wait forever on a connection that never
/// finishes: past the drain deadline the door abandons in-flight
/// connections and returns, so a stuck handler cannot block process
/// exit (or a deploy) indefinitely.
#[tokio::test]
async fn shutdown_abandons_connections_past_the_drain_deadline() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let app = Router::new().route(
        "/hang",
        get({
            let entered = Arc::clone(&entered);
            move || {
                let entered = Arc::clone(&entered);
                async move {
                    entered.notify_one();
                    tokio::time::sleep(StdDuration::from_secs(60)).await;
                    "done"
                }
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut limits = DoorLimits::new(8);
    limits.drain_timeout = StdDuration::from_millis(200);
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(serve_with_limits(listener, app, limits, async move {
        let _ = rx.await;
    }));

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /hang HTTP/1.1\r\nhost: localhost\r\n\r\n")
        .await
        .unwrap();
    entered.notified().await;

    let _ = tx.send(());
    tokio::time::timeout(StdDuration::from_secs(5), serve)
        .await
        .expect("serve must return after the drain deadline, not hang")
        .unwrap()
        .unwrap();
    drop(stream);
}

/// The graceful half: an idle keep-alive connection is closed by
/// the shutdown (not left half-open), and serve returns promptly
/// without needing the drain deadline.
#[tokio::test]
async fn shutdown_gracefully_closes_idle_keep_alive() {
    let (addr, shutdown) = spawn_door(DoorLimits::new(8)).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /health HTTP/1.1\r\nhost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut buf = [0u8; 512];
    let n = stream.read(&mut buf).await.unwrap();
    assert!(
        String::from_utf8_lossy(&buf[..n]).contains("200"),
        "unexpected response"
    );

    let _ = shutdown.send(());
    // The server closes the keep-alive connection on shutdown.
    let mut rest = String::default();
    tokio::time::timeout(StdDuration::from_secs(3), stream.read_to_string(&mut rest))
        .await
        .expect("keep-alive connection must close on shutdown")
        .unwrap();
}

/// A throwaway self-signed identity shaped like the LAN one (ADR-88
/// D3: SANs are the bind IP + `kasirmu.local`, ALPN `h2,http/1.1`,
/// TLS 1.2 floor, ring provider), plus a client connector that trusts
/// exactly that certificate — the fingerprint/PEM pairing an
/// integrator performs, in miniature.
fn test_tls_pair() -> (tokio_rustls::TlsAcceptor, tokio_rustls::TlsConnector) {
    use tokio_rustls::rustls;

    let key_pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let mut params = rcgen::CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.subject_alt_names = vec![
        rcgen::SanType::IpAddress(std::net::IpAddr::from([127, 0, 0, 1])),
        rcgen::SanType::DnsName(rcgen::string::Ia5String::try_from("kasirmu.local").unwrap()),
    ];
    params.is_ca = rcgen::IsCa::NoCa;
    params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let certificate = params.self_signed(&key_pair).unwrap();
    let cert_der = certificate.der().clone();

    // ADR-88 D3 pins the ring provider explicitly (one crypto
    // provider in the tree); rustls deprecates it for lacking
    // post-quantum key exchange, hence the allow, as in
    // kasirmu-local-api's identity builder.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut server_config = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert_der.clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
                key_pair.serialize_der(),
            )),
        )
        .unwrap();
    server_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert_der).unwrap();
    let mut client_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    client_config.alpn_protocols = vec![b"http/1.1".to_vec()];

    (
        tokio_rustls::TlsAcceptor::from(Arc::new(server_config)),
        tokio_rustls::TlsConnector::from(Arc::new(client_config)),
    )
}

async fn spawn_tls_door(
    limits: DoorLimits,
    handshake_timeout: StdDuration,
) -> (
    SocketAddr,
    tokio_rustls::TlsConnector,
    tokio::sync::oneshot::Sender<()>,
) {
    let (acceptor, connector) = test_tls_pair();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    // The handler echoes the ConnectInfo peer, so a served request
    // proves the extension survived TLS termination.
    let app = Router::new().route(
        "/peer",
        get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.ip().to_string() }),
    );
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(serve_tls_with_limits(
        listener,
        app,
        limits,
        acceptor,
        handshake_timeout,
        async move {
            let _ = rx.await;
        },
    ));
    (addr, connector, tx)
}

async fn tls_get_peer(addr: SocketAddr, connector: &tokio_rustls::TlsConnector) -> String {
    use tokio_rustls::rustls::pki_types::ServerName;

    let tcp = TcpStream::connect(addr).await.unwrap();
    let server_name = ServerName::IpAddress(std::net::IpAddr::from([127, 0, 0, 1]).into());
    let mut tls = tokio::time::timeout(
        StdDuration::from_secs(3),
        connector.connect(server_name, tcp),
    )
    .await
    .expect("TLS handshake must complete")
    .expect("client trusting the test certificate must be accepted");
    assert_eq!(
        tls.get_ref().1.alpn_protocol(),
        Some(b"http/1.1".as_slice()),
        "ALPN must come from the acceptor config"
    );
    tls.write_all(b"GET /peer HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::default();
    tokio::time::timeout(StdDuration::from_secs(3), tls.read_to_string(&mut buf))
        .await
        .expect("TLS response must arrive")
        .unwrap();
    buf
}

#[test]
fn tls_handshake_timeout_is_the_adr88_deadline() {
    assert_eq!(TLS_HANDSHAKE_TIMEOUT, StdDuration::from_secs(5));
}

#[tokio::test]
async fn tls_request_is_served_with_connect_info_peer() {
    let (addr, connector, shutdown) =
        spawn_tls_door(DoorLimits::new(8), TLS_HANDSHAKE_TIMEOUT).await;
    let buf = tls_get_peer(addr, &connector).await;
    assert!(buf.contains("200"), "unexpected response: {buf}");
    assert!(
        buf.ends_with("127.0.0.1"),
        "ConnectInfo peer must reach the handler over TLS: {buf}"
    );
    let _ = shutdown.send(());
}

/// ADR-88 D3: the LAN listener speaks TLS only — a plain-HTTP probe
/// must get no HTTP response (a TLS alert / closed connection, never
/// a status line an integrator or scanner could read).
#[tokio::test]
async fn plain_http_probe_gets_no_http_response_from_tls_door() {
    let (addr, _connector, shutdown) =
        spawn_tls_door(DoorLimits::new(8), TLS_HANDSHAKE_TIMEOUT).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /peer HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = Vec::new();
    let read = tokio::time::timeout(StdDuration::from_secs(3), stream.read_to_end(&mut buf))
        .await
        .expect("plain-HTTP probe must be closed, not held open");
    // A reset is also a close; either way no HTTP bytes may come back.
    if read.is_ok() {
        assert!(
            !buf.starts_with(b"HTTP/"),
            "plain HTTP must never be answered in kind: {:?}",
            String::from_utf8_lossy(&buf)
        );
    }
    let _ = shutdown.send(());
}

/// ADR-88 D6: the handshake has its own deadline inside the
/// connection permit — a peer that never sends a ClientHello is cut
/// at the deadline and its permit returns, so with a ceiling of one
/// the next (honest) connection is still served.
#[tokio::test]
async fn silent_handshake_is_cut_at_the_deadline_and_frees_its_permit() {
    let (addr, connector, shutdown) =
        spawn_tls_door(DoorLimits::new(1), StdDuration::from_millis(200)).await;

    let mut silent = TcpStream::connect(addr).await.unwrap();
    let started = std::time::Instant::now();
    let mut buf = [0u8; 64];
    let read = tokio::time::timeout(StdDuration::from_secs(3), silent.read(&mut buf))
        .await
        .expect("server must cut a handshake that never starts");
    match read {
        Ok(0) => {}
        Ok(n) => panic!("expected connection close, read {n} bytes"),
        Err(_) => {} // reset is also a close
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed >= StdDuration::from_millis(100),
        "cut must come from the 200ms deadline, not an instant refusal: {elapsed:?}"
    );
    assert!(
        elapsed < StdDuration::from_secs(2),
        "cut must be prompt at the deadline: {elapsed:?}"
    );
    drop(silent);

    // The single permit is back: an honest TLS request is served
    // instead of shed.
    let buf = tls_get_peer(addr, &connector).await;
    assert!(buf.contains("200"), "unexpected response: {buf}");
    assert!(buf.ends_with("127.0.0.1"), "unexpected response: {buf}");
    let _ = shutdown.send(());
}

#[test]
fn tls_handshake_ceiling_default_is_sixteen() {
    assert_eq!(MAX_CONCURRENT_TLS_HANDSHAKES, 16);
    assert_eq!(
        DoorLimits::new(64).max_concurrent_tls_handshakes,
        MAX_CONCURRENT_TLS_HANDSHAKES,
        "the LAN door (64 connections) inherits the handshake ceiling"
    );
}

/// ADR-88 D6: below the connection ceiling sits a tighter
/// concurrent-handshake ceiling. Silent peers parked mid-handshake
/// fill it, and the next connection — even a valid TLS client — is
/// shed (closed immediately) instead of parking another handshake
/// task; once the silent peers go away the door serves again.
#[tokio::test]
async fn handshake_ceiling_sheds_past_the_limit_instead_of_parking() {
    use tokio_rustls::rustls::pki_types::ServerName;

    let mut limits = DoorLimits::new(8);
    limits.max_concurrent_tls_handshakes = 2;
    // Long handshake deadline: the shed must come from the ceiling,
    // not the deadline cutting the silent peers first.
    let (addr, connector, shutdown) = spawn_tls_door(limits, StdDuration::from_secs(10)).await;

    // Park both handshake slots with peers that never speak.
    let silent_a = TcpStream::connect(addr).await.unwrap();
    let silent_b = TcpStream::connect(addr).await.unwrap();
    tokio::time::sleep(StdDuration::from_millis(200)).await;

    // A valid TLS client is shed promptly: its handshake fails on a
    // closed connection rather than completing or hanging.
    let tcp = TcpStream::connect(addr).await.unwrap();
    let server_name = ServerName::IpAddress(std::net::IpAddr::from([127, 0, 0, 1]).into());
    let attempt = tokio::time::timeout(
        StdDuration::from_secs(3),
        connector.connect(server_name, tcp),
    )
    .await;
    match attempt {
        Ok(Err(_shed)) => {}
        Ok(Ok(_tls)) => panic!("handshake past the ceiling must be shed, not served"),
        Err(_elapsed) => panic!("shed handshake must close promptly, not hang"),
    }

    // The ceiling is a bound, not a wedge: freeing the silent peers
    // lets an honest TLS request through again.
    drop(silent_a);
    drop(silent_b);
    tokio::time::sleep(StdDuration::from_millis(200)).await;
    let buf = tls_get_peer(addr, &connector).await;
    assert!(buf.contains("200"), "unexpected response: {buf}");
    let _ = shutdown.send(());
}

/// The handshake permit is released before HTTP serving: with a
/// ceiling of one, a connection that finished its handshake and is
/// now dripping headers must not block the next handshake.
#[tokio::test]
async fn handshake_permit_is_released_before_http_serving() {
    use tokio_rustls::rustls::pki_types::ServerName;

    let mut limits = DoorLimits::new(8);
    limits.max_concurrent_tls_handshakes = 1;
    limits.header_read_timeout = StdDuration::from_secs(30);
    let (addr, connector, shutdown) = spawn_tls_door(limits, TLS_HANDSHAKE_TIMEOUT).await;

    // Complete one handshake, then hold the connection open with a
    // partial header block.
    let tcp = TcpStream::connect(addr).await.unwrap();
    let server_name = ServerName::IpAddress(std::net::IpAddr::from([127, 0, 0, 1]).into());
    let mut held = tokio::time::timeout(
        StdDuration::from_secs(3),
        connector.connect(server_name, tcp),
    )
    .await
    .expect("first handshake must complete")
    .expect("first handshake must be accepted");
    held.write_all(b"GET /peer HTTP/1.1\r\nhost: local")
        .await
        .unwrap();
    tokio::time::sleep(StdDuration::from_millis(100)).await;

    // The single handshake slot is free again even though the first
    // connection is still open: a second client handshakes and is
    // served.
    let buf = tls_get_peer(addr, &connector).await;
    assert!(buf.contains("200"), "unexpected response: {buf}");
    assert!(buf.ends_with("127.0.0.1"), "unexpected response: {buf}");

    drop(held);
    let _ = shutdown.send(());
}
