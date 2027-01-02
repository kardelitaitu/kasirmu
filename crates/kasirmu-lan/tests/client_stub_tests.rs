//! Scripted stub-server matrix for the LAN client (`start_lan_client`).
//!
//! A raw `TcpListener` on `127.0.0.1:0` plays the server byte-for-byte:
//! plain-mode line scripts (discovery, ping/empty skipping, malformed and
//! event-first lines, EOF reconnect, uplink), Noise-mode refusals
//! (garbage / oversized / closed handshake replies must reconnect, never
//! hang), and the `LanEvent::parse` typed-fallback matrix. All waits are
//! bounded by `tokio::time::timeout`; the only sleeps are the client's own
//! reconnect backoff, observed through accept counts.

use std::time::Duration;

use kasirmu_lan::{CrdtSyncEvent, KdsSyncEvent, LanClientConfig, LanEvent, start_lan_client};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);
const PING: &str = r#"{"type":"ping"}"#;
const KDS_BUMPED: &str = r#"{"type":"kds.line_item_bumped","kds_order_id":"ord-1","sale_id":"sale-1","line_item_id":"line-1","stations":["grill"],"to_status":"prepared","bumped_by":"tablet-a","occurred_at":"2026-12-25T10:00:00Z"}"#;
const CRDT_EMPTY: &str = r#"{"type":"crdt.delta_broadcast","batch":[],"origin_terminal_id":"tablet-a","occurred_at":"2026-12-25T10:00:00Z"}"#;

fn discovery_json(pos_id: &str) -> String {
    format!(
        r#"{{"restaurant_pos_id":"{pos_id}","devices":[],"version":"0.0.43","transports":["noise-psk-v2"]}}"#
    )
}

fn config(addr: String, psk: Option<&str>) -> LanClientConfig {
    LanClientConfig {
        server_addr: addr,
        psk: psk.map(str::to_string),
        noise_static_secret_hex: None,
        device_id: Some("tablet-a".into()),
        station_ids: vec!["grill".into()],
        want_queue: true,
        want_tables: true,
    }
}

async fn next_event(rx: &mut tokio::sync::broadcast::Receiver<LanEvent>) -> LanEvent {
    timeout(WAIT, rx.recv())
        .await
        .expect("timed out waiting for a client event")
        .expect("event channel closed")
}

async fn expect_no_event(rx: &mut tokio::sync::broadcast::Receiver<LanEvent>, window: Duration) {
    match timeout(window, rx.recv()).await {
        Err(_) => {}
        Ok(ev) => panic!("expected no event within {window:?}, got {ev:?}"),
    }
}

// ── Plain stub server ────────────────────────────────────────────────────

#[derive(Debug)]
enum Report {
    Accepted(usize),
    Line(usize, String),
}

enum Cmd {
    Write(String),
    WriteRaw(Vec<u8>),
    CloseConn,
}

struct PlainStub {
    addr: String,
    reports: mpsc::UnboundedReceiver<Report>,
    cmds: mpsc::UnboundedSender<Cmd>,
}

impl PlainStub {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
        let addr = listener.local_addr().expect("stub addr").to_string();
        let (report_tx, reports) = mpsc::unbounded_channel();
        let (cmds, mut cmd_rx) = mpsc::unbounded_channel::<Cmd>();
        tokio::spawn(async move {
            let mut accept_count = 0usize;
            let mut writer: Option<tokio::net::tcp::OwnedWriteHalf> = None;
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break };
                        accept_count += 1;
                        let n = accept_count;
                        let _ = report_tx.send(Report::Accepted(n));
                        let (read_half, write_half) = stream.into_split();
                        writer = Some(write_half);
                        let tx = report_tx.clone();
                        tokio::spawn(async move {
                            let mut reader = BufReader::new(read_half);
                            loop {
                                let mut line = String::default();
                                match reader.read_line(&mut line).await {
                                    Ok(0) | Err(_) => break,
                                    Ok(_) => {
                                        let _ = tx.send(Report::Line(n, line.trim_end().to_string()));
                                    }
                                }
                            }
                        });
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            Cmd::Write(line) => {
                                if let Some(w) = writer.as_mut() {
                                    let _ = w.write_all(format!("{line}\n").as_bytes()).await;
                                }
                            }
                            Cmd::WriteRaw(bytes) => {
                                if let Some(w) = writer.as_mut() {
                                    let _ = w.write_all(&bytes).await;
                                }
                            }
                            Cmd::CloseConn => {
                                if let Some(mut w) = writer.take() {
                                    let _ = w.shutdown().await;
                                }
                            }
                        }
                    }
                }
            }
        });
        Self {
            addr,
            reports,
            cmds,
        }
    }

    async fn expect_accept(&mut self, n: usize) {
        loop {
            match timeout(WAIT, self.reports.recv()).await {
                Ok(Some(Report::Accepted(got))) => {
                    assert_eq!(got, n, "unexpected accept count");
                    return;
                }
                Ok(Some(Report::Line(..))) => {}
                Ok(None) => panic!("stub report channel closed waiting for accept {n}"),
                Err(_) => panic!("timed out waiting for accept {n}"),
            }
        }
    }

    async fn expect_line(&mut self) -> String {
        loop {
            match timeout(WAIT, self.reports.recv()).await {
                Ok(Some(Report::Line(conn, line))) => {
                    assert!(conn >= 1);
                    return line;
                }
                Ok(Some(Report::Accepted(_))) => {}
                Ok(None) => panic!("stub report channel closed waiting for a line"),
                Err(_) => panic!("timed out waiting for a line from the client"),
            }
        }
    }

    fn write(&self, line: &str) {
        let _ = self.cmds.send(Cmd::Write(line.to_string()));
    }
}

// ── LanEvent::parse matrix ───────────────────────────────────────────────

#[test]
fn client_stub_parse_matrix_typed_and_malformed_fallback() {
    // Valid KDS variants demux to the typed event.
    match LanEvent::parse(KDS_BUMPED) {
        LanEvent::Kds(KdsSyncEvent::LineItemBumped(ev)) => {
            assert_eq!(ev.kds_order_id, "ord-1");
            assert_eq!(ev.to_status, "prepared");
        }
        other => panic!("expected Kds bumped, got {other:?}"),
    }
    let ready = r#"{"type":"kds.order_ready","kds_order_id":"ord-2","sale_id":"sale-2","stations":[],"occurred_at":"2026-12-25T10:01:00Z"}"#;
    assert!(matches!(
        LanEvent::parse(ready),
        LanEvent::Kds(KdsSyncEvent::OrderReady(_))
    ));
    let recalled = r#"{"type":"kds.order_recalled","kds_order_id":"ord-3","sale_id":"sale-3","recall_to":"preparing","occurred_at":"2026-12-25T10:02:00Z"}"#;
    assert!(matches!(
        LanEvent::parse(recalled),
        LanEvent::Kds(KdsSyncEvent::Recalled(_))
    ));
    let placed = r#"{"type":"kds.order_placed","kds_order_id":"ord-4","sale_id":"sale-4","occurred_at":"2026-12-25T10:03:00Z"}"#;
    assert!(matches!(
        LanEvent::parse(placed),
        LanEvent::Kds(KdsSyncEvent::OrderPlaced(_))
    ));

    // Valid CRDT delta demuxes typed; surrounding whitespace is trimmed.
    match LanEvent::parse(&format!("  {CRDT_EMPTY}\n")) {
        LanEvent::Crdt(CrdtSyncEvent::DeltaBroadcast(ev)) => {
            assert_eq!(ev.batch, [] as [foundation::offline::OfflineQueueItem; 0]);
            assert_eq!(ev.origin_terminal_id, "tablet-a");
        }
        other => panic!("expected Crdt delta, got {other:?}"),
    }

    // Malformed typed lines fall back to RawJson carrying the exact text —
    // never swallowed, never a panic.
    for malformed in [
        r#"{"type":"kds.line_item_bumped","kds_order_id":42}"#,
        r#"{"type":"kds.no_such_event","kds_order_id":"ord-1"}"#,
        r#"{"type":"kds.order_placed","kds_order_id":"ord-1""#,
        r#"{"type":"crdt.delta_broadcast","batch":"not-a-list"}"#,
        r#"{"type":"crdt.unknown","batch":[]}"#,
        r#"{"type":"table.status_changed","table":null}"#,
        "not json at all",
        PING,
    ] {
        match LanEvent::parse(malformed) {
            LanEvent::RawJson(s) => assert_eq!(s, malformed),
            other => panic!("expected RawJson fallback for {malformed}, got {other:?}"),
        }
    }

    // A space after the colon defeats the exact tag prefix: raw fallback.
    let spaced =
        r#"{"type": "kds.order_ready","kds_order_id":"o","sale_id":"s","occurred_at":"t"}"#;
    assert!(matches!(LanEvent::parse(spaced), LanEvent::RawJson(s) if s == spaced));

    // Empty / whitespace-only input parses to an empty RawJson (the read
    // loops filter it before parse; parse itself stays total).
    assert!(matches!(LanEvent::parse(""), LanEvent::RawJson(s) if s.is_empty()));
    assert!(matches!(LanEvent::parse("  \n"), LanEvent::RawJson(s) if s.is_empty()));
}

// ── Plain transport ──────────────────────────────────────────────────────

#[tokio::test]
async fn client_stub_plain_discovery_ping_empty_malformed_raw_kds_and_uplink() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));

    stub.expect_accept(1).await;
    let discover = stub.expect_line().await;
    let discover: serde_json::Value =
        serde_json::from_str(&discover).expect("discover line is JSON");
    assert_eq!(discover["op"], "discover");
    assert_eq!(discover["device_id"], "tablet-a");
    assert_eq!(discover["station_ids"][0], "grill");
    assert_eq!(discover["want_queue"], true);
    assert_eq!(discover["want_tables"], true);

    stub.write(&discovery_json("pos-1"));
    match next_event(&mut rx).await {
        LanEvent::Discovery(d) => assert_eq!(d.restaurant_pos_id, "pos-1"),
        other => panic!("expected Discovery, got {other:?}"),
    }

    // Ping and empty lines are skipped; malformed, raw and typed lines
    // arrive in order.
    stub.write(PING);
    stub.write("");
    stub.write("   ");
    stub.write("garbage{not-json");
    stub.write(r#"{"sale_id":"sale-9","total_minor":500}"#);
    stub.write(KDS_BUMPED);

    match next_event(&mut rx).await {
        LanEvent::RawJson(s) => assert_eq!(s, "garbage{not-json"),
        other => panic!("expected malformed RawJson (ping/empty skipped), got {other:?}"),
    }
    match next_event(&mut rx).await {
        LanEvent::RawJson(s) => assert!(s.contains("sale-9")),
        other => panic!("expected raw sale json, got {other:?}"),
    }
    assert!(matches!(
        next_event(&mut rx).await,
        LanEvent::Kds(KdsSyncEvent::LineItemBumped(_))
    ));

    // Uplink: try-send trims and newline-terminates; async send follows.
    handle
        .send(r#"  {"type":"kds.order_ready","kds_order_id":"ord-1"}  "#.into())
        .expect("uplink queued");
    let uplink = stub.expect_line().await;
    assert_eq!(
        uplink,
        r#"{"type":"kds.order_ready","kds_order_id":"ord-1"}"#
    );
    handle
        .send_async(r#"{"type":"crdt.delta_broadcast","batch":[]}"#.into())
        .await
        .expect("async uplink queued");
    assert!(stub.expect_line().await.contains("crdt.delta_broadcast"));

    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_event_first_line_is_delivered_not_swallowed() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));
    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;

    // The first line after discover is an event, not a discovery response.
    stub.write(KDS_BUMPED);
    assert!(matches!(
        next_event(&mut rx).await,
        LanEvent::Kds(KdsSyncEvent::LineItemBumped(_))
    ));
    stub.write(&discovery_json("pos-late"));
    // A discovery-shaped line in steady state is just raw JSON (only the
    // first line gets discovery treatment).
    match next_event(&mut rx).await {
        LanEvent::RawJson(s) => assert!(s.contains("pos-late")),
        other => panic!("expected steady-state discovery shape as RawJson, got {other:?}"),
    }
    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_ping_first_and_empty_first_are_skipped() {
    for first in [PING, "", "   "] {
        let mut stub = PlainStub::start().await;
        let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));
        stub.expect_accept(1).await;
        let _discover = stub.expect_line().await;
        stub.write(first);
        stub.write(r#"{"sale_id":"after-first"}"#);
        match next_event(&mut rx).await {
            LanEvent::RawJson(s) => assert!(s.contains("after-first"), "first={first:?}"),
            other => panic!("first={first:?}: expected raw sale, got {other:?}"),
        }
        handle.stop();
    }
}

#[tokio::test]
async fn client_stub_plain_malformed_first_line_delivered_raw() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));
    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;
    stub.write("{\"restaurant_pos_id\":");
    match next_event(&mut rx).await {
        LanEvent::RawJson(s) => assert_eq!(s, "{\"restaurant_pos_id\":"),
        other => panic!("expected malformed discovery as RawJson, got {other:?}"),
    }
    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_eof_reconnects_and_rediscovers() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));

    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;
    stub.write(&discovery_json("pos-1"));
    assert!(matches!(next_event(&mut rx).await, LanEvent::Discovery(_)));

    // Server drops the connection: the client must redial and re-discover.
    let _ = stub.cmds.send(Cmd::CloseConn);
    stub.expect_accept(2).await;
    let rediscover = stub.expect_line().await;
    assert!(rediscover.contains(r#""op":"discover""#), "{rediscover}");
    stub.write(&discovery_json("pos-2"));
    match next_event(&mut rx).await {
        LanEvent::Discovery(d) => assert_eq!(d.restaurant_pos_id, "pos-2"),
        other => panic!("expected second Discovery, got {other:?}"),
    }
    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_oversized_discovery_line_drops_and_reconnects() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));
    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;

    // 70 KiB with no newline, connection held open: a bounded reader drops
    // the connection and redials instead of buffering without limit.
    let _ = stub.cmds.send(Cmd::WriteRaw(vec![b'x'; 70 * 1024]));
    stub.expect_accept(2).await;
    expect_no_event(&mut rx, Duration::from_millis(200)).await;
    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_oversized_steady_line_drops_and_reconnects() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));
    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;
    stub.write(&discovery_json("pos-1"));
    assert!(matches!(next_event(&mut rx).await, LanEvent::Discovery(_)));

    let _ = stub.cmds.send(Cmd::WriteRaw(vec![b'y'; 70 * 1024]));
    stub.expect_accept(2).await;
    let rediscover = stub.expect_line().await;
    assert!(rediscover.contains(r#""op":"discover""#));
    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_established_drop_resets_backoff() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));

    // Three instant refusals grow the backoff (200/400/800 ms sleeps).
    for attempt in 1..=3 {
        stub.expect_accept(attempt).await;
        let _discover = stub.expect_line().await;
        let _ = stub.cmds.send(Cmd::CloseConn);
    }
    // Fourth connection establishes (discovery answered), then drops: the
    // next redial must be back at the initial ~200 ms, not ~1.6 s.
    stub.expect_accept(4).await;
    let _discover = stub.expect_line().await;
    stub.write(&discovery_json("pos-1"));
    assert!(matches!(next_event(&mut rx).await, LanEvent::Discovery(_)));
    let _ = stub.cmds.send(Cmd::CloseConn);
    match timeout(Duration::from_millis(900), async {
        stub.expect_accept(5).await
    })
    .await
    {
        Ok(()) => {}
        Err(_) => panic!("established drop did not reset backoff (no redial within 900ms)"),
    }
    handle.stop();
}

#[tokio::test]
async fn client_stub_plain_stop_while_connected_never_reconnects() {
    let mut stub = PlainStub::start().await;
    let (handle, mut rx) = start_lan_client(config(stub.addr.clone(), None));
    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;
    stub.write(&discovery_json("pos-1"));
    assert!(matches!(next_event(&mut rx).await, LanEvent::Discovery(_)));

    handle.clone().stop();
    let _ = stub.cmds.send(Cmd::CloseConn);
    // Well past the 200 ms initial backoff: no second accept may arrive.
    match timeout(Duration::from_millis(800), stub.reports.recv()).await {
        Err(_) => {}
        Ok(Some(Report::Accepted(n))) => panic!("reconnected after stop (accept {n})"),
        Ok(_) => {}
    }
}

#[tokio::test]
async fn client_stub_uplink_queue_is_bounded_before_discovery() {
    let mut stub = PlainStub::start().await;
    let (handle, _rx) = start_lan_client(config(stub.addr.clone(), None));
    stub.expect_accept(1).await;
    let _discover = stub.expect_line().await;
    // Discovery never answered, so nothing drains the uplink queue: the
    // bounded channel must refuse once full instead of growing forever.
    let mut queued = 0usize;
    loop {
        match handle.send(format!("msg-{queued}")) {
            Ok(()) => queued += 1,
            Err(e) => {
                assert!(
                    matches!(e, tokio::sync::mpsc::error::TrySendError::Full(_)),
                    "expected Full, got {e:?}"
                );
                break;
            }
        }
        assert!(queued <= 1024, "uplink queue accepted {queued} messages");
    }
    assert_eq!(queued, 256, "uplink channel capacity");
    handle.stop();
}

// ── Noise stub server ────────────────────────────────────────────────────

async fn read_frame(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn write_frame(stream: &mut TcpStream, payload: &[u8]) {
    stream
        .write_all(&(payload.len() as u32).to_be_bytes())
        .await
        .expect("write frame length");
    stream.write_all(payload).await.expect("write frame body");
}

/// Read the selector byte + handshake message 1 from a dialling client.
/// v2: the responder announces the public salt before message 1.
async fn read_selector_and_msg1(stream: &mut TcpStream) -> u8 {
    let mut selector = [0u8; 1];
    timeout(WAIT, stream.read_exact(&mut selector))
        .await
        .expect("selector read timed out")
        .expect("selector read failed");
    write_frame(stream, &[0x2a; 16]).await;
    let msg1 = timeout(WAIT, read_frame(stream))
        .await
        .expect("msg1 read timed out")
        .expect("msg1 read failed");
    assert!(!msg1.is_empty(), "handshake msg1 must not be empty");
    selector[0]
}

async fn noise_handshake(listener: &TcpListener, psk: &str) -> (TcpStream, snow::TransportState) {
    let (mut stream, _) = timeout(WAIT, listener.accept())
        .await
        .expect("accept timed out")
        .expect("accept failed");
    let mut selector = [0u8; 1];
    stream.read_exact(&mut selector).await.expect("selector");
    assert_eq!(selector[0], 0x02, "noise-psk-v2 selector byte");
    // Announce the public store salt, then derive like the real responder.
    let salt = [0x2a; 16];
    write_frame(&mut stream, &salt).await;
    let msg1 = read_frame(&mut stream).await.expect("msg1 frame");

    let params: snow::params::NoiseParams = "Noise_XXpsk3_25519_ChaChaPoly_SHA256"
        .parse()
        .expect("noise params");
    let argon_params = argon2::Params::new(19 * 1024, 2, 1, Some(32)).expect("argon params");
    let argon = argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon_params,
    );
    let mut psk_bytes = [0u8; 32];
    argon
        .hash_password_into(psk.as_bytes(), &salt, &mut psk_bytes)
        .expect("argon2id derive");
    let keypair = snow::Builder::new(params.clone())
        .generate_keypair()
        .expect("static keypair");
    let mut prologue = b"kasirmu-lan noise-psk-v2|".to_vec();
    prologue.extend_from_slice(&salt);
    let mut hs = snow::Builder::new(params)
        .local_private_key(&keypair.private)
        .expect("static key")
        .psk(3, &psk_bytes)
        .expect("psk")
        .prologue(&prologue)
        .expect("prologue")
        .build_responder()
        .expect("responder");
    let mut buf = vec![0u8; 65535];
    hs.read_message(&msg1, &mut buf).expect("read msg1");
    let n = hs.write_message(&[], &mut buf).expect("write msg2");
    write_frame(&mut stream, &buf[..n]).await;
    let msg3 = read_frame(&mut stream).await.expect("msg3 frame");
    hs.read_message(&msg3, &mut buf).expect("read msg3");
    let transport = hs.into_transport_mode().expect("transport mode");
    (stream, transport)
}

async fn noise_send(stream: &mut TcpStream, transport: &mut snow::TransportState, plain: &[u8]) {
    let mut out = vec![0u8; plain.len() + 32];
    let n = transport.write_message(plain, &mut out).expect("encrypt");
    write_frame(stream, &out[..n]).await;
}

async fn noise_recv(stream: &mut TcpStream, transport: &mut snow::TransportState) -> String {
    let frame = timeout(WAIT, read_frame(stream))
        .await
        .expect("frame read timed out")
        .expect("frame read failed");
    let mut pt = vec![0u8; frame.len()];
    let n = transport.read_message(&frame, &mut pt).expect("decrypt");
    String::from_utf8(pt[..n].to_vec()).expect("utf8 plaintext")
}

/// Accept two refused noise connections, applying `refuse` to each, and
/// assert the client redials (selector observed again) instead of hanging.
async fn noise_refusal_reconnects<F, Fut>(psk: Option<&str>, refuse: F)
where
    F: Fn(TcpStream) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
    let addr = listener.local_addr().expect("addr").to_string();
    let (handle, mut rx) = start_lan_client(config(addr, psk));

    for attempt in 1..=2 {
        let (mut stream, _) = timeout(WAIT, listener.accept())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for noise attempt {attempt}"))
            .expect("accept failed");
        let selector = read_selector_and_msg1(&mut stream).await;
        assert_eq!(selector, 0x02, "attempt {attempt}: noise selector byte");
        refuse(stream).await;
    }
    expect_no_event(&mut rx, Duration::from_millis(200)).await;
    handle.stop();
}

#[tokio::test]
async fn client_stub_noise_garbage_msg2_reconnects_not_hangs() {
    noise_refusal_reconnects(Some("shop-psk"), |mut stream| async move {
        write_frame(&mut stream, b"garbage-msg2!!").await;
    })
    .await;
}

#[tokio::test]
async fn client_stub_noise_oversized_msg2_header_reconnects_not_hangs() {
    noise_refusal_reconnects(Some("shop-psk"), |mut stream| async move {
        // Length header beyond the Noise frame cap, no body follows.
        let _ = stream.write_all(&70_000u32.to_be_bytes()).await;
        let _ = stream.flush().await;
    })
    .await;
}

#[tokio::test]
async fn client_stub_noise_close_after_msg1_reconnects_not_hangs() {
    noise_refusal_reconnects(Some("shop-psk"), |stream| async move {
        drop(stream);
    })
    .await;
}

#[tokio::test]
async fn client_stub_noise_empty_psk_still_selects_noise_transport() {
    // An empty-string PSK is still a PSK: the client must not silently
    // downgrade to cleartext.
    noise_refusal_reconnects(Some(""), |stream| async move {
        drop(stream);
    })
    .await;
}

#[tokio::test]
async fn client_stub_noise_refusal_backoff_grows_instead_of_fixed_200ms() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
    let addr = listener.local_addr().expect("addr").to_string();
    let (handle, _rx) = start_lan_client(config(addr, Some("shop-psk")));

    // Refuse every handshake instantly and count redials for ~1.6 s after
    // the first. Exponential backoff (200/400/800 ms) yields ~4 attempts;
    // resetting the backoff on bare TCP connect yields ~9.
    let mut attempts = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1600);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        match timeout(deadline - now, listener.accept()).await {
            Ok(Ok((mut stream, _))) => {
                attempts += 1;
                let _ = read_selector_and_msg1(&mut stream).await;
                drop(stream);
            }
            _ => break,
        }
    }
    handle.stop();
    assert!(
        (3..=5).contains(&attempts),
        "expected exponential-backoff attempt count 3..=5 in 1.6s, got {attempts}"
    );
}

#[tokio::test]
async fn client_stub_noise_malformed_discovery_delivered_raw_then_ping_empty_raw_kds_uplink() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
    let addr = listener.local_addr().expect("addr").to_string();
    let (handle, mut rx) = start_lan_client(config(addr, Some("shop-psk")));

    let (mut stream, mut transport) = noise_handshake(&listener, "shop-psk").await;
    let discover = noise_recv(&mut stream, &mut transport).await;
    assert!(discover.contains(r#""op":"discover""#), "{discover}");

    // A first frame that is not a discovery response is delivered as
    // the raw event it is, exactly like plain mode and like every
    // steady-state frame: swallowing it also ate a real broadcast or
    // replay event whenever the forwarder never answered discovery
    // (no payload configured), losing one event per (re)connect. The
    // connection stays up either way.
    noise_send(&mut stream, &mut transport, b"not a discovery response").await;
    noise_send(&mut stream, &mut transport, PING.as_bytes()).await;
    noise_send(&mut stream, &mut transport, b"").await;
    noise_send(&mut stream, &mut transport, br#"{"sale_id":"sale-7"}"#).await;
    noise_send(&mut stream, &mut transport, KDS_BUMPED.as_bytes()).await;

    match next_event(&mut rx).await {
        LanEvent::RawJson(s) => assert_eq!(s, "not a discovery response"),
        other => panic!("expected malformed first frame as RawJson, got {other:?}"),
    }
    match next_event(&mut rx).await {
        LanEvent::RawJson(s) => assert!(s.contains("sale-7"), "{s}"),
        other => panic!("expected raw sale after ping/empty, got {other:?}"),
    }
    assert!(matches!(
        next_event(&mut rx).await,
        LanEvent::Kds(KdsSyncEvent::LineItemBumped(_))
    ));

    handle
        .send(r#"{"type":"kds.order_ready","kds_order_id":"ord-1"}"#.into())
        .expect("noise uplink queued");
    let uplink = noise_recv(&mut stream, &mut transport).await;
    assert!(uplink.contains("kds.order_ready"), "{uplink}");
    handle.stop();
}

#[tokio::test]
async fn client_stub_noise_bad_ciphertext_frame_reconnects_and_rediscovers() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
    let addr = listener.local_addr().expect("addr").to_string();
    let (handle, mut rx) = start_lan_client(config(addr, Some("shop-psk")));

    let (mut stream, mut transport) = noise_handshake(&listener, "shop-psk").await;
    let _discover = noise_recv(&mut stream, &mut transport).await;
    noise_send(
        &mut stream,
        &mut transport,
        discovery_json("pos-1").as_bytes(),
    )
    .await;
    assert!(matches!(next_event(&mut rx).await, LanEvent::Discovery(_)));

    // A framed garbage ciphertext fails authentication: drop + redial.
    write_frame(&mut stream, b"not-valid-ciphertext-at-all").await;
    drop(stream);

    let (mut stream2, mut transport2) = noise_handshake(&listener, "shop-psk").await;
    let rediscover = noise_recv(&mut stream2, &mut transport2).await;
    assert!(rediscover.contains(r#""op":"discover""#));
    noise_send(
        &mut stream2,
        &mut transport2,
        discovery_json("pos-2").as_bytes(),
    )
    .await;
    match next_event(&mut rx).await {
        LanEvent::Discovery(d) => assert_eq!(d.restaurant_pos_id, "pos-2"),
        other => panic!("expected second Discovery, got {other:?}"),
    }
    handle.stop();
}

#[tokio::test]
async fn client_stub_noise_invalid_utf8_plaintext_reconnects() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
    let addr = listener.local_addr().expect("addr").to_string();
    let (handle, mut rx) = start_lan_client(config(addr, Some("shop-psk")));

    let (mut stream, mut transport) = noise_handshake(&listener, "shop-psk").await;
    let _discover = noise_recv(&mut stream, &mut transport).await;
    noise_send(
        &mut stream,
        &mut transport,
        discovery_json("pos-1").as_bytes(),
    )
    .await;
    assert!(matches!(next_event(&mut rx).await, LanEvent::Discovery(_)));

    noise_send(&mut stream, &mut transport, &[0xff, 0xfe, 0xfd]).await;
    drop(stream);

    // Redial proves the invalid-UTF8 frame dropped the connection.
    let (mut stream2, mut transport2) = noise_handshake(&listener, "shop-psk").await;
    let rediscover = noise_recv(&mut stream2, &mut transport2).await;
    assert!(rediscover.contains(r#""op":"discover""#));
    handle.stop();
}
