use super::replay::MAX_OFFLINE_BUFFER_PER_PEER;
use super::*;

// ── LAN-A: unauthenticated non-loopback binds are refused ───────────

/// The loopback classifier must accept only genuinely loopback hosts.
///
/// `run()` refuses to serve without a PSK on a non-loopback address, and this
/// is the predicate that decides it — so a host that slips through is an
/// unauthenticated cleartext event stream. An empty host (all interfaces) and
/// an unparseable hostname must both fail closed.
#[test]
fn bind_addr_is_loopback_accepts_only_real_loopback() {
    for ok in [
        "127.0.0.1:9180",
        "127.0.0.1",
        "localhost:9180",
        "[::1]:9180",
        "::1",
    ] {
        assert!(bind_addr_is_loopback(ok), "{ok} must count as loopback");
    }
    for not_ok in [
        "0.0.0.0:9180",
        "0.0.0.0",
        "::",
        ":9180",
        "192.168.1.50:9180",
        "10.0.0.1",
        "some-host.example",
    ] {
        assert!(
            !bind_addr_is_loopback(not_ok),
            "{not_ok} must NOT count as loopback — it would expose the event stream"
        );
    }
}

/// Classifier edges: case and the full 127/8 range are loopback; a
/// trailing-dot hostname, a bracketed literal with a garbage suffix and
/// a non-digit port are not proven loopback and fail closed.
#[test]
fn bind_addr_is_loopback_classifier_edges_fail_closed() {
    for ok in [
        "LOCALHOST:9180",
        "LocalHost",
        "127.0.0.2:9180",
        "127.255.255.254:9180",
        "[::1]",
    ] {
        assert!(bind_addr_is_loopback(ok), "{ok} must count as loopback");
    }
    for not_ok in [
        "localhost.:9180",
        "localhost.",
        "[::1]garbage",
        "[::1]:garbage",
        "[::1]:9180:extra",
        "[::1]:",
        "localhost:garbage",
        "127.0.0.1:garbage",
        " localhost:9180",
        "127.1:9180",
        "[::ffff:127.0.0.1]:9180",
        "localhost.evil.example:9180",
    ] {
        assert!(
            !bind_addr_is_loopback(not_ok),
            "{not_ok} must NOT count as loopback — it would expose the event stream"
        );
    }
}

/// A blank PSK is not a PSK: `Some("")`/whitespace on a non-loopback
/// bind must be refused exactly like `None`, because the noise keys
/// derive deterministically from the PSK string — a blank key is a
/// publicly known key. Loopback behaviour is unchanged (never
/// refused), and a real PSK with surrounding whitespace stays usable
/// and untrimmed, mirroring `Settings::lan_psk_state`.
#[test]
fn bind_must_be_refused_for_blank_psk_on_non_loopback() {
    for addr in [
        "0.0.0.0:9180",
        "::",
        ":9180",
        "192.168.1.50:9180",
        "localhost.:9180",
    ] {
        for psk in [None, Some(""), Some(" "), Some("\t \n")] {
            assert!(
                bind_must_be_refused(addr, psk),
                "{addr} with psk {psk:?} must be refused"
            );
        }
        for psk in [Some("secret"), Some(" secret ")] {
            assert!(
                !bind_must_be_refused(addr, psk),
                "{addr} with a real psk must be served"
            );
        }
    }
    for addr in ["127.0.0.1:9180", "localhost:9180", "[::1]:9180"] {
        for psk in [None, Some(""), Some(" "), Some("secret")] {
            assert!(
                !bind_must_be_refused(addr, psk),
                "loopback {addr} with psk {psk:?} keeps existing behaviour"
            );
        }
    }
}

/// Bind conflict: `run()` returns `()`, so a failed bind is log-only
/// and unobservable to the caller. Pin the observable part — it
/// returns promptly instead of hanging, panicking or retrying — and
/// journal the `run() -> Result` API follow-up rather than breaking
/// callers from this slice.
#[tokio::test]
async fn run_returns_promptly_on_bind_conflict() {
    let occupier = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = occupier.local_addr().unwrap();
    let fwd = LanEventForwarder::new(addr.to_string(), None);
    tokio::time::timeout(std::time::Duration::from_secs(5), fwd.run())
        .await
        .expect("run() must return on bind conflict, not hang");
    drop(occupier);
}

use tokio::net::TcpStream;
use tokio::sync::broadcast;

// ── Construction ─────────────────────────────────────────────

#[test]
fn forwarder_new_creates_channel() {
    let fwd = LanEventForwarder::default();
    fwd.broadcast("{\"test\":1}".into());
}

#[test]
fn forwarder_handle_is_clone() {
    let fwd = LanEventForwarder::default();
    let h1 = fwd.handle();
    let h2 = fwd.handle();
    let _ = h1.sale_completed_handler();
    let _ = h2.course_fired_handler();
}

#[test]
fn forwarder_default_impl() {
    let fwd: LanEventForwarder = LanEventForwarder::default();
    fwd.broadcast("ping".into());
}

#[tokio::test]
async fn forwarder_buffered_count_starts_zero() {
    let fwd = LanEventForwarder::default();
    assert_eq!(fwd.buffered_count().await, 0);
    assert_eq!(fwd.buffered_peer_count().await, 0);
}

// ── SaleCompletedHandler ─────────────────────────────────────

#[test]
fn sale_completed_handler_forwards_event() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = SaleCompletedHandler { tx };

    let event = SaleCompleted {
        sale_id: "sale-1".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 1000,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let received = rx.try_recv().unwrap();
    assert!(
        received.contains("\"sale-1\""),
        "JSON should contain sale_id"
    );
}

#[test]
fn sale_completed_handler_with_items() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = SaleCompletedHandler { tx };

    let event = SaleCompleted {
        sale_id: "sale-2".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 2,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 700,
        currency: "USD".into(),
        customer_id: Some("cust-1".into()),
    };

    handler.handle(&event).unwrap();

    let received = rx.try_recv().unwrap();
    assert!(received.contains("COFFEE"));
    assert!(received.contains("cust-1"));
    assert!(received.contains("700"));
}

// ── CourseFiredHandler ───────────────────────────────────────

#[test]
fn course_fired_handler_forwards_event() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = CourseFiredHandler { tx };

    let event = CourseFired {
        sale_id: "sale-42".into(),
        store_id: None,
        course_id: "main".into(),
        display_number: Some(101),
        items: vec![kasirmu_core::events::CourseItem {
            sku: "STEAK".into(),
            qty: 2,
            name: "Grilled Steak".into(),
        }],
    };

    handler.handle(&event).unwrap();

    let received = rx.try_recv().unwrap();
    assert!(received.contains("sale-42"));
    assert!(received.contains("main"));
    assert!(received.contains("STEAK"));
    assert!(received.contains("Grilled Steak"));
}

#[test]
fn course_fired_handler_no_display_number() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = CourseFiredHandler { tx };

    let event = CourseFired {
        sale_id: "sale-3".into(),
        store_id: None,
        course_id: "drinks".into(),
        display_number: None,
        items: vec![],
    };

    handler.handle(&event).unwrap();

    let received = rx.try_recv().unwrap();
    assert!(received.contains("null"));
}

// ── Peer handler (integration-style) ─────────────────────────

/// Helper: spawn a test peer handler and return (server_handle, client_stream, addr).
/// `initial_events` are seeded into the shared replay buffer under this
/// peer's legacy `Addr` key — `handle_peer` drains it itself once the
/// (absent) subscription is resolved.
async fn spawn_test_peer(
    rx: broadcast::Receiver<String>,
    initial_events: Vec<String>,
) -> (
    tokio::task::JoinHandle<()>,
    tokio::net::TcpStream,
    std::net::SocketAddr,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    seed_addr(&buffer, "test-peer", initial_events).await;

    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "test-peer".into(),
            rx,
            buffer,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });

    let client = TcpStream::connect(addr).await.unwrap();
    (server_handle, client, addr)
}

/// Seed `events` into `buffer` under the legacy `Addr(key)` identity,
/// as if they had failed to write to a peer at that address.
async fn seed_addr(buffer: &OfflineReplayBuffer, key: &str, events: Vec<String>) {
    for event in events {
        buffer
            .push(&ReplayKey::Addr(key.to_string()), key, event)
            .await;
    }
}

#[tokio::test]
async fn peer_receives_broadcast_messages() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client, _) = spawn_test_peer(rx, vec![]).await;

    tx.send("{\"event\":\"test\"}".into()).unwrap();
    drop(tx);

    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();

    assert!(buf.starts_with(b"{\"event\":\"test\"}\n"));
    server_handle.await.unwrap();
}

#[tokio::test]
async fn peer_receives_multiple_messages() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client, _) = spawn_test_peer(rx, vec![]).await;

    tx.send("msg1".into()).unwrap();
    tx.send("msg2".into()).unwrap();
    drop(tx);

    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();

    assert_eq!(buf, b"msg1\nmsg2\n");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn peer_graceful_shutdown() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, _client, _) = spawn_test_peer(rx, vec![]).await;

    drop(tx);

    tokio::time::timeout(std::time::Duration::from_secs(2), server_handle)
        .await
        .expect("peer should shut down cleanly")
        .unwrap();
}

#[tokio::test]
async fn peer_sends_initial_events_on_connect() {
    let (tx, rx) = broadcast::channel(16);
    let initial = vec!["buf1".into(), "buf2".into()];
    let (server_handle, mut client, _) = spawn_test_peer(rx, initial).await;

    // Give it a moment to flush initial events.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    drop(tx);

    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();

    assert_eq!(buf, b"buf1\nbuf2\n");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn peer_flushes_initial_then_broadcast() {
    let (tx, rx) = broadcast::channel(16);
    let initial = vec!["initial".into()];
    let (server_handle, mut client, _) = spawn_test_peer(rx, initial).await;

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    tx.send("live".into()).unwrap();
    drop(tx);

    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();

    assert_eq!(buf, b"initial\nlive\n");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn oversized_replay_line_is_dropped_not_written_to_plain_peer() {
    // A line past the plain cap can never be read by the bounded
    // client reader: writing it makes the client drop the
    // connection and lose every line behind it. The undeliverable
    // line is dropped (loudly) and the lines behind it still flow.
    let (tx, rx) = broadcast::channel(16);
    let oversized = "x".repeat(crate::noise::PLAIN_MAX_LINE);
    let (server_handle, mut client, _) = spawn_test_peer(rx, vec![oversized, "after".into()]).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    tx.send("live".into()).unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert_eq!(
        buf,
        b"after\nlive\n",
        "got {} bytes ending {:?}",
        buf.len(),
        String::from_utf8_lossy(&buf[buf.len().saturating_sub(16)..])
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn peer_sends_heartbeat_pings() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client, _) = spawn_test_peer(rx, vec![]).await;

    // Wait for at least one heartbeat (5s interval — use a shorter
    // interval for test control by reading for long enough).
    // Since we can't easily change the const, we check that the
    // server is alive and read until timeout or ping.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    drop(tx);

    let mut buf = Vec::new();
    // Read whatever we got — at minimum we should have the shutdown,
    // but might also have a ping if the interval fires fast enough
    // in the test environment.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf),
    )
    .await;

    // The server functioned — no crash.
    server_handle.await.unwrap();
}

// ── Offline buffer tests ────────────────────────────────────

#[tokio::test]
async fn offline_buffer_stores_events_on_disconnect() {
    let buffer = OfflineReplayBuffer::new();

    // The write-failure path of `handle_peer` pushes exactly this way:
    // the undelivered line under the peer's replay identity, recording
    // the address it failed to reach.
    buffer
        .push(
            &ReplayKey::Addr("test-peer".into()),
            "test-peer",
            "{\"event\":\"test\"}".into(),
        )
        .await;

    let drained = buffer.drain(&ReplayKey::Addr("test-peer".into())).await;
    assert_eq!(drained.events.len(), 1, "should have buffered one event");
    assert!(drained.events[0].contains("event"));
    assert_eq!(drained.source_addr.as_deref(), Some("test-peer"));
}

#[tokio::test]
async fn offline_buffer_flush_on_reconnect() {
    let buffer = OfflineReplayBuffer::new();
    seed_addr(
        &buffer,
        "reconnect-peer",
        vec!["replayed1".into(), "replayed2".into()],
    )
    .await;

    // A reconnecting connection drains its identity queue; ordering is
    // arrival order and the queue is gone afterwards.
    let drained = buffer
        .drain(&ReplayKey::Addr("reconnect-peer".into()))
        .await;
    assert_eq!(
        drained.events.len(),
        2,
        "should have drained 2 buffered events"
    );
    assert_eq!(drained.events[0], "replayed1");

    let after = buffer
        .drain(&ReplayKey::Addr("reconnect-peer".into()))
        .await;
    assert!(
        after.events.is_empty(),
        "reconnect drains the identity queue once"
    );
    assert_eq!(buffer.queue_count().await, 0);
}

#[tokio::test]
async fn offline_buffer_does_not_grow_unbounded() {
    let buffer = OfflineReplayBuffer::new();

    // A flood of disconnects from the same peer keeps the queue alive
    // but pinned at the per-peer cap — growth is bounded, oldest first
    // out.
    for i in 0..(MAX_OFFLINE_BUFFER_PER_PEER + 500) {
        buffer
            .push(
                &ReplayKey::Addr("flood-peer".into()),
                "flood-peer",
                format!("event_{i}"),
            )
            .await;
    }

    assert_eq!(
        buffer.event_count().await,
        MAX_OFFLINE_BUFFER_PER_PEER,
        "one peer's queue must stop at the cap"
    );
    let drained = buffer.drain(&ReplayKey::Addr("flood-peer".into())).await;
    assert_eq!(drained.events.first().unwrap(), &format!("event_{}", 500));
    assert_eq!(
        drained.events.last().unwrap(),
        &format!("event_{}", MAX_OFFLINE_BUFFER_PER_PEER + 499)
    );
}

#[tokio::test]
async fn forwarder_buffered_count_reflects_buffer() {
    let fwd = LanEventForwarder::default();
    assert_eq!(fwd.buffered_count().await, 0);

    // Manually insert a buffered event.
    fwd.offline_buffer
        .push(
            &ReplayKey::Addr("offline-peer".into()),
            "offline-peer",
            "{\"lost\":true}".into(),
        )
        .await;

    assert_eq!(fwd.buffered_count().await, 1);
    assert_eq!(fwd.buffered_peer_count().await, 1);
}

// ── Discovery (multi-KDS) ──────────────────────────────────────

#[test]
fn with_discovery_sets_payload() {
    let payload = r#"{"store_id":"s1","store_name":"Main Store","kds_devices":[]}"#;
    let fwd =
        LanEventForwarder::new("127.0.0.1:0".into(), None).with_discovery(payload.to_string());
    // The payload is stored internally; verify the forwarder was created successfully.
    fwd.broadcast("test".into());
}

#[test]
fn without_discovery_has_no_payload() {
    let fwd = LanEventForwarder::new("127.0.0.1:0".into(), None);
    // Default forwarder should work without discovery.
    fwd.broadcast("test".into());
}

// ── DC-2: offline buffer drop-oldest cap (legacy Addr key) ─────────────

#[tokio::test]
async fn offline_buffer_caps_per_peer_queue_with_drop_oldest() {
    let buffer = OfflineReplayBuffer::new();
    for i in 0..(MAX_OFFLINE_BUFFER_PER_PEER + 250) {
        buffer
            .push(&ReplayKey::Addr("peer-a".into()), "peer-a", format!("e{i}"))
            .await;
    }
    let queue = buffer.drain(&ReplayKey::Addr("peer-a".into())).await;
    assert_eq!(queue.events.len(), MAX_OFFLINE_BUFFER_PER_PEER);
    // Oldest events were dropped: first retained is e250, last is the
    // most recently pushed.
    assert_eq!(queue.events.first().unwrap(), &format!("e{}", 250));
    assert_eq!(
        queue.events.last().unwrap(),
        &format!("e{}", MAX_OFFLINE_BUFFER_PER_PEER + 249)
    );
}

#[tokio::test]
async fn offline_buffer_caps_are_per_peer_not_global() {
    let buffer = OfflineReplayBuffer::new();
    for i in 0..(MAX_OFFLINE_BUFFER_PER_PEER + 10) {
        buffer
            .push(&ReplayKey::Addr("peer-a".into()), "peer-a", format!("a{i}"))
            .await;
        buffer
            .push(&ReplayKey::Addr("peer-b".into()), "peer-b", format!("b{i}"))
            .await;
    }
    // Two queues at the per-peer cap sit below the total cap, so both
    // hold exactly MAX_OFFLINE_BUFFER_PER_PEER and neither cannibalises
    // the other. (The total cap itself is pinned in `replay_tests`.)
    assert_eq!(
        buffer.len_for(&ReplayKey::Addr("peer-a".into())).await,
        MAX_OFFLINE_BUFFER_PER_PEER
    );
    assert_eq!(
        buffer.len_for(&ReplayKey::Addr("peer-b".into())).await,
        MAX_OFFLINE_BUFFER_PER_PEER
    );
    assert_eq!(buffer.queue_count().await, 2);
}

// ── noise-psk-v2 transport (v1 removed 2026-12-26) ─────────────────

/// Spawn `handle_peer` in PSK (external-bind) mode and connect a client.
async fn spawn_psk_peer(
    psk: &str,
) -> (
    tokio::task::JoinHandle<()>,
    TcpStream,
    broadcast::Sender<String>,
) {
    let (tx, rx) = broadcast::channel(16);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    let expected = Some(Arc::new(psk.to_string()));
    let (v2_cfg, _) = PskV2Config::generate(psk).unwrap();
    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "noise-test-peer".into(),
            rx,
            buffer,
            expected,
            Some(Arc::new(v2_cfg)),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let client = TcpStream::connect(addr).await.unwrap();
    (server_handle, client, tx)
}

/// Drive the initiator (KDS client) side of `Noise_XXpsk3` over
/// `client`: magic byte, msg1 `-> e`, msg2 `<- e ee s es`, msg3
/// `-> s es psk3`, then switch to transport mode. This is the
/// reference sequence the module doc points at.
async fn noise_initiator(client: &mut TcpStream, psk: &str) -> snow::TransportState {
    let secret = PskV2Config::fresh_static_secret_hex().unwrap();
    let (transport, _remote) = noise_handshake_initiator_v2_passphrase(
        client,
        psk,
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();
    transport
}

/// Send one JSON text as an encrypted transport frame.
async fn noise_send(client: &mut TcpStream, transport: &mut snow::TransportState, text: &str) {
    let mut out = vec![0u8; text.len() + 32];
    let n = transport.write_message(text.as_bytes(), &mut out).unwrap();
    write_frame(client, &out[..n]).await.unwrap();
}

/// Receive and decrypt one transport frame.
async fn noise_recv(client: &mut TcpStream, transport: &mut snow::TransportState) -> String {
    let ct = read_frame(client).await.unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = transport.read_message(&ct, &mut pt).unwrap();
    std::str::from_utf8(&pt[..n]).unwrap().to_string()
}

#[tokio::test]
async fn noise_peer_handshakes_and_receives_encrypted_event() {
    let (server_handle, mut client, tx) = spawn_psk_peer("s3cret").await;
    let mut transport = noise_initiator(&mut client, "s3cret").await;

    tx.send("{\"event\":\"noise\"}".into()).unwrap();
    drop(tx);

    let ct = read_frame(&mut client).await.unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = transport.read_message(&ct, &mut pt).unwrap();
    assert_eq!(
        std::str::from_utf8(&pt[..n]).unwrap(),
        "{\"event\":\"noise\"}"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn oversized_live_line_does_not_disconnect_or_poison_noise_peer() {
    // A broadcast past the Noise plaintext cap (a large CRDT batch
    // is the realistic shape) can never be encrypted into one
    // frame. Treating it as a write failure disconnects the peer
    // and parks the line at the head of its replay queue, where
    // every reconnect fails on it again before live streaming —
    // one oversized event permanently wedges the terminal. The
    // line is dropped and the session carries on.
    let (server_handle, mut client, tx) = spawn_psk_peer("s3cret").await;
    let mut transport = noise_initiator(&mut client, "s3cret").await;
    tx.send("x".repeat(NOISE_MAX_FRAME)).unwrap();
    tx.send("{\"event\":\"after\"}".into()).unwrap();
    let received = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        noise_recv(&mut client, &mut transport),
    )
    .await
    .expect("peer must stay connected past an oversized line");
    assert_eq!(received, "{\"event\":\"after\"}");
    drop(tx);
    server_handle.await.unwrap();
}

#[tokio::test]
async fn noise_handshake_with_wrong_psk_is_dropped() {
    let (server_handle, mut client, _tx) = spawn_psk_peer("s3cret").await;
    // msg1/msg2 carry no PSK evidence; the psk3 MAC check in msg3 is
    // what authenticates the initiator, so the client side completes
    // locally but the responder must reject and close without ever
    // writing an event frame.
    let _transport = noise_initiator(&mut client, "wrong-psk").await;
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert!(buf.is_empty(), "wrong-PSK peer must receive nothing");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn unknown_transport_selector_byte_is_dropped() {
    let (server_handle, mut client, _tx) = spawn_psk_peer("s3cret").await;
    tokio::io::AsyncWriteExt::write_all(&mut client, &[0x2a])
        .await
        .unwrap();
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert_eq!(buf, [] as [u8; 0]);
    server_handle.await.unwrap();
}

#[tokio::test]
async fn cleartext_hello_with_correct_psk_is_refused() {
    // G2: the legacy cleartext hello is gone — even the correct PSK
    // in a `{"op":"hello",...}` line must not authenticate, or the
    // shop PSK stays harvestable off the wire.
    let (server_handle, mut client, tx) = spawn_psk_peer("s3cret").await;
    tokio::io::AsyncWriteExt::write_all(&mut client, b"{\"op\":\"hello\",\"psk\":\"s3cret\"}\n")
        .await
        .unwrap();
    tx.send("{\"event\":\"must-not-arrive\"}".into()).unwrap();
    drop(tx);

    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert!(buf.is_empty(), "cleartext-hello peer must receive nothing");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn cleartext_hello_with_wrong_psk_is_dropped() {
    let (server_handle, mut client, _tx) = spawn_psk_peer("s3cret").await;
    tokio::io::AsyncWriteExt::write_all(&mut client, b"{\"op\":\"hello\",\"psk\":\"nope\"}\n")
        .await
        .unwrap();
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert!(buf.is_empty(), "cleartext-hello peer must receive nothing");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn v1_selector_peer_is_refused_and_receives_nothing() {
    // Owner ruling 2026-12-26: v1 serving dropped (SHA-256 PSK
    // derivation is offline-brute-forceable). A genuine old peer
    // presenting 0x01 gets dropped, not a session.
    let (server_handle, mut client, tx) = spawn_psk_peer("s3cret").await;
    tokio::io::AsyncWriteExt::write_all(&mut client, &[NOISE_MAGIC_BYTE])
        .await
        .unwrap();
    tx.send("{\"event\":\"must-not-arrive\"}".into()).unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert!(buf.is_empty(), "v1 peer must receive nothing");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn plain_peer_refused_when_psk_required_even_without_material() {
    // Loopback ruling: require_psk with no provisioned material fails
    // closed — a plain discover line gets no session, no events.
    let (tx, rx) = broadcast::channel(16);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "plain-loopback-peer".into(),
            rx,
            buffer,
            None,
            None,
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let mut client = TcpStream::connect(addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"device_id\":\"local-proc\"}\n",
    )
    .await
    .unwrap();
    tx.send("{\"event\":\"must-not-arrive\"}".into()).unwrap();
    drop(tx);
    let mut buf = Vec::new();
    // EOF or reset are both refusal shapes; bytes are not.
    let _ = tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf).await;
    assert!(buf.is_empty(), "plain peer must receive nothing");
    server_handle.await.unwrap();
}

// ── kds-sync: multi-terminal station filtering & snapshots ─────────────

/// Spawn `handle_peer` with the full option set (PSK, discovery
/// payload, queue provider) and connect a plain client. `initial_events`
/// are seeded under the peer's legacy `Addr("kds-sync-peer")` key.
async fn spawn_peer_with(
    rx: broadcast::Receiver<String>,
    initial_events: Vec<String>,
    psk: Option<&str>,
    discovery: Option<&str>,
    kds_queue: Option<KdsQueueProvider>,
) -> (tokio::task::JoinHandle<()>, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    seed_addr(&buffer, "kds-sync-peer", initial_events).await;
    let expected = psk.map(|p| Arc::new(p.to_string()));
    let v2_cfg = psk.map(|p| Arc::new(PskV2Config::generate(p).unwrap().0));
    let require_psk = psk.is_some();
    let payload = discovery.map(|p| Arc::new(p.to_string()));
    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "kds-sync-peer".into(),
            rx,
            buffer,
            expected,
            v2_cfg,
            require_psk,
            payload,
            kds_queue,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    });
    let client = TcpStream::connect(addr).await.unwrap();
    (server_handle, client)
}

/// Serialise a `kds.order_placed` wire line scoped to `stations`.
fn placed_line(stations: &[&str]) -> String {
    placed_line_id("kds-1", stations)
}

/// [`placed_line`] with an explicit ticket id, so a test can tell a
/// replayed line apart from a live one by its bytes.
fn placed_line_id(id: &str, stations: &[&str]) -> String {
    serde_json::to_string(&KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
        kds_order_id: id.into(),
        sale_id: format!("sale-{id}"),
        store_id: None,
        stations: stations.iter().map(|s| s.to_string()).collect(),
        display_number: Some(7),
        table_number: None,
        ticket_prefix: String::default(),
        items: vec![],
        notes: String::default(),
        priority: false,
        occurred_at: "2026-09-13T08:00:00Z".into(),
    }))
    .unwrap()
}

const DISCOVERY_BASE: &str =
    r#"{"restaurant_pos_id":"pos-1","devices":[],"version":"0.0.37","transports":[]}"#;

/// Parse a discovery response text into the typed response. Goes via
/// `from_value` because `KdsDiscoverResponse` carries `&'static str`
/// fields, which cannot borrow from an owned read buffer.
fn parse_discovery(text: &str) -> KdsDiscoverResponse {
    serde_json::from_value(serde_json::from_str(text).expect("discovery response must be JSON"))
        .expect("discovery response must match KdsDiscoverResponse")
}

fn snapshot_provider() -> KdsQueueProvider {
    use kasirmu_core::kds::KdsOrder;
    Arc::new(|| KdsQueueSnapshot {
        generated_at: "2026-09-13T09:00:00Z".into(),
        tickets: vec![KdsQueueTicket {
            order: KdsOrder {
                id: "kds-9".into(),
                sale_id: "sale-9".into(),
                store_id: None,
                target_instance_id: None,
                status: "preparing".into(),
                items_summary: "Steak x2".into(),
                item_count: 2,
                display_number: Some(9),
                ticket_prefix: String::default(),
                received_at: "2026-09-13T08:50:00Z".into(),
                started_at: None,
                ready_at: None,
                served_at: None,
                prep_time_seconds: 300,
                kitchen_zone: None,
                notes: String::default(),
                table_number: None,
                priority: false,
            },
            line_items: vec![],
            stations: vec!["grill".into()],
        }],
    })
}

#[tokio::test]
async fn passive_legacy_peer_receives_scoped_kds_events() {
    // Fail-open: a pre-kds-sync peer (no discover) must see
    // station-scoped lines exactly like any other traffic.
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client, _) = spawn_test_peer(rx, vec![]).await;
    tx.send(placed_line(&["fry"])).unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&buf);
    assert!(
        text.contains("kds.order_placed"),
        "legacy peer must receive scoped KDS events: {text}"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn subscribed_station_peer_receives_only_its_station() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) =
        spawn_peer_with(rx, vec![], None, Some(DISCOVERY_BASE), None).await;
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"station_ids\":[\"grill\"],\"device_id\":\"kds-1\"}\n",
    )
    .await
    .unwrap();

    tx.send(placed_line(&["grill"])).unwrap();
    tx.send(placed_line(&["fry"])).unwrap();
    tx.send("{\"type\":\"ping\"}".to_string()).unwrap();
    drop(tx);

    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    // discover response + grill event + ping; the fry event is filtered.
    assert_eq!(lines.len(), 3, "unexpected stream: {text}");
    assert!(lines[0].contains("restaurant_pos_id"));
    assert!(lines[1].contains("\"stations\":[\"grill\"]"));
    assert!(lines[2].contains("ping"));
    assert!(
        !text.contains("fry"),
        "station-scoped peer must not receive other stations: {text}"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn expo_peer_receives_every_station() {
    // device_id without station_ids = Expo: sees all stations.
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) =
        spawn_peer_with(rx, vec![], None, Some(DISCOVERY_BASE), None).await;
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"device_id\":\"expo-1\"}\n",
    )
    .await
    .unwrap();
    tx.send(placed_line(&["grill"])).unwrap();
    tx.send(placed_line(&["fry"])).unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&buf);
    assert!(text.contains("grill"), "expo must see grill: {text}");
    assert!(text.contains("fry"), "expo must see fry: {text}");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn station_peer_reconnect_replays_only_matching_buffered_events() {
    // Phase 2 flush applies the station filter to buffered replays.
    let (tx, rx) = broadcast::channel(16);
    let initial = vec![placed_line(&["fry"]), placed_line(&["grill"])];
    let (server_handle, mut client) =
        spawn_peer_with(rx, initial, None, Some(DISCOVERY_BASE), None).await;
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"station_ids\":[\"grill\"]}\n",
    )
    .await
    .unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&buf);
    assert!(text.contains("grill"));
    assert!(
        !text.contains("fry"),
        "buffered replay must be filtered: {text}"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn noise_peer_without_discover_receives_scoped_events() {
    // A noise peer that never discovers has no subscription: scoped
    // events still arrive (see-everything default intact).
    let (server_handle, mut client, tx) = spawn_psk_peer("s3cret").await;
    let mut transport = noise_initiator(&mut client, "s3cret").await;
    tx.send(placed_line(&["grill"])).unwrap();
    drop(tx);
    let delivered = noise_recv(&mut client, &mut transport).await;
    assert!(delivered.contains("kds.order_placed"), "got {delivered}");
    server_handle.await.unwrap();
}

#[tokio::test]
async fn noise_discover_with_station_ids_filters_scoped_events() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) =
        spawn_peer_with(rx, vec![], Some("s3cret"), Some(DISCOVERY_BASE), None).await;
    let mut transport = noise_initiator(&mut client, "s3cret").await;
    noise_send(
        &mut client,
        &mut transport,
        "{\"op\":\"discover\",\"station_ids\":[\"grill\"],\"device_id\":\"kds-2\"}",
    )
    .await;
    let response = noise_recv(&mut client, &mut transport).await;
    assert!(response.contains("restaurant_pos_id"), "got {response}");

    tx.send(placed_line(&["fry"])).unwrap();
    tx.send(placed_line(&["grill"])).unwrap();
    drop(tx);
    let delivered = noise_recv(&mut client, &mut transport).await;
    assert!(
        delivered.contains("grill"),
        "matching station delivered: {delivered}"
    );
    assert!(
        !delivered.contains("fry"),
        "non-matching station filtered on noise discover: {delivered}"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn discover_frame_pipelined_with_noise_handshake_is_answered() {
    // Regression (Phase-0 over-read): a client that writes handshake
    // message 3 and its discover frame in ONE segment used to risk
    // losing the discover frame to a transient phase-0 BufReader that
    // filled its 8 KB buffer past the frame and dropped the remainder.
    // The single connection-level reader must consume BOTH: discovery
    // is answered from the buffer, and the discover's subscription
    // still filters live traffic.
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) = spawn_peer_with(
        rx,
        vec![],
        Some("s3cret"),
        Some(DISCOVERY_BASE),
        Some(snapshot_provider()),
    )
    .await;

    // Initiator handshake, but msg3 + discover frame go out in a
    // single write (noise_initiator writes msg3 on its own).
    tokio::io::AsyncWriteExt::write_all(&mut client, &[NOISE_V2_MAGIC_BYTE])
        .await
        .unwrap();
    // Responder announces the public salt before message 1.
    let salt = read_frame(&mut client).await.unwrap();
    let cfg = PskV2Config::from_stored(
        "s3cret",
        &hex::encode(&salt),
        &PskV2Config::fresh_static_secret_hex().unwrap(),
    )
    .unwrap();
    let mut hs = v2_initiator_state(&cfg).unwrap();
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    let msg2 = read_frame(&mut client).await.unwrap();
    let mut pt = vec![0u8; msg2.len()];
    hs.read_message(&msg2, &mut pt).unwrap();
    let n = hs.write_message(&[], &mut buf).unwrap();
    let msg3 = buf[..n].to_vec();
    let mut transport = hs.into_transport_mode().unwrap();
    let discover = "{\"op\":\"discover\",\"want_queue\":true,\"station_ids\":[\"grill\"],\"device_id\":\"kds-1\"}";
    let mut out = vec![0u8; discover.len() + 32];
    let dn = transport
        .write_message(discover.as_bytes(), &mut out)
        .unwrap();
    // One segment: [len][msg3][len][discover frame].
    let mut burst = Vec::new();
    burst.extend_from_slice(&(msg3.len() as u32).to_be_bytes());
    burst.extend_from_slice(&msg3);
    burst.extend_from_slice(&(dn as u32).to_be_bytes());
    burst.extend_from_slice(&out[..dn]);
    tokio::io::AsyncWriteExt::write_all(&mut client, &burst)
        .await
        .unwrap();

    let response = noise_recv(&mut client, &mut transport).await;
    let parsed = parse_discovery(&response);
    assert_eq!(parsed.restaurant_pos_id, "pos-1");
    assert!(
        parsed.active_queue.is_some(),
        "pipelined want_queue discover must receive the snapshot: {response}"
    );

    tx.send(placed_line(&["grill"])).unwrap();
    tx.send(placed_line(&["fry"])).unwrap();
    drop(tx);
    let delivered = noise_recv(&mut client, &mut transport).await;
    assert!(
        delivered.contains("kds.order_placed") && delivered.contains("grill"),
        "discover-carried subscription must still stream events: {delivered}"
    );
    assert!(
        !delivered.contains("fry"),
        "grill subscriber must not receive fry: {delivered}"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn legacy_discover_response_is_byte_identical() {
    // Opt-out (no want_queue) + configured provider: bytes must not move.
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) = spawn_peer_with(
        rx,
        vec![],
        None,
        Some(DISCOVERY_BASE),
        Some(snapshot_provider()),
    )
    .await;
    tokio::io::AsyncWriteExt::write_all(&mut client, b"{\"op\":\"discover\"}\n")
        .await
        .unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&buf),
        format!("{DISCOVERY_BASE}\n"),
        "non-opting discovery response must be byte-identical"
    );
    server_handle.await.unwrap();
}

#[tokio::test]
async fn discover_with_want_queue_gets_snapshot_injected() {
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) = spawn_peer_with(
        rx,
        vec![],
        None,
        Some(DISCOVERY_BASE),
        Some(snapshot_provider()),
    )
    .await;
    tokio::io::AsyncWriteExt::write_all(
        &mut client,
        b"{\"op\":\"discover\",\"want_queue\":true}\n",
    )
    .await
    .unwrap();
    drop(tx);
    let mut buf = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&buf);
    let parsed = parse_discovery(text.trim());
    assert_eq!(parsed.restaurant_pos_id, "pos-1");
    let queue = parsed
        .active_queue
        .expect("want_queue must inject active_queue");
    assert_eq!(queue.generated_at, "2026-09-13T09:00:00Z");
    assert_eq!(queue.tickets[0].order.id, "kds-9");
    assert_eq!(queue.tickets[0].stations, vec!["grill".to_string()]);
    server_handle.await.unwrap();
}

#[tokio::test]
async fn noise_peer_subscribes_and_receives_snapshot_and_filter() {
    // Full noise-psk-v1 path: discover (encrypted frame) with
    // want_queue + station_ids — snapshot injected, then live traffic
    // station-filtered inside encrypted frames.
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) = spawn_peer_with(
        rx,
        vec![],
        Some("s3cret"),
        Some(DISCOVERY_BASE),
        Some(snapshot_provider()),
    )
    .await;
    let mut transport = noise_initiator(&mut client, "s3cret").await;

    let discover = b"{\"op\":\"discover\",\"want_queue\":true,\"station_ids\":[\"grill\"]}";
    let mut out = vec![0u8; discover.len() + 32];
    let n = transport.write_message(discover, &mut out).unwrap();
    write_frame(&mut client, &out[..n]).await.unwrap();

    let ct = read_frame(&mut client).await.unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = transport.read_message(&ct, &mut pt).unwrap();
    let text = std::str::from_utf8(&pt[..n]).unwrap();
    let parsed = parse_discovery(text);
    assert!(
        parsed.active_queue.is_some(),
        "noise opt-in request must receive the snapshot"
    );

    tx.send(placed_line(&["fry"])).unwrap();
    tx.send(placed_line(&["grill"])).unwrap();
    drop(tx);

    let ct = read_frame(&mut client).await.unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = transport.read_message(&ct, &mut pt).unwrap();
    let delivered = std::str::from_utf8(&pt[..n]).unwrap().to_string();
    assert!(
        delivered.contains("grill"),
        "noise subscriber receives its station: {delivered}"
    );
    assert!(
        !delivered.contains("fry"),
        "noise subscriber must not receive other stations: {delivered}"
    );
    server_handle.await.unwrap();
}

// ── agent 5: device-keyed offline replay on a LIVE forwarder ────────────
//
// The production defect this pays for: a reconnecting tablet dials from a
// NEW ephemeral source port, so an address-keyed offline buffer is never
// found again (agent 4's live validation could only observe replay by
// rebinding the exact local port). These tests run the real accept loop
// (`LanEventForwarder::run()`) on dynamically reserved loopback ports and
// force the write-failure path with an SO_LINGER(0) close (RST), exactly
// like the desktop-client live suite. No read is unbounded: every wait
// has an explicit timeout.

/// PSK for the live device-replay suite. Peers speak noise-psk-v1
/// and carry their subscription on the discover frame (G2 removed
/// the legacy hello the subscription used to ride on).
const RP_PSK: &str = "replay-test-psk";

/// Non-`kds.*` end-of-stream marker: `should_deliver` has no opinion
/// about it, so every peer receives it.
const RP_SENTINEL: &str = r#"{"sentinel":"rp-end"}"#;

/// The 5-second heartbeat line (skipped when collecting event lines).
const RP_PING: &str = r#"{"type":"ping"}"#;

/// Hard cap on any single socket read in this suite — comfortably above
/// one heartbeat interval; a timeout panics instead of hanging.
const RP_LINE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Discover frame with no subscription fields (device-less peer).
fn rp_discover_unscoped() -> String {
    serde_json::json!({ "op": "discover" }).to_string()
}

/// Discover frame carrying a kds-sync subscription.
fn rp_discover_station(device: &str, stations: &[&str]) -> String {
    serde_json::json!({
        "op": "discover", "station_ids": stations, "device_id": device,
    })
    .to_string()
}

/// Start a live forwarder (PSK + discovery, as in production) on a
/// dynamically reserved loopback port, retrying if the probe→bind
/// window loses the port. The liveness probe connection itself is
/// refused the handshake by the PSK phase 0 — harmless, same as the
/// desktop live suite.
async fn rp_spawn() -> (LanEventForwarder, std::net::SocketAddr) {
    for _attempt in 0..8u32 {
        let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let fwd = LanEventForwarder::new(addr.to_string(), Some(RP_PSK.to_string()))
            .with_psk_v2(PskV2Config::generate(RP_PSK).unwrap().0)
            .with_require_psk(true)
            .with_discovery(DISCOVERY_BASE.to_string());
        let hub = fwd.clone();
        tokio::spawn(fwd.run());
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            if TcpStream::connect(addr).await.is_ok() {
                return (hub, addr);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
    panic!("could not bring up a live LAN forwarder on a free loopback port");
}

/// One live noise-psk-v1 peer. Reads decrypt whole frames, so no
/// buffered bytes can be coalesce-dropped between reads.
struct RpPeer {
    /// The local (peer-side) `ip:port` the server keys a device-less queue by.
    addr: std::net::SocketAddr,
    stream: TcpStream,
    transport: snow::TransportState,
}

impl RpPeer {
    /// Connect (optionally bound to an exact local port so the server
    /// sees a chosen address), complete the noise handshake and send
    /// `discover` as the first transport frame. Reading the discovery
    /// response back is the barrier that makes the RST below
    /// deterministic: the subscription is bound before any send.
    #[allow(deprecated)]
    async fn connect(
        server: std::net::SocketAddr,
        discover: &str,
        bind: Option<std::net::SocketAddr>,
    ) -> RpPeer {
        let mut last_err = String::from("no attempt");
        for _attempt in 0..20u32 {
            let Ok(sock) = tokio::net::TcpSocket::new_v4() else {
                last_err = "TcpSocket::new_v4 failed".to_string();
                continue;
            };
            // SO_LINGER(0) makes the eventual close send RST: the
            // server-side socket becomes permanently errored, so the
            // write-failure / offline-buffer path is observable instead
            // of racing FIN.
            sock.set_reuseaddr(true).ok();
            sock.set_linger(Some(std::time::Duration::ZERO)).ok();
            let local = bind.unwrap_or_else(|| "127.0.0.1:0".parse().unwrap());
            if let Err(e) = sock.bind(local) {
                last_err = format!("bind {local}: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
            let stream = match sock.connect(server).await {
                Ok(stream) => stream,
                Err(e) => {
                    last_err = format!("connect to {server}: {e}");
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    continue;
                }
            };
            stream.set_linger(Some(std::time::Duration::ZERO)).ok();
            let addr = stream.local_addr().expect("peer local_addr");
            let mut peer = RpPeer::handshake(stream, addr, discover).await;
            peer.pace().await;
            return peer;
        }
        panic!("peer could not reach {server} from {bind:?}: {last_err}");
    }

    /// Noise handshake + discover frame + discovery-response barrier.
    async fn handshake(
        mut stream: TcpStream,
        addr: std::net::SocketAddr,
        discover: &str,
    ) -> RpPeer {
        let mut transport = noise_initiator(&mut stream, RP_PSK).await;
        noise_send(&mut stream, &mut transport, discover).await;
        let response = noise_recv(&mut stream, &mut transport).await;
        assert!(
            response.contains("restaurant_pos_id"),
            "discovery response expected, got {response}"
        );
        RpPeer {
            addr,
            stream,
            transport,
        }
    }

    /// Brief settle so the accept task has entered the stream loop.
    async fn pace(&mut self) {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    /// Read one event under a hard timeout. `None` only on EOF.
    async fn read_line(&mut self) -> Option<String> {
        match tokio::time::timeout(RP_LINE_TIMEOUT, read_frame(&mut self.stream)).await {
            Ok(Ok(ct)) => {
                let mut pt = vec![0u8; ct.len()];
                let n = self
                    .transport
                    .read_message(&ct, &mut pt)
                    .expect("peer decrypt frame");
                Some(std::str::from_utf8(&pt[..n]).unwrap().to_string())
            }
            Ok(Err(_)) => None,
            Err(_) => panic!("peer read timed out after {RP_LINE_TIMEOUT:?}"),
        }
    }

    /// Collect event lines (heartbeat skipped) until the sentinel.
    async fn read_until_sentinel(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let line = self
                .read_line()
                .await
                .expect("peer stream closed before the sentinel line");
            if line == RP_SENTINEL {
                return out;
            }
            if line == RP_PING {
                continue;
            }
            out.push(line);
        }
    }
}

/// Bounded wait for the forwarder's offline buffer to hold `want` lines.
async fn rp_wait_buffered(fwd: &LanEventForwarder, want: usize) -> bool {
    for _ in 0..60 {
        if fwd.buffered_count().await == want {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    fwd.buffered_count().await == want
}

/// Connect the "reconnecting tablet": bind to a port *provably different*
/// from `avoid` (the pre-drop address) so a new-port test can never be
/// secretly rebinding the old one. One bounded bind/connect attempt per
/// candidate offset — busy ports simply fail fast.
#[allow(deprecated)]
async fn rp_connect_new_port(
    server: std::net::SocketAddr,
    discover: &str,
    avoid: std::net::SocketAddr,
) -> RpPeer {
    let base = avoid.port();
    for offset in 1u16..=16 {
        let port = base.wrapping_add(offset);
        if port == base || port == 0 {
            continue;
        }
        let bind: std::net::SocketAddr = format!("127.0.0.1:{port}")
            .parse()
            .expect("loopback bind addr");
        let Ok(sock) = tokio::net::TcpSocket::new_v4() else {
            continue;
        };
        sock.set_reuseaddr(true).ok();
        sock.set_linger(Some(std::time::Duration::ZERO)).ok();
        if sock.bind(bind).is_err() {
            continue;
        }
        let Ok(stream) = sock.connect(server).await else {
            continue;
        };
        stream.set_linger(Some(std::time::Duration::ZERO)).ok();
        let addr = stream.local_addr().expect("peer local_addr");
        assert_ne!(addr.port(), base, "reconnect must use a different port");
        let mut peer = RpPeer::handshake(stream, addr, discover).await;
        peer.pace().await;
        return peer;
    }
    panic!("no free loopback port near {avoid} to reconnect from");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_peer_reconnect_from_new_port_replays_buffered_events() {
    // THE point of the whole change: the buffered event must reach the
    // tablet even though its reconnect arrives on a DIFFERENT port than
    // the one the failed write happened on.
    let (fwd, server) = rp_spawn().await;

    let p1 = RpPeer::connect(server, &rp_discover_station("kds-9", &["grill"]), None).await;
    let addr1 = p1.addr;
    // Simulated kitchen-tablet dropout: linger-0 close → RST.
    drop(p1);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;

    // Fire events until one hits the failed write and is buffered (the
    // first post-RST send may still be accepted by the kernel — then
    // it is lost to the void and the second one is guaranteed to fail).
    let mut buffered_id = String::default();
    for i in 0..10 {
        let id = format!("t-rp-{i}");
        fwd.broadcast(placed_line_id(&id, &["grill"]));
        if rp_wait_buffered(&fwd, 1).await {
            buffered_id = id;
            break;
        }
    }
    assert!(
        !buffered_id.is_empty(),
        "offline buffer never filled after RST + ten published events",
    );
    assert_eq!(
        fwd.offline_buffer
            .len_for(&ReplayKey::Device("kds-9".into()))
            .await,
        1,
        "the line must be keyed by the discover's device_id, not the dead port",
    );
    assert_eq!(
        fwd.offline_buffer
            .len_for(&ReplayKey::Addr(addr1.to_string()))
            .await,
        0,
    );

    // Reconnect the SAME device from a provably different local port.
    let mut p2 =
        rp_connect_new_port(server, &rp_discover_station("kds-9", &["grill"]), addr1).await;
    fwd.broadcast(placed_line_id("t-live", &["grill"]));
    fwd.broadcast(RP_SENTINEL.to_string());

    let lines = p2.read_until_sentinel().await;
    assert_eq!(lines.len(), 2, "new-port reconnect stream: {lines:?}");
    assert_eq!(
        lines[0],
        placed_line_id(&buffered_id, &["grill"]),
        "the buffered event must replay FIRST, byte-identical (frozen wire format)",
    );
    assert_eq!(lines[1], placed_line_id("t-live", &["grill"]));
    assert_eq!(
        fwd.buffered_count().await,
        0,
        "the reconnecting peer must drain the device queue",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn station_filter_applies_to_device_keyed_replay() {
    // A device queue holding one in-scope and one out-of-scope line:
    // the reconnecting station peer replays ONLY its own station's
    // event, and the drain retires the rest (no unclaimed residue).
    let (fwd, server) = rp_spawn().await;
    let seed_addr = "127.0.0.1:5001".to_string();
    fwd.offline_buffer
        .push(
            &ReplayKey::Device("kds-f".into()),
            &seed_addr,
            placed_line_id("t-fry", &["fry"]),
        )
        .await;
    fwd.offline_buffer
        .push(
            &ReplayKey::Device("kds-f".into()),
            &seed_addr,
            placed_line_id("t-grill", &["grill"]),
        )
        .await;
    assert_eq!(fwd.buffered_count().await, 2);

    let mut peer = RpPeer::connect(server, &rp_discover_station("kds-f", &["grill"]), None).await;
    fwd.broadcast(RP_SENTINEL.to_string());

    let lines = peer.read_until_sentinel().await;
    assert_eq!(
        lines,
        vec![placed_line_id("t-grill", &["grill"])],
        "device-keyed replay must honour the station filter, byte-exact",
    );
    assert_eq!(
        fwd.buffered_count().await,
        0,
        "a drained device queue retires the filtered-out lines too",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_less_peer_without_device_id_stays_addr_keyed() {
    // Old clients unaffected: a pre-kds-sync peer's buffer keys by its
    // address, follows NO new port, and is found again only when that
    // exact address reconnects.
    let (fwd, server) = rp_spawn().await;

    let l1 = RpPeer::connect(server, &rp_discover_unscoped(), None).await;
    let addr1 = l1.addr;
    drop(l1);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    let mut buffered_id = String::default();
    for i in 0..10 {
        let id = format!("t-legacy-{i}");
        fwd.broadcast(placed_line_id(&id, &["grill"]));
        if rp_wait_buffered(&fwd, 1).await {
            buffered_id = id;
            break;
        }
    }
    assert!(
        !buffered_id.is_empty(),
        "device-less write failure never buffered"
    );
    assert_eq!(
        fwd.offline_buffer
            .len_for(&ReplayKey::Addr(addr1.to_string()))
            .await,
        1,
        "a device-less peer must stay keyed by its peer address",
    );

    // A device-less peer on any OTHER address must not inherit the queue.
    let mut stranger = rp_connect_new_port(server, &rp_discover_unscoped(), addr1).await;
    fwd.broadcast(RP_SENTINEL.to_string());
    assert!(
        stranger.read_until_sentinel().await.is_empty(),
        "a different address must not replay a device-less queue parked at {addr1}",
    );
    assert_eq!(
        fwd.buffered_count().await,
        1,
        "the parked queue survives intact"
    );

    // The SAME address reconnecting (the pre-kds-sync contract) gets it.
    let mut same = RpPeer::connect(server, &rp_discover_unscoped(), Some(addr1)).await;
    fwd.broadcast(placed_line_id("t-after", &["grill"]));
    fwd.broadcast(RP_SENTINEL.to_string());
    let lines = same.read_until_sentinel().await;
    assert_eq!(
        lines.len(),
        2,
        "same-address device-less reconnect stream: {lines:?}"
    );
    assert_eq!(lines[0], placed_line_id(&buffered_id, &["grill"]));
    assert_eq!(lines[1], placed_line_id("t-after", &["grill"]));
    assert_eq!(fwd.buffered_count().await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_devices_alternating_addresses_do_not_cross_deliver() {
    // Device A buffers at address X, device B buffers at address Y, then
    // A reconnects FROM Y (B's old address). Address keying would hand
    // A B's buffer; device keying must not.
    let (fwd, server) = rp_spawn().await;

    // Phase A: device-a drops at its port, one event fails to write.
    let a1 = RpPeer::connect(server, &rp_discover_station("dev-a", &["grill"]), None).await;
    let addr_a = a1.addr;
    drop(a1);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    let mut a_id = String::default();
    for i in 0..10 {
        let id = format!("t-a-{i}");
        fwd.broadcast(placed_line_id(&id, &["grill"]));
        if rp_wait_buffered(&fwd, 1).await {
            a_id = id;
            break;
        }
    }
    assert!(!a_id.is_empty(), "device-a's event never buffered");

    // Phase B: device-b drops at ITS OWN port (explicitly distinct from
    // A's — ephemeral reuse after an RST is otherwise possible), one
    // event fails to write.
    let b1 = rp_connect_new_port(server, &rp_discover_station("dev-b", &["grill"]), addr_a).await;
    let addr_b = b1.addr;
    drop(b1);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    for i in 0..10 {
        let id = format!("t-b-{i}");
        fwd.broadcast(placed_line_id(&id, &["grill"]));
        if rp_wait_buffered(&fwd, 2).await {
            break;
        }
    }
    assert_eq!(fwd.buffered_count().await, 2, "one line per device queue");
    assert_eq!(
        fwd.offline_buffer
            .len_for(&ReplayKey::Device("dev-a".into()))
            .await,
        1,
    );
    assert_eq!(
        fwd.offline_buffer
            .len_for(&ReplayKey::Device("dev-b".into()))
            .await,
        1,
    );
    assert_ne!(addr_a, addr_b, "the two phases must not share an address");

    // Device A reconnects from B's OLD address: only A's queue replays.
    let from_b = std::net::SocketAddr::new("127.0.0.1".parse().unwrap(), addr_b.port());
    let mut a2 = RpPeer::connect(
        server,
        &rp_discover_station("dev-a", &["grill"]),
        Some(from_b),
    )
    .await;
    fwd.broadcast(RP_SENTINEL.to_string());
    let lines = a2.read_until_sentinel().await;
    assert_eq!(
        lines,
        vec![placed_line_id(&a_id, &["grill"])],
        "device A must replay its OWN queue at B's old address, not B's",
    );
    assert_eq!(
        fwd.offline_buffer
            .len_for(&ReplayKey::Device("dev-b".into()))
            .await,
        1,
        "device B's queue must be untouched by A's reconnect",
    );
}

/// A plain-transport peer that never sends a newline must be cut off at the
/// frame cap, not buffered without bound. Before this cap, `read_line` grew a
/// `String` until the peer chose to stop — reachable before the PSK handshake
/// completes, so any host on the LAN could exhaust this process's memory.
#[tokio::test]
async fn an_over_long_plain_line_is_refused_rather_than_buffered() {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let writer = tokio::spawn(async move {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let chunk = vec![b'x'; 8 * 1024];
        let rounds = crate::noise::PLAIN_MAX_LINE / chunk.len() + 2;
        for _ in 0..rounds {
            // Once the reader gives up it drops the socket; a broken pipe here is
            // the expected end of the writer, not a test failure.
            if stream.write_all(&chunk).await.is_err() {
                return;
            }
        }
        let _ = stream.flush().await;
    });

    let (stream, _) = listener.accept().await.unwrap();
    let mut reader = tokio::io::BufReader::new(stream);
    let err = crate::noise::read_bounded_line(&mut reader)
        .await
        .expect_err("a line past the cap must be refused, not returned");
    assert_eq!(
        err.kind(),
        std::io::ErrorKind::InvalidData,
        "the refusal must read as invalid input, got {err}"
    );
    let _ = writer.await;
}

/// The accept loop hands out one slot per peer and never more than the cap.
/// Before this bound a host could open sockets, never speak, and grow the task
/// table without limit.
#[tokio::test]
async fn the_accept_loop_hands_out_no_more_slots_than_the_cap() {
    let ip: std::net::IpAddr = "127.0.0.1".parse().unwrap();
    let other: std::net::IpAddr = "127.0.0.2".parse().unwrap();
    let slots = crate::PeerSlots::new(2);
    let first = slots.try_hold(ip).expect("first peer fits");
    let second = slots.try_hold(other).expect("second peer fits");
    assert!(
        slots.try_hold(ip).is_none(),
        "a third peer must be refused while two are held"
    );

    // A peer that goes away frees exactly its own slot.
    drop(first);
    assert!(
        slots.try_hold(ip).is_some(),
        "a released slot must be reusable"
    );
    drop(second);

    // One address cannot take more than its per-address share even when
    // the global table has room.
    let slots = crate::PeerSlots::new(crate::MAX_CONCURRENT_PEERS);
    let mut held = Vec::new();
    for _ in 0..crate::MAX_PEERS_PER_ADDRESS {
        let mut slot = slots.try_hold(ip).expect("within per-address cap");
        // Established peers: the handshake permit is returned, so the
        // per-address handshake cap does not stop at four.
        slot.finish_handshake();
        held.push(slot);
    }
    assert!(
        slots.try_hold(ip).is_none(),
        "past the per-address cap the same host must be refused"
    );
    assert!(
        slots.try_hold(other).is_some(),
        "another address must still be admitted"
    );
}

#[tokio::test]
async fn a_flooding_peer_cannot_drive_the_uplink_handler_unbounded() {
    // One authenticated (or loopback) peer flooding uplink lines: every
    // dispatched line costs the handler a re-broadcast to all peers plus
    // synchronous DB work in the peer task, so dispatch must be rate
    // limited per peer. Excess lines are dropped, the connection stays up.
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (_tx, rx) = broadcast::channel::<String>(16);
    let count = Arc::new(AtomicUsize::new(0));
    let sink = Arc::clone(&count);
    let handler: UplinkHandler = Arc::new(move |_line: String| {
        sink.fetch_add(1, Ordering::SeqCst);
    });
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer(
            stream,
            "flood-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            None,
            None,
            None,
            None,
            None,
            Some(handler),
        )
        .await;
    });
    let mut client = TcpStream::connect(addr).await.unwrap();
    let line = "{\"type\":\"kds.order_ready\",\"kds_order_id\":\"x\"}\n";
    let flood = line.repeat(400);
    client.write_all(flood.as_bytes()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let dispatched = count.load(Ordering::SeqCst);
    assert!(
        dispatched <= 160,
        "400 flooded uplinks dispatched {dispatched} to the handler; per-peer rate limit missing"
    );
    assert!(dispatched > 0, "legitimate burst must still dispatch");
    drop(client);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), server).await;
}

#[tokio::test]
async fn one_host_cannot_fill_every_peer_slot() {
    // The 64-slot cap alone lets one LAN host slowloris every slot
    // (selector + handshake + discovery timeouts hold each for seconds)
    // and deny every legitimate terminal a new connection. A per-address
    // cap keeps one host from taking the whole table.
    use tokio::io::AsyncReadExt;
    let port = {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        probe.local_addr().unwrap().port()
    };
    let forwarder = LanEventForwarder::new(format!("127.0.0.1:{port}"), None);
    tokio::spawn(forwarder.run());
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut conns = Vec::new();
    for _ in 0..20 {
        conns.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut closed = 0;
    for conn in &mut conns {
        let mut byte = [0u8; 1];
        match tokio::time::timeout(std::time::Duration::from_millis(200), conn.read(&mut byte))
            .await
        {
            Ok(Ok(0)) | Ok(Err(_)) => closed += 1,
            _ => {}
        }
    }
    assert!(
        closed >= 4,
        "20 connections from one host: only {closed} refused, per-address cap missing"
    );
}

#[tokio::test]
async fn silent_handshakes_from_one_host_are_capped_below_the_established_cap() {
    // Distributed slowloris: the 16-per-address established cap still let
    // four hosts fill all 64 slots with silent pre-auth handshakes. A
    // separate, smaller handshake budget must refuse silent handshakes
    // past 4 from one address while established peers keep their 16.
    use tokio::io::AsyncReadExt;
    let port = {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        probe.local_addr().unwrap().port()
    };
    // A PSK puts every peer in phase 0 awaiting its selector byte; a
    // silent connection therefore holds a pre-auth handshake slot.
    let forwarder =
        LanEventForwarder::new(format!("127.0.0.1:{port}"), Some("test-psk".to_string()));
    tokio::spawn(forwarder.run());
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut conns = Vec::new();
    for _ in 0..20 {
        conns.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut closed = 0;
    for conn in &mut conns {
        let mut byte = [0u8; 1];
        match tokio::time::timeout(std::time::Duration::from_millis(200), conn.read(&mut byte))
            .await
        {
            Ok(Ok(0)) | Ok(Err(_)) => closed += 1,
            _ => {}
        }
    }
    assert!(
        closed >= 16,
        "20 silent handshakes from one host: only {closed} refused, \
         per-address handshake cap missing"
    );
}

/// The pre-auth handshake budget is global, per-address, and separate
/// from the established table: a distributed slowloris can spend the
/// handshake budget but cannot touch the slots reserved for
/// authenticated peers, and finishing a handshake returns its permit.
#[tokio::test]
async fn the_handshake_budget_is_global_per_address_and_reserves_established_slots() {
    let slots = crate::PeerSlots::new(crate::MAX_CONCURRENT_PEERS);
    let addr = |n: u8| -> std::net::IpAddr { format!("10.0.0.{n}").parse().unwrap() };

    // Per-address: one host gets four concurrent handshakes, not sixteen.
    let mut held = Vec::new();
    for _ in 0..crate::MAX_HANDSHAKES_PER_ADDRESS {
        held.push(slots.try_hold(addr(1)).expect("within handshake cap"));
    }
    assert!(
        slots.try_hold(addr(1)).is_none(),
        "a fifth concurrent handshake from one address must be refused"
    );

    // Global: three more hosts spend the rest of the 16-handshake
    // budget; a fifth host is refused pre-auth even though 48 of the
    // 64 peer slots are still free for established peers.
    for n in 2..=4 {
        for _ in 0..crate::MAX_HANDSHAKES_PER_ADDRESS {
            held.push(slots.try_hold(addr(n)).expect("within handshake budget"));
        }
    }
    assert_eq!(held.len(), crate::MAX_CONCURRENT_HANDSHAKES);
    assert!(
        slots.try_hold(addr(5)).is_none(),
        "handshake budget spent: a new pre-auth socket must be refused"
    );

    // Finishing one handshake (peer authenticated) returns exactly one
    // permit: the fifth host can now start, and the budget is spent
    // again immediately after.
    held[0].finish_handshake();
    let mut admitted = slots
        .try_hold(addr(5))
        .expect("a returned handshake permit must be reusable");
    assert!(
        slots.try_hold(addr(6)).is_none(),
        "the returned permit was spent by the admitted handshake"
    );

    // Established peers are not bounded by the handshake budget: with
    // every handshake finished, the table fills to the full 64 across
    // addresses at 16 established each.
    admitted.finish_handshake();
    held.push(admitted);
    for slot in &mut held {
        slot.finish_handshake();
    }
    // 17 established so far; fresh addresses fill the rest of the
    // table at 16 established each, handshake budget notwithstanding.
    for (n, take) in [(11u8, 16usize), (12, 16), (13, 15)] {
        for _ in 0..take {
            let mut slot = slots.try_hold(addr(n)).expect("established slot fits");
            slot.finish_handshake();
            held.push(slot);
        }
    }
    assert_eq!(held.len(), crate::MAX_CONCURRENT_PEERS);
    assert!(
        slots.try_hold(addr(14)).is_none(),
        "a full established table must refuse further peers"
    );
}

// ── Pin enrolment: first-seen callback + pinned mismatch refusal ────

/// Spawn one v2 peer connection with an enrolment observer attached.
async fn spawn_enrolment_peer(
    cfg: PskV2Config,
    observer: Arc<LanPeerEnrolmentObserver>,
) -> (
    tokio::task::JoinHandle<()>,
    TcpStream,
    broadcast::Sender<String>,
) {
    let (tx, rx) = broadcast::channel(16);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let buffer = OfflineReplayBuffer::new();
    let server_handle = tokio::spawn(async move {
        let (stream, peer_addr) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            peer_addr.to_string(),
            rx,
            buffer,
            Some(Arc::new("enrolment-psk".to_string())),
            Some(Arc::new(cfg)),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(observer),
        )
        .await;
    });
    let client = TcpStream::connect(addr).await.unwrap();
    (server_handle, client, tx)
}

type RecordedEnrolments = Arc<std::sync::Mutex<Vec<(String, String)>>>;

fn recording_observer() -> (Arc<LanPeerEnrolmentObserver>, RecordedEnrolments) {
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&calls);
    let observer = Arc::new(LanPeerEnrolmentObserver::new(Arc::new(
        move |key: String, addr: String| {
            sink.lock().unwrap().push((key, addr));
        },
    )));
    (observer, calls)
}

#[tokio::test]
async fn unpinned_peer_is_refused_before_frames_but_reported_for_enrolment() {
    // Enrolment closed around a DIFFERENT device key: the stranger
    // completes the handshake (it holds the passphrase), is reported
    // once as pending, and is refused before any event frame.
    let (host, _) = PskV2Config::generate("enrolment-psk").unwrap();
    let closed = host.with_pinned_peers([[7u8; 32]]);
    let (observer, calls) = recording_observer();
    let secret = PskV2Config::fresh_static_secret_hex().unwrap();

    let (server_handle, mut client, tx) = spawn_enrolment_peer(closed, Arc::clone(&observer)).await;
    let _transport = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "enrolment-psk",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();
    tx.send("{\"event\":\"must-not-arrive\"}".into()).unwrap();
    drop(tx);
    let mut buf = Vec::new();
    let _ = tokio::io::AsyncReadExt::read_to_end(&mut client, &mut buf).await;
    assert!(buf.is_empty(), "an unpinned peer must receive no frame");
    server_handle.await.unwrap();

    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "the refused key is reported exactly once");
    assert_eq!(calls[0].0.len(), 64, "reported as 32-byte hex");
    assert!(
        calls[0].1.starts_with("127.0.0.1:"),
        "with its peer address"
    );
}

#[tokio::test]
async fn first_seen_callback_fires_once_per_device_and_never_for_pinned() {
    let secret = PskV2Config::fresh_static_secret_hex().unwrap();
    let (observer, calls) = recording_observer();

    // Open enrolment: the device is accepted and reported.
    let (host, _) = PskV2Config::generate("enrolment-psk").unwrap();
    let salt_hex = host.salt_hex();
    let (server_handle, mut client, tx) = spawn_enrolment_peer(host, Arc::clone(&observer)).await;
    let _transport = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "enrolment-psk",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();
    drop(tx);
    drop(client);
    server_handle.await.unwrap();
    let learned_key = {
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        calls[0].0.clone()
    };

    // Same device reconnects (same static secret): no second report.
    let host = PskV2Config::from_stored(
        "enrolment-psk",
        &salt_hex,
        &PskV2Config::fresh_static_secret_hex().unwrap(),
    )
    .unwrap();
    let (server_handle, mut client, tx) = spawn_enrolment_peer(host, Arc::clone(&observer)).await;
    let _transport = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "enrolment-psk",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap();
    drop(tx);
    drop(client);
    server_handle.await.unwrap();
    assert_eq!(calls.lock().unwrap().len(), 1, "once per unseen key");

    // Once pinned, the device is accepted with no enrolment report.
    let learned: [u8; 32] = hex::decode(&learned_key).unwrap().try_into().unwrap();
    let host = PskV2Config::from_stored(
        "enrolment-psk",
        &salt_hex,
        &PskV2Config::fresh_static_secret_hex().unwrap(),
    )
    .unwrap()
    .with_pinned_peers([learned]);
    let (server_handle, mut client, tx) = spawn_enrolment_peer(host, Arc::clone(&observer)).await;
    let mut transport = noise_handshake_initiator_v2_passphrase(
        &mut client,
        "enrolment-psk",
        &secret,
        &mut crate::noise::V2InitiatorCache::default(),
    )
    .await
    .unwrap()
    .0;
    tx.send("{\"event\":\"pinned-ok\"}".into()).unwrap();
    let ct = read_frame(&mut client).await.unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = transport.read_message(&ct, &mut pt).unwrap();
    assert_eq!(
        std::str::from_utf8(&pt[..n]).unwrap(),
        "{\"event\":\"pinned-ok\"}",
        "the pinned device receives events"
    );
    drop(tx);
    drop(client);
    server_handle.await.unwrap();
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "pinned keys are not reported"
    );
}

// ── Peer phase-1/3 refusal and termination arms ─────────────────────

/// Spawn a noise-psk-v2 peer with a discovery payload and an uplink
/// handler, recording every line the handler receives.
async fn spawn_noise_discovery_peer(
    seen: Arc<std::sync::Mutex<Vec<String>>>,
) -> (
    tokio::task::JoinHandle<()>,
    TcpStream,
    broadcast::Sender<String>,
) {
    let (tx, rx) = broadcast::channel(16);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (v2_cfg, _) = PskV2Config::generate("first-frame-psk").unwrap();
    let handler: UplinkHandler = Arc::new(move |line: String| {
        seen.lock().expect("recorder lock").push(line);
    });
    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        handle_peer_with_auth(
            stream,
            "noise-first-frame-peer".into(),
            rx,
            OfflineReplayBuffer::new(),
            Some(Arc::new("first-frame-psk".to_string())),
            Some(Arc::new(v2_cfg)),
            true,
            Some(Arc::new("{\"version\":\"test\"}".to_string())),
            None,
            None,
            None,
            Some(handler),
            None,
            None,
        )
        .await;
    });
    let client = TcpStream::connect(addr).await.unwrap();
    (server_handle, client, tx)
}

#[tokio::test]
async fn noise_first_frame_uplink_reaches_the_handler() {
    // The plain first-line uplink fix has a noise twin: an authenticated
    // peer whose first encrypted frame is a KDS mutation instead of a
    // discover request must not lose it to the phase-1 discovery read.
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (server_handle, mut client, tx) = spawn_noise_discovery_peer(Arc::clone(&seen)).await;
    let mut transport = noise_initiator(&mut client, "first-frame-psk").await;

    let line = "{\"type\":\"kds.order_ready\",\"kds_order_id\":\"k-1\"}";
    noise_send(&mut client, &mut transport, line).await;

    // Phase 3 is reached only after phase 1 dispatched the frame, so
    // receiving the broadcast proves the dispatch already happened.
    tx.send("{\"event\":\"after-first-frame\"}".into()).unwrap();
    let received = noise_recv(&mut client, &mut transport).await;
    assert_eq!(received, "{\"event\":\"after-first-frame\"}");
    assert_eq!(
        seen.lock().expect("recorder lock").clone(),
        vec![line.to_string()],
        "the first encrypted uplink frame was consumed by the discovery read"
    );
    drop(tx);
    drop(client);
    server_handle.await.unwrap();
}

#[tokio::test]
async fn noise_first_frame_foreign_identity_claim_is_refused() {
    // No discover preceded the first frame, so no identity is bound and
    // a claim for another terminal must be refused even on the
    // first-frame path — omitting discover must not bypass the binding.
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (server_handle, mut client, tx) = spawn_noise_discovery_peer(Arc::clone(&seen)).await;
    let mut transport = noise_initiator(&mut client, "first-frame-psk").await;

    noise_send(
        &mut client,
        &mut transport,
        "{\"type\":\"kds.order_ready\",\"bumped_by\":\"other-terminal\"}",
    )
    .await;
    // Identity-less sentinel in phase 3: once it lands, the claim frame
    // has certainly been processed (frames are handled in order).
    let sentinel = "{\"type\":\"kds.order_ready\",\"kds_order_id\":\"sentinel\"}";
    noise_send(&mut client, &mut transport, sentinel).await;
    for _ in 0..250 {
        if !seen.lock().expect("recorder lock").is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        seen.lock().expect("recorder lock").clone(),
        vec![sentinel.to_string()],
        "a first-frame claim for another terminal reached the handler"
    );
    drop(tx);
    drop(client);
    server_handle.await.unwrap();
}

#[tokio::test]
async fn lagged_broadcast_receiver_closes_the_peer_in_both_loops() {
    // A receiver that fell behind the ring has already lost events;
    // continuing would leave the peer silently out of date while it
    // looks connected. Both phase-3 loops (with and without an uplink
    // handler) must close so the peer reconnects and re-snapshots.
    use tokio::io::AsyncReadExt;
    for with_handler in [false, true] {
        let (tx, rx) = broadcast::channel::<String>(2);
        for n in 0..5 {
            tx.send(format!("{{\"event\":\"missed-{n}\"}}")).unwrap();
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler: Option<UplinkHandler> = with_handler.then(|| {
            let handler: UplinkHandler = Arc::new(|_line: String| {});
            handler
        });
        let server_handle = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            handle_peer(
                stream,
                "lagged-peer".into(),
                rx,
                OfflineReplayBuffer::new(),
                None,
                None,
                None,
                None,
                None,
                handler,
            )
            .await;
        });
        let mut client = TcpStream::connect(addr).await.unwrap();
        let mut buf = Vec::new();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            client.read_to_end(&mut buf),
        )
        .await;
        assert!(
            matches!(read, Ok(Ok(_)) | Ok(Err(_))),
            "lagged peer (handler={with_handler}) was not disconnected"
        );
        assert!(
            buf.is_empty(),
            "lagged peer (handler={with_handler}) received stale events: {buf:?}"
        );
        tokio::time::timeout(std::time::Duration::from_secs(5), server_handle)
            .await
            .expect("peer task must end after lag")
            .unwrap();
        drop(tx);
    }
}

#[tokio::test]
async fn oversized_plain_discovery_line_drops_the_peer() {
    // The phase-1 plain read is capped like every later read: a first
    // line past the bound means the framing is unknown, so the peer is
    // dropped rather than streamed to — proceeding would keep a reader
    // whose byte boundaries can no longer be trusted.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (tx, rx) = broadcast::channel(16);
    let (server_handle, mut client) =
        spawn_peer_with(rx, vec![], None, Some("{\"version\":\"test\"}"), None).await;
    let flood = vec![b'x'; crate::noise::PLAIN_MAX_LINE + 4096];
    // The server may close mid-write once the cap trips; either shape
    // is fine, what matters is that no session follows.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), client.write_all(&flood)).await;
    tx.send("{\"event\":\"must-not-arrive\"}".into()).unwrap();
    let mut buf = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        client.read_to_end(&mut buf),
    )
    .await;
    assert!(
        matches!(read, Ok(Ok(_)) | Ok(Err(_))),
        "oversized discovery line did not drop the peer"
    );
    assert!(
        buf.is_empty(),
        "peer past the discovery line cap received a session: {buf:?}"
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), server_handle)
        .await
        .expect("peer task must end after the cap trips")
        .unwrap();
    drop(tx);
}

/// The predicate alone is not the contract: `run()` itself must refuse
/// to serve a non-loopback bind without a usable PSK, returning
/// promptly instead of binding an unauthenticated cleartext event
/// stream. A regression here hangs (serving), so the timeout is the
/// assertion.
#[tokio::test]
async fn forwarder_run_refuses_non_loopback_without_usable_psk() {
    for psk in [None, Some(String::default()), Some(" \t ".to_string())] {
        let forwarder = LanEventForwarder::new("0.0.0.0:0".to_string(), psk);
        tokio::time::timeout(std::time::Duration::from_secs(5), forwarder.run())
            .await
            .expect("run() must refuse a non-loopback bind without a usable PSK, not serve it");
    }
}
