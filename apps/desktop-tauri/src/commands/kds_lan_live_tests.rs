//! Dual-terminal LIVE validation of the LAN KDS sync (todo-kds-agents-4).
//!
//! Unlike the crate's own unit tests, these run the real stack end to end:
//! a live `LanEventForwarder` on 127.0.0.1 with a PSK, two peers speaking
//! the real wire protocol (a `["grill"]` station terminal and an Expo
//! terminal with empty `station_ids`), events published on the *real*
//! kernel bus of an `AppState::for_test()` through the production
//! `publish_kds_sync` shim, and assertions made over the socket bytes each
//! peer actually reads.
//!
//! Proofs: (1) station-scoped live delivery, (2) offline-buffer replay on
//! reconnect of the same bound `device_id` — positive and
//! filter-respecting, (3) the reconnect snapshot served from
//! `AppState::kds_queue_cache` with byte-identity of the plain
//! (non-opting) discovery response. Peers speak noise-psk-v2 only: the
//! subscription and identity binding ride the encrypted discover frame
//! (G2 removed the legacy cleartext hello).
//!
//! Layer reached: bus + production publish seam. The command wrappers
//! above `publish_kds_sync` need a `tauri::State<AppState>` *and* a seeded
//! store DB + session + routing rows (owned by a live sibling session),
//! so they stay un-invoked — stamped in `todo-kds-agents-4.md`.
//!
//! One genuine `kasirmu-lan` defect was found here: the Phase-0 reader
//! over-read and swallowed a following discover line. FIXED in
//! `crates/kasirmu-lan` (13-09-26, one connection-level `BufReader`); the
//! pipelined-handshake test below is the active unpaced regression proof
//! on the noise transport (handshake message 3 + discover frame in one
//! segment).

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};

use crate::lan_server::{KdsDiscoverResponse, KdsQueueProvider, LanEventForwarder};

use super::*;

/// PSK the live forwarder is started with — every peer must complete the
/// noise-psk-v2 handshake with it (the PSK itself never crosses the wire).
const PSK: &str = "kds-live-test-psk";

/// Discovery payload shaped exactly like the lib.rs one (hand-built so the
/// byte-identity assertion has a fixed reference).
const PAYLOAD: &str = r#"{"restaurant_pos_id":"pos-live-1","devices":[],"version":"0.0.37-live","transports":["noise-psk-v2"]}"#;

/// Non-`kds.*` line broadcast after the last event: `should_deliver` has
/// "no opinion" about it, so every peer gets it — the end-of-stream mark.
const SENTINEL: &str = r#"{"sentinel":"kds-live-end"}"#;

/// The 5-second heartbeat line (skipped when collecting event lines).
const PING: &str = r#"{"type":"ping"}"#;

/// Bounded per-frame read timeout. Comfortably above the 5 s heartbeat —
/// no socket read in this file ever waits unbounded.
const LINE_TIMEOUT: Duration = Duration::from_secs(15);

// ── Wiring helpers ─────────────────────────────────────────────────────

/// Build the same queue provider lib.rs wires: a cheap `std` read lock on
/// `AppState::kds_queue_cache`, cloned verbatim from the setup block.
fn queue_provider_for(state: &AppState) -> KdsQueueProvider {
    let cache = state.kds_queue_cache.clone();
    Arc::new(move || {
        cache
            .read()
            .map(|snapshot| snapshot.clone())
            .unwrap_or_default()
    })
}

/// Register the forwarder's KDS handler on the real kernel bus of `state`,
/// exactly like the `kds.sync` subscriber in lib.rs setup does.
async fn wire_kds_handler(state: &AppState, hub: &LanEventForwarder) {
    let handle = hub.handle();
    let kernel = state.kernel.lock().await;
    let bus = kernel.event_bus();
    bus.subscribe("kds.sync", Box::new(handle.kds_sync_handler()));
}

/// Start a live `LanEventForwarder` (PSK + discovery payload + queue
/// provider) on a dynamically reserved loopback port and wait until its
/// accept loop answers connections. If the reserved port is stolen in the
/// drop→bind window, `run()` logs and returns; retry with a fresh one.
async fn spawn_live_forwarder(provider: KdsQueueProvider) -> (LanEventForwarder, SocketAddr) {
    for _attempt in 0..8u32 {
        let probe = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("no free loopback port for the probe bind");
        let port = probe.local_addr().expect("probe local_addr").port();
        drop(probe);
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("server addr");
        let (v2_cfg, _) = crate::lan_server::PskV2Config::generate(PSK).expect("v2 material");
        let fwd = LanEventForwarder::new(addr.to_string(), Some(PSK.to_string()))
            .with_psk_v2(v2_cfg)
            .with_require_psk(true)
            .with_discovery(PAYLOAD.to_string())
            .with_kds_queue(provider.clone());
        let hub = fwd.clone();
        tokio::spawn(fwd.run());
        // Poll until the listener actually accepts. Each probe connection
        // is dropped by the PSK Phase-0 (no noise selector byte) — harmless.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            if tokio::net::TcpStream::connect(addr).await.is_ok() {
                return (hub, addr);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    panic!("could not bring up a live LAN forwarder on a free loopback port");
}

/// Discover frame for a station-scoped peer: the subscription and the
/// identity binding (`device_id`) ride the encrypted discover frame —
/// the shape from the crate's own reference tests.
fn discover_station(stations: &[&str], device: &str) -> String {
    serde_json::json!({
        "op": "discover", "station_ids": stations, "device_id": device,
    })
    .to_string()
}

/// Discover frame with an explicit empty `station_ids` — the Expo shape.
fn discover_expo(device: &str) -> String {
    serde_json::json!({ "op": "discover", "station_ids": [], "device_id": device }).to_string()
}

/// Discover frame with no subscription fields at all: unscoped (sees
/// every station), but still identity-bound via `device_id`.
fn discover_unscoped(device: &str) -> String {
    serde_json::json!({ "op": "discover", "device_id": device }).to_string()
}

// ── noise-psk-v2 reference initiator (mirrors kasirmu-lan lib_tests) ──
//
// The desktop crate cannot reach kasirmu-lan's crate-private noise
// helpers, so the wire constants and key derivations are restated here;
// they must stay in sync with `crates/kasirmu-lan/src/noise.rs`
// (selector byte, salt announcement, Argon2id PSK, prologue). If they
// drift, every handshake below fails loudly.

/// noise-psk-v2 protocol selector byte (first byte on the stream).
const NOISE_MAGIC_BYTE: u8 = 0x02;
/// Noise handshake pattern for noise-psk-v2.
const NOISE_PATTERN: &str = "Noise_XXpsk3_25519_ChaChaPoly_SHA256";
/// Maximum frame (ciphertext) size — the Noise protocol hard cap.
const NOISE_MAX_FRAME: usize = 65535;

/// Write one length-prefixed frame (4-byte big-endian length + payload).
async fn write_frame(stream: &mut TcpStream, data: &[u8]) {
    stream
        .write_all(&(data.len() as u32).to_be_bytes())
        .await
        .expect("peer write frame length");
    stream.write_all(data).await.expect("peer write frame");
}

/// Read one length-prefixed frame under the per-line timeout. `None`
/// only on EOF; a timeout panics — no read in this file can hang.
async fn read_frame(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    match tokio::time::timeout(LINE_TIMEOUT, stream.read_exact(&mut len_buf)).await {
        Ok(Ok(_)) => {}
        Ok(Err(_)) => return None,
        Err(_) => panic!("peer frame read timed out after {LINE_TIMEOUT:?}"),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    assert!(len <= NOISE_MAX_FRAME, "frame too large: {len}");
    let mut buf = vec![0u8; len];
    stream
        .read_exact(&mut buf)
        .await
        .expect("peer read frame payload");
    Some(buf)
}

/// Initiator handshake up to message 2: selector byte, msg1 `-> e`,
/// msg2 `<- e ee s es`. Split out so the pipelined test can write
/// msg3 and its discover frame in a single segment.
async fn noise_begin(stream: &mut TcpStream) -> snow::HandshakeState {
    stream
        .write_all(&[NOISE_MAGIC_BYTE])
        .await
        .expect("peer write noise selector");
    // Responder announces the public store salt before message 1.
    let salt = read_frame(stream).await.expect("salt announcement");
    assert_eq!(salt.len(), 16, "salt announcement length");
    let params: snow::params::NoiseParams = NOISE_PATTERN.parse().expect("noise pattern");
    let argon_params = argon2::Params::new(19 * 1024, 2, 1, Some(32)).expect("argon params");
    let argon = argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon_params,
    );
    let mut psk_bytes = [0u8; 32];
    argon
        .hash_password_into(PSK.as_bytes(), &salt, &mut psk_bytes)
        .expect("argon2id derive");
    let keypair = snow::Builder::new(params.clone())
        .generate_keypair()
        .expect("noise static keypair");
    let mut prologue = b"kasirmu-lan noise-psk-v2|".to_vec();
    prologue.extend_from_slice(&salt);
    let mut hs = snow::Builder::new(params)
        .local_private_key(&keypair.private)
        .expect("noise static key")
        .psk(3, &psk_bytes)
        .expect("noise psk")
        .prologue(&prologue)
        .expect("noise prologue")
        .build_initiator()
        .expect("noise initiator");
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).expect("noise msg1");
    write_frame(stream, &buf[..n]).await;
    let msg2 = read_frame(stream).await.expect("noise msg2 before EOF");
    let mut pt = vec![0u8; msg2.len()];
    hs.read_message(&msg2, &mut pt).expect("noise msg2 decrypt");
    hs
}

/// Complete the initiator handshake (msg3 `-> s es psk3`, where the PSK
/// authenticates the peer) and switch to transport mode.
async fn noise_initiator(stream: &mut TcpStream) -> snow::TransportState {
    let mut hs = noise_begin(stream).await;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).expect("noise msg3");
    write_frame(stream, &buf[..n]).await;
    hs.into_transport_mode().expect("noise transport mode")
}

/// Send one JSON text as an encrypted transport frame.
async fn noise_send(stream: &mut TcpStream, transport: &mut snow::TransportState, text: &str) {
    let mut out = vec![0u8; text.len() + 32];
    let n = transport
        .write_message(text.as_bytes(), &mut out)
        .expect("peer encrypt frame");
    write_frame(stream, &out[..n]).await;
}

/// Receive and decrypt one transport frame. `None` only on EOF.
async fn noise_recv(
    stream: &mut TcpStream,
    transport: &mut snow::TransportState,
) -> Option<String> {
    let ct = read_frame(stream).await?;
    let mut pt = vec![0u8; ct.len()];
    let n = transport
        .read_message(&ct, &mut pt)
        .expect("peer decrypt frame");
    Some(
        std::str::from_utf8(&pt[..n])
            .expect("peer frame utf8")
            .to_string(),
    )
}

/// One connected noise-psk-v2 peer. Reads decrypt whole frames, so no
/// buffered bytes can be coalesce-dropped between reads.
struct LanPeer {
    /// Local (peer-side) socket port.
    local_port: u16,
    stream: TcpStream,
    transport: snow::TransportState,
    /// The discovery response read back during `connect` — the barrier
    /// proving the subscription/identity binding landed before any
    /// event is published, and the bytes the payload asserts check.
    discovery_response: String,
}

impl LanPeer {
    /// Connect, complete the noise handshake, send `discover` as the
    /// first transport frame and read the discovery response back.
    /// With `bind_port` Some, the peer socket is bound to that exact
    /// local port. Binds and connects retry briefly (an
    /// explicitly-bound port is free again after an RST, but the OS
    /// may take a few milliseconds to release it).
    //
    // The deprecated `set_linger` calls are deliberate: SO_LINGER with a
    // ZERO timeout does not block the thread on drop (the warning's
    // general case) — it aborts the connection with an RST, which is what
    // makes the server-side write-failure / offline-buffer path
    // observable deterministically in the reconnect proofs.
    #[allow(deprecated)]
    async fn connect(server: SocketAddr, discover: &str, bind_port: Option<u16>) -> LanPeer {
        let mut stream = Self::dial(server, bind_port).await;
        let local_port = stream.local_addr().expect("peer local_addr").port();
        let mut transport = noise_initiator(&mut stream).await;
        noise_send(&mut stream, &mut transport, discover).await;
        let discovery_response = noise_recv(&mut stream, &mut transport)
            .await
            .expect("discovery response frame before EOF");
        // Brief settle so the accept task has entered the stream loop.
        tokio::time::sleep(Duration::from_millis(150)).await;
        LanPeer {
            local_port,
            stream,
            transport,
            discovery_response,
        }
    }

    /// Like `connect`, but handshake message 3 and the discover frame
    /// go out in ONE write — the pipelined-segment regression shape.
    #[allow(deprecated)]
    async fn connect_pipelined(server: SocketAddr, discover: &str) -> LanPeer {
        let mut stream = Self::dial(server, None).await;
        let local_port = stream.local_addr().expect("peer local_addr").port();
        let mut hs = noise_begin(&mut stream).await;
        let mut buf = vec![0u8; NOISE_MAX_FRAME];
        let n = hs.write_message(&[], &mut buf).expect("noise msg3");
        let msg3 = buf[..n].to_vec();
        let mut transport = hs.into_transport_mode().expect("noise transport mode");
        let mut out = vec![0u8; discover.len() + 32];
        let dn = transport
            .write_message(discover.as_bytes(), &mut out)
            .expect("peer encrypt discover");
        // One segment: [len][msg3][len][discover frame].
        let mut burst = Vec::new();
        burst.extend_from_slice(&(msg3.len() as u32).to_be_bytes());
        burst.extend_from_slice(&msg3);
        burst.extend_from_slice(&(dn as u32).to_be_bytes());
        burst.extend_from_slice(&out[..dn]);
        stream.write_all(&burst).await.expect("peer write burst");
        let discovery_response = noise_recv(&mut stream, &mut transport)
            .await
            .expect("discovery response frame before EOF");
        LanPeer {
            local_port,
            stream,
            transport,
            discovery_response,
        }
    }

    /// Dial with the retry/linger behaviour both connect paths share.
    #[allow(deprecated)]
    async fn dial(server: SocketAddr, bind_port: Option<u16>) -> TcpStream {
        let local: SocketAddr = format!("127.0.0.1:{}", bind_port.unwrap_or(0))
            .parse()
            .expect("peer local addr");
        let mut last_err = String::from("no attempt");
        for _attempt in 0..20u32 {
            let Ok(sock) = TcpSocket::new_v4() else {
                last_err = "TcpSocket::new_v4 failed".to_string();
                continue;
            };
            // Best effort: lets an explicit rebind succeed even if the OS
            // still considers the just-reset tuple reserved.
            sock.set_reuseaddr(true).ok();
            // Linger-0 so the eventual close sends RST: the server-side
            // socket becomes permanently errored, making the write-failure
            // offline-buffer path deterministic instead of racing FIN.
            sock.set_linger(Some(Duration::ZERO)).ok();
            if let Err(e) = sock.bind(local) {
                last_err = format!("bind {local}: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
            match sock.connect(server).await {
                Ok(stream) => {
                    stream.set_linger(Some(Duration::ZERO)).ok();
                    return stream;
                }
                Err(e) => {
                    last_err = format!("connect to {server}: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
        panic!(
            "peer could not reach {server} from {}: {last_err}",
            bind_port.map_or("any port".to_string(), |p| p.to_string()),
        );
    }

    /// Read one decrypted event line. `None` only on EOF; a timeout
    /// panics — no read in this file can hang the suite.
    async fn read_line(&mut self) -> Option<String> {
        noise_recv(&mut self.stream, &mut self.transport).await
    }

    /// Collect event lines (heartbeat skipped) until the sentinel.
    async fn read_until_sentinel(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let line = self
                .read_line()
                .await
                .expect("peer stream closed before the sentinel line");
            if line == SENTINEL {
                return out;
            }
            if line == PING {
                continue;
            }
            out.push(line);
        }
    }
}

/// Wait (bounded) for the forwarder's offline buffer to hold `want` lines.
async fn wait_buffered(hub: &LanEventForwarder, want: usize) -> bool {
    for _ in 0..60 {
        if hub.buffered_count().await == want {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    hub.buffered_count().await == want
}

// ── Event / ticket constructors ───────────────────────────────────────

fn stamp() -> String {
    "2026-09-13T08:00:00Z".to_string()
}

fn scoped(stations: &[&str]) -> Vec<String> {
    stations.iter().map(|s| s.to_string()).collect()
}

fn placed(stations: &[&str], id: &str) -> KdsSyncEvent {
    KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
        kds_order_id: id.to_string(),
        sale_id: format!("sale-{id}"),
        store_id: None,
        stations: scoped(stations),
        display_number: Some(7),
        table_number: Some("T7".to_string()),
        ticket_prefix: "#".to_string(),
        items: vec![],
        notes: String::default(),
        priority: false,
        occurred_at: stamp(),
    })
}

fn bumped(stations: &[&str], id: &str) -> KdsSyncEvent {
    KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
        kds_order_id: id.to_string(),
        sale_id: format!("sale-{id}"),
        line_item_id: format!("line-{id}"),
        stations: scoped(stations),
        to_status: "ready".to_string(),
        bumped_by: Some("term-live".to_string()),
        occurred_at: stamp(),
    })
}

fn ready(stations: &[&str], id: &str) -> KdsSyncEvent {
    KdsSyncEvent::OrderReady(KdsOrderReady {
        kds_order_id: id.to_string(),
        sale_id: format!("sale-{id}"),
        stations: scoped(stations),
        display_number: Some(7),
        ready_at: Some(stamp()),
        bumped_by: Some("term-live".to_string()),
        occurred_at: stamp(),
    })
}

fn recalled(stations: &[&str], id: &str) -> KdsSyncEvent {
    KdsSyncEvent::Recalled(KdsOrderRecalled {
        kds_order_id: id.to_string(),
        sale_id: format!("sale-{id}"),
        line_item_id: None,
        stations: scoped(stations),
        recall_to: "preparing".to_string(),
        reason: Some("forgot the steak".to_string()),
        occurred_at: stamp(),
    })
}

fn snapshot_order(id: &str) -> KdsOrder {
    KdsOrder {
        id: id.to_string(),
        sale_id: format!("sale-{id}"),
        store_id: None,
        target_instance_id: None,
        status: "preparing".to_string(),
        items_summary: format!("{id} summary"),
        item_count: 2,
        display_number: Some(9),
        ticket_prefix: String::default(),
        received_at: stamp(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 300,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

// ── Proof 1+2: live forwarder, dual terminals, filtered delivery ──────
//
// Phase 4.0 note: events are published through `publish_kds_sync` — the
// private *production* publish site in this very module, the exact
// function every kitchen-transition command shim calls after its bridge
// commit — against the real `AppState::for_test()` kernel bus. The public
// command wrappers themselves cannot run here: beyond a constructible
// `tauri::State` they need a seeded store DB, a live session token, real
// KDS rows and `kds_routing` config (a file owned by a live sibling
// session) before a single publish happens. The bus seam above is the
// deepest layer the fence can honestly reach.

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kds_lan_live_dual_terminal_filtered_broadcast() {
    let state = AppState::for_test();
    let (hub, addr) = spawn_live_forwarder(queue_provider_for(&state)).await;
    wire_kds_handler(&state, &hub).await;

    // Peer A: station terminal subscribed to "grill". Peer B: Expo.
    let mut grill =
        LanPeer::connect(addr, &discover_station(&["grill"], "kds-grill-1"), None).await;
    let mut expo = LanPeer::connect(addr, &discover_expo("expo-1"), None).await;
    // Both plain (non-opting) discovers return the configured payload.
    assert_eq!(
        grill.discovery_response, PAYLOAD,
        "discover response must be the configured payload"
    );
    assert_eq!(expo.discovery_response, PAYLOAD);

    // All four typed transitions, published on the real bus.
    publish_kds_sync(&state, placed(&["grill"], "t-grill")).await;
    publish_kds_sync(&state, bumped(&["fry"], "t-fry")).await;
    publish_kds_sync(&state, ready(&[], "t-bcast")).await;
    publish_kds_sync(&state, recalled(&["grill", "fry"], "t-both")).await;
    hub.broadcast(SENTINEL.to_string());

    let grill_lines = grill.read_until_sentinel().await;
    let expo_lines = expo.read_until_sentinel().await;
    let grill_all = grill_lines.join("\n");
    let expo_all = expo_lines.join("\n");

    // Station A: only its own station's tickets + empty-stations broadcast.
    assert_eq!(grill_lines.len(), 3, "grill stream: {grill_all}");
    assert!(grill_all.contains("t-grill"), "grill must see its ticket");
    assert!(grill_all.contains("kds.order_placed"));
    assert!(grill_all.contains("t-bcast"), "grill must see broadcasts");
    assert!(grill_all.contains("kds.order_ready"));
    assert!(
        grill_all.contains("t-both"),
        "grill must see multi-station events naming it"
    );
    assert!(grill_all.contains("kds.order_recalled"));
    assert!(
        !grill_all.contains("t-fry") && !grill_all.contains("kds.line_item_bumped"),
        "grill must NOT see the fry-only event: {grill_all}"
    );

    // Expo (empty station_ids): every event, all four tags on the wire.
    assert_eq!(expo_lines.len(), 4, "expo stream: {expo_all}");
    for (id, tag) in [
        ("t-grill", "kds.order_placed"),
        ("t-fry", "kds.line_item_bumped"),
        ("t-bcast", "kds.order_ready"),
        ("t-both", "kds.order_recalled"),
    ] {
        assert!(expo_all.contains(id), "expo must see {id}: {expo_all}");
        assert!(expo_all.contains(tag), "expo must see tag {tag}");
    }
}

// ── Proof 3a: offline buffer replays to the reconnecting peer ─────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kds_lan_live_offline_buffer_replays_station_event_on_reconnect() {
    let state = AppState::for_test();
    let (hub, addr) = spawn_live_forwarder(queue_provider_for(&state)).await;
    wire_kds_handler(&state, &hub).await;

    let a1 = LanPeer::connect(addr, &discover_station(&["grill"], "kds-grill-1"), None).await;
    assert_eq!(a1.discovery_response, PAYLOAD);
    let peer_port = a1.local_port;
    // Simulated kitchen-tablet disconnect: the linger-0 close sends an RST,
    // so the server-side socket is permanently errored within milliseconds.
    drop(a1);
    tokio::time::sleep(Duration::from_millis(250)).await;

    // The first bus event now hits the server's write-failure path and is
    // buffered under the peer address. If (pathologically) the write was
    // still accepted before the abort was processed, the second event is
    // guaranteed to see the failed write — track which one got buffered.
    publish_kds_sync(&state, placed(&["grill"], "t-rp-1")).await;
    let mut replayed_id = "t-rp-1";
    if !wait_buffered(&hub, 1).await {
        publish_kds_sync(&state, placed(&["grill"], "t-rp-2")).await;
        assert!(
            wait_buffered(&hub, 1).await,
            "offline buffer never filled after RST + two published events \
             (disconnect was never observed on the server side)",
        );
        replayed_id = "t-rp-2";
    }

    // Reconnect the same bound device from the SAME local port.
    let mut a2 = LanPeer::connect(
        addr,
        &discover_station(&["grill"], "kds-grill-1"),
        Some(peer_port),
    )
    .await;
    assert_eq!(a2.discovery_response, PAYLOAD);
    // A live event + sentinel fired after reconnect: the replayed buffer
    // must arrive first (the Phase-2 flush precedes Phase-3 streaming).
    publish_kds_sync(&state, placed(&["grill"], "t-live-1")).await;
    hub.broadcast(SENTINEL.to_string());

    let lines = a2.read_until_sentinel().await;
    assert_eq!(lines.len(), 2, "reconnect stream: {lines:?}");
    assert!(
        lines[0].contains(replayed_id),
        "first line after reconnect must be the buffered event {replayed_id}, got {:?}",
        lines[0],
    );
    assert!(
        lines[1].contains("t-live-1"),
        "second line must be the live event, got {:?}",
        lines[1],
    );
    assert_eq!(
        hub.buffered_count().await,
        0,
        "the reconnecting accept must drain the peer buffer",
    );
}

// ── Proof 3b: buffered replay respects the station filter ─────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kds_lan_live_offline_buffer_replay_respects_station_filter() {
    let state = AppState::for_test();
    let (hub, addr) = spawn_live_forwarder(queue_provider_for(&state)).await;
    wire_kds_handler(&state, &hub).await;

    // An unscoped (no station_ids) peer disconnects at a known address
    // after one fry-scoped event fails to write to it and gets buffered
    // under its bound device_id.
    let l1 = LanPeer::connect(addr, &discover_unscoped("kds-reconnect-1"), None).await;
    assert_eq!(l1.discovery_response, PAYLOAD);
    let peer_port = l1.local_port;
    drop(l1);
    tokio::time::sleep(Duration::from_millis(250)).await;
    publish_kds_sync(&state, bumped(&["fry"], "t-fry-buf")).await;
    if !wait_buffered(&hub, 1).await {
        publish_kds_sync(&state, bumped(&["fry"], "t-fry-buf-2")).await;
        assert!(
            wait_buffered(&hub, 1).await,
            "offline buffer never filled for the disconnected unscoped peer",
        );
    }

    // Reconnect the same bound device from the same address, but now as
    // a GRILL subscriber: the buffered fry lines are outside its scope
    // and must be dropped, not replayed. The sentinel proves the stream
    // finished with nothing in between.
    let mut g2 = LanPeer::connect(
        addr,
        &discover_station(&["grill"], "kds-reconnect-1"),
        Some(peer_port),
    )
    .await;
    assert_eq!(g2.discovery_response, PAYLOAD);
    hub.broadcast(SENTINEL.to_string());

    let lines = g2.read_until_sentinel().await;
    assert!(
        lines.is_empty(),
        "a foreign-station buffered line must not be replayed: {lines:?}",
    );
    assert_eq!(hub.buffered_count().await, 0);
}

// ── Proof 4: reconnect snapshot from AppState::kds_queue_cache ────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kds_lan_live_reconnect_snapshot_serves_seeded_queue_cache() {
    let state = AppState::for_test();

    // Seed the app-owned queue cache (brief std write lock, exactly as
    // refresh_kds_queue_cache does) with two tickets.
    {
        let mut guard = state
            .kds_queue_cache
            .write()
            .expect("kds_queue_cache write lock");
        *guard = KdsQueueSnapshot {
            generated_at: "2026-09-13T09:00:00Z".to_string(),
            tickets: vec![
                KdsQueueTicket {
                    order: snapshot_order("snap-1"),
                    line_items: vec![],
                    stations: vec!["grill".to_string()],
                },
                KdsQueueTicket {
                    order: snapshot_order("snap-2"),
                    line_items: vec![],
                    stations: vec!["fry".to_string(), "expo".to_string()],
                },
            ],
        };
    }

    let (_hub, addr) = spawn_live_forwarder(queue_provider_for(&state)).await;

    // Opting peer: want_queue=true injects the live snapshot under
    // active_queue while preserving every base field of the payload.
    let boot = LanPeer::connect(
        addr,
        &serde_json::json!({
            "op": "discover", "want_queue": true,
            "station_ids": ["grill"], "device_id": "kds-boot-1",
        })
        .to_string(),
        None,
    )
    .await;
    let resp = boot.discovery_response.clone();
    assert!(
        resp.contains(r#""active_queue""#),
        "want_queue response must carry the active_queue key: {resp}"
    );
    let parsed: KdsDiscoverResponse = serde_json::from_str(&resp)
        .expect("want_queue discovery response parses as KdsDiscoverResponse");
    assert_eq!(parsed.restaurant_pos_id, "pos-live-1");
    assert_eq!(parsed.version, "0.0.37-live");
    assert_eq!(parsed.transports, vec!["noise-psk-v2".to_string()]);
    let queue = parsed
        .active_queue
        .expect("want_queue must receive the snapshot");
    assert_eq!(queue.generated_at, "2026-09-13T09:00:00Z");
    // LAN-RECONNECT-SNAPSHOT-IGNORES-SCOPE-01 (fixed e0ef0fab0): the snapshot is
    // filtered to what the peer may see. This peer declared only `grill`, so the
    // fry/expo ticket must be ABSENT — serving both tickets here was the defect
    // this test used to pin.
    let ids: Vec<String> = queue.tickets.iter().map(|t| t.order.id.clone()).collect();
    assert_eq!(
        ids,
        vec!["snap-1".to_string()],
        "a grill-scoped peer must not receive the fry/expo ticket"
    );
    assert_eq!(queue.tickets[0].stations, vec!["grill".to_string()]);

    // Non-opting peer on the same live server: byte-identical payload
    // even with a provider configured and the cache seeded.
    let plain = LanPeer::connect(addr, &discover_unscoped("kds-plain-1"), None).await;
    let resp = plain.discovery_response.clone();
    assert_eq!(
        resp, PAYLOAD,
        "a non-opting discovery response must be byte-identical"
    );
    assert!(!resp.contains("active_queue"));
}

// ── Regression proof: Phase-0 over-read (bug found here, fixed 355d651a5f) ──

/// **kasirmu-lan regression test (active):** `handle_peer`'s Phase-0
/// used to read through a *transient* `BufReader` that was dropped at
/// the end of the read, discarding bytes buffered past the first
/// message — so a KDS tablet that wrote its handshake tail and
/// discover back to back (or, as here, in one segment) had the
/// discover silently swallowed: no discovery response, no
/// `active_queue`, a 5 s Phase-1 stall.
///
/// FIXED in `crates/kasirmu-lan/src/lib.rs` (13-09-26): one
/// connection-level `BufReader` now serves every read from the first
/// byte through the phase-1 discovery request, so the buffered
/// discover frame survives the phase handoff. On noise-psk-v2 the
/// pipelined shape is handshake message 3 + the encrypted discover
/// frame in a single write; this is the active unpaced proof.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kds_lan_live_discovery_answered_when_pipelined_with_handshake() {
    let state = AppState::for_test();
    let (_hub, addr) = spawn_live_forwarder(queue_provider_for(&state)).await;

    // Burst client: msg3 + discover frame in ONE segment. No pacing.
    let discover = serde_json::json!({
        "op": "discover", "want_queue": true,
        "station_ids": ["grill"], "device_id": "kds-bugdemo",
    })
    .to_string();
    let p = LanPeer::connect_pipelined(addr, &discover).await;

    // The server must answer the pipelined discover (with the queued
    // snapshot) as the first frame back — not drop it to the over-read
    // and answer only with the ~5 s heartbeat.
    assert!(
        p.discovery_response.contains("restaurant_pos_id"),
        "discover pipelined with the handshake must be answered; \
         first server frame was {:?} instead \
         (kasirmu-lan handle_peer Phase-0 BufReader over-read)",
        p.discovery_response,
    );
    assert!(
        p.discovery_response.contains(r#""active_queue""#),
        "pipelined want_queue discover must receive the snapshot: {}",
        p.discovery_response,
    );
}
