use std::time::Duration;
use tokio::time::timeout;

use super::*;
use crate::table_sync::{TableStatusChanged, TableSyncEvent};
use crate::{KdsDiscoverResponse, LanEventForwarder};
use kasirmu_core::Table;

fn sample_table() -> Table {
    Table {
        id: "tbl-live".into(),
        name: "Table 5".into(),
        capacity: 2,
        pos_x: 10.0,
        pos_y: 20.0,
        shape: "circle".into(),
        width: 10.0,
        height: 10.0,
        status: "available".into(),
        active_sale_id: None,
        section: "Patio".into(),
        active: true,
        sort_order: 1,
        created_at: "2026-10-06T00:00:00Z".into(),
        updated_at: "2026-10-06T01:00:00Z".into(),
    }
}

#[test]
fn lan_event_parse_identifies_types() {
    let table_ev = TableSyncEvent::StatusChanged(TableStatusChanged {
        table: sample_table(),
        occurred_at: "2026-10-06T01:00:00Z".into(),
    });
    let table_json = serde_json::to_string(&table_ev).unwrap();

    let parsed = LanEvent::parse(&table_json);
    match parsed {
        LanEvent::Table(TableSyncEvent::StatusChanged(ev)) => {
            assert_eq!(ev.table.id, "tbl-live");
            assert_eq!(ev.occurred_at, "2026-10-06T01:00:00Z");
        }
        other => panic!("expected Table event, got {other:?}"),
    }

    let raw_json = r#"{"sale_id":"s-1","total_minor":500}"#;
    match LanEvent::parse(raw_json) {
        LanEvent::RawJson(s) => assert_eq!(s, raw_json),
        other => panic!("expected RawJson event, got {other:?}"),
    }

    // Surrounding whitespace does not demote a typed event to raw:
    // parse trims before the tag-prefix check, the same contract
    // event_station_scope pins on the delivery side. Without the
    // trim a padded table line would reach consumers as RawJson and
    // the typed table state would silently never apply.
    let padded = format!("  {table_json}\n");
    match LanEvent::parse(&padded) {
        LanEvent::Table(TableSyncEvent::StatusChanged(ev)) => {
            assert_eq!(ev.table.id, "tbl-live");
        }
        other => panic!("expected padded Table event, got {other:?}"),
    }
    match LanEvent::parse(&format!("\t{raw_json} \r")) {
        LanEvent::RawJson(s) => assert_eq!(s, raw_json, "raw payload is the trimmed line"),
        other => panic!("expected trimmed RawJson event, got {other:?}"),
    }
}

#[test]
fn lan_event_parse_duplicate_unknown_nested_name_stays_typed() {
    // A nested payload name belonging to another variant (`batch`
    // on a KDS line, `table` on a lock release, `items` on a CRDT
    // broadcast) is an unknown field on this variant: the struct
    // deserializers ignore unknown fields, duplicates included, so
    // the line stays typed. Only a repeated field the variant
    // actually carries demotes it to RawJson. (The lan_parse fuzz
    // oracle once counted all three nested names as known for
    // every tag and crashed on exactly this shape.)
    for line in [
        r#"{"type":"kds.order_placed","kds_order_id":"o1","sale_id":"s1","stations":["grill"],"items":[],"batch":[],"batc\u0068":[],"occurred_at":"2026-12-30T00:00:00Z"}"#,
        r#"{"type":"table.lock_released","table_id":"t1","terminal_id":"term-1","released_at":"2026-12-30T00:00:00Z","table":{},"tab\u006ce":{}}"#,
        r#"{"type":"crdt.delta_broadcast","origin_terminal_id":"term-1","batch":[],"items":[],"ite\u006ds":[],"occurred_at":"2026-12-30T00:00:00Z"}"#,
    ] {
        assert!(
            !matches!(LanEvent::parse(line), LanEvent::RawJson(_)),
            "duplicate unknown nested name must stay typed: {line}"
        );
    }
    let duplicate_known = r#"{"type":"kds.order_placed","kds_order_id":"o1","sale_id":"s1","items":[],"items":[],"occurred_at":"2026-12-30T00:00:00Z"}"#;
    assert!(
        matches!(LanEvent::parse(duplicate_known), LanEvent::RawJson(_)),
        "duplicate known nested field must demote to RawJson"
    );
}

#[tokio::test]
async fn lan_client_noise_connects_and_receives_table_event() {
    let port = 19181;
    let bind_addr = format!("127.0.0.1:{port}");
    let psk = "secret-passphrase";

    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.41".into(),
        transports: vec!["noise-psk-v1".into()],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    let discover_json = serde_json::to_string(&discover).unwrap();

    let forwarder = LanEventForwarder::new(bind_addr.clone(), Some(psk.into()))
        .with_psk_v2(PskV2Config::generate(psk).unwrap().0)
        .with_require_psk(true)
        .with_discovery(discover_json);
    let handle = forwarder.handle();
    tokio::spawn(forwarder.run());

    // Give server a moment to bind
    tokio::time::sleep(Duration::from_millis(50)).await;

    let config = LanClientConfig {
        server_addr: bind_addr,
        psk: Some(psk.into()),
        noise_static_secret_hex: None,
        device_id: Some("tablet-a".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };

    let (client_handle, mut event_rx) = start_lan_client(config);

    // First event should be discovery
    let first = timeout(Duration::from_secs(2), event_rx.recv())
        .await
        .expect("timed out waiting for discovery")
        .expect("channel error");

    match first {
        LanEvent::Discovery(d) => assert_eq!(d.restaurant_pos_id, "pos-1"),
        other => panic!("expected discovery event, got {other:?}"),
    }

    // Now server broadcasts a table event
    let mut table = sample_table();
    table.status = "occupied".into();
    table.active_sale_id = Some("sale-42".into());

    let status_event = TableSyncEvent::StatusChanged(TableStatusChanged {
        table: table.clone(),
        occurred_at: "2026-10-06T02:00:00Z".into(),
    });
    handle.broadcast(serde_json::to_string(&status_event).unwrap());

    let second = timeout(Duration::from_secs(2), event_rx.recv())
        .await
        .expect("timed out waiting for table event")
        .expect("channel error");

    match second {
        LanEvent::Table(TableSyncEvent::StatusChanged(ev)) => {
            assert_eq!(ev.table.status, "occupied");
            assert_eq!(ev.table.active_sale_id.as_deref(), Some("sale-42"));
        }
        other => panic!("expected Table event, got {other:?}"),
    }

    client_handle.stop();
}

#[tokio::test]
async fn lan_client_plain_connects_and_receives_event() {
    let port = 19182;
    let bind_addr = format!("127.0.0.1:{port}");

    let forwarder = LanEventForwarder::new(bind_addr.clone(), None);
    let handle = forwarder.handle();
    tokio::spawn(forwarder.run());

    tokio::time::sleep(Duration::from_millis(50)).await;

    let config = LanClientConfig {
        server_addr: bind_addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-b".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };

    let (client_handle, mut event_rx) = start_lan_client(config);

    let mut table = sample_table();
    table.status = "cleaning".into();

    let status_event = TableSyncEvent::StatusChanged(TableStatusChanged {
        table: table.clone(),
        occurred_at: "2026-10-06T03:00:00Z".into(),
    });

    // Wait a brief moment for connection to establish before broadcasting
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.broadcast(serde_json::to_string(&status_event).unwrap());

    let received = timeout(Duration::from_secs(2), event_rx.recv())
        .await
        .expect("timed out waiting for table event")
        .expect("channel error");

    match received {
        LanEvent::Table(TableSyncEvent::StatusChanged(ev)) => {
            assert_eq!(ev.table.status, "cleaning");
        }
        other => panic!("expected Table event, got {other:?}"),
    }

    client_handle.stop();
}

#[tokio::test]
async fn lan_client_sends_uplink_and_triggers_server_handler() {
    let port = 19183;
    let bind_addr = format!("127.0.0.1:{port}");
    let (uplink_received_tx, mut uplink_received_rx) = tokio::sync::mpsc::channel(10);

    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.41".into(),
        transports: vec!["noise-psk-v1".into()],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    let discover_json = serde_json::to_string(&discover).unwrap();

    let forwarder = LanEventForwarder::new(bind_addr.clone(), Some("secret-uplink".into()))
        .with_psk_v2(PskV2Config::generate("secret-uplink").unwrap().0)
        .with_require_psk(true)
        .with_discovery(discover_json)
        .with_uplink_handler(Arc::new(move |msg| {
            let _ = uplink_received_tx.try_send(msg);
        }));
    tokio::spawn(forwarder.run());

    tokio::time::sleep(Duration::from_millis(50)).await;

    let config = LanClientConfig {
        server_addr: bind_addr,
        psk: Some("secret-uplink".into()),
        noise_static_secret_hex: None,
        device_id: Some("tablet-kds".into()),
        station_ids: vec!["grill".into()],
        want_queue: false,
        want_tables: false,
    };

    let (client_handle, _event_rx) = start_lan_client(config);

    // Wait for client to connect
    tokio::time::sleep(Duration::from_millis(150)).await;

    // Send KdsLineItemBumped uplink event
    let bump_event = r#"{"type":"kds.line_item_bumped","kds_order_id":"ord-1","sale_id":"sale-1","line_item_id":"line-1","stations":["grill"],"to_status":"prepared","bumped_by":"tablet-kds","occurred_at":"2026-10-06T04:00:00Z"}"#;
    client_handle
        .send(bump_event.to_string())
        .expect("send failed");

    let received = timeout(Duration::from_secs(3), uplink_received_rx.recv())
        .await
        .expect("timed out waiting for uplink event")
        .expect("channel closed");

    assert!(received.contains("kds.line_item_bumped"));
    assert!(received.contains("prepared"));
    assert!(received.contains("tablet-kds"));

    client_handle.stop();
}

#[tokio::test]
async fn lan_client_reconnects_when_discovery_is_never_answered() {
    // A fake or wedged server that accepts and then goes silent must not
    // pin the client forever: the discovery wait is bounded, the client
    // drops the connection and redials (observed as a second accept).
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let accepts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let sink = std::sync::Arc::clone(&accepts);
    let server = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            sink.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            held.push(stream); // never answer discovery
        }
    });
    let config = LanClientConfig {
        server_addr: addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-slow".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (handle, _event_rx) = start_lan_client(config);
    let deadline = std::time::Instant::now() + Duration::from_secs(9);
    while accepts.load(std::sync::atomic::Ordering::SeqCst) < 2
        && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let seen = accepts.load(std::sync::atomic::Ordering::SeqCst);
    handle.stop();
    server.abort();
    assert!(
        seen >= 2,
        "client never redialled a silent server (accepts={seen}); discovery wait is unbounded"
    );
}

#[test]
fn lan_client_config_debug_redacts_secrets() {
    let cfg = LanClientConfig {
        server_addr: "127.0.0.1:9180".into(),
        psk: Some("psk-canary-value".into()),
        noise_static_secret_hex: Some("static-secret-canary".into()),
        device_id: Some("tablet-1".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let rendered = format!("{cfg:?}");
    assert!(!rendered.contains("psk-canary-value"), "{rendered}");
    assert!(!rendered.contains("static-secret-canary"), "{rendered}");
    assert!(rendered.contains("[redacted]"), "{rendered}");
}

#[tokio::test]
async fn first_seen_unpinned_peer_is_reported_once_per_device_key() {
    // Pin enrolment wiring: the forwarder reports a handshake-proven
    // unpinned device key through the callback exactly once, so the
    // shell can persist it as pending; the same terminal reconnecting
    // with its stable static key must not re-report (or flood the
    // pending list), while still being served.
    let port = 19184;
    let bind_addr = format!("127.0.0.1:{port}");
    let psk = "secret-enrolment";
    let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
    let sink = Arc::clone(&seen);
    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec!["noise-psk-v2".into()],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    let forwarder = LanEventForwarder::new(bind_addr.clone(), Some(psk.into()))
        .with_psk_v2(PskV2Config::generate(psk).unwrap().0)
        .with_require_psk(true)
        .with_discovery(serde_json::to_string(&discover).unwrap())
        .with_first_seen_peer_callback(Arc::new(move |key_hex, peer_addr| {
            sink.lock()
                .expect("enrolment recorder lock")
                .push((key_hex, peer_addr));
        }));
    tokio::spawn(forwarder.run());
    tokio::time::sleep(Duration::from_millis(50)).await;

    let static_secret = PskV2Config::fresh_static_secret_hex().unwrap();
    for attempt in 1..=2 {
        let config = LanClientConfig {
            server_addr: bind_addr.clone(),
            psk: Some(psk.into()),
            noise_static_secret_hex: Some(static_secret.clone()),
            device_id: Some("tablet-enrol".into()),
            station_ids: vec![],
            want_queue: false,
            want_tables: false,
        };
        let (client_handle, mut event_rx) = start_lan_client(config);
        let first = timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("timed out waiting for discovery")
            .expect("channel error");
        assert!(
            matches!(first, LanEvent::Discovery(_)),
            "attempt {attempt}: unpinned peer is still served, got {first:?}"
        );
        client_handle.stop();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let reported = seen.lock().expect("enrolment recorder lock").clone();
        assert_eq!(
            reported.len(),
            1,
            "attempt {attempt}: device key must be reported exactly once, got {reported:?}"
        );
        let (key_hex, peer_addr) = &reported[0];
        assert_eq!(key_hex.len(), 64, "reported key is 32-byte hex: {key_hex}");
        assert!(
            key_hex.chars().all(|c| c.is_ascii_hexdigit()),
            "reported key is hex: {key_hex}"
        );
        assert!(
            peer_addr.starts_with("127.0.0.1:"),
            "reported peer addr: {peer_addr}"
        );
    }
}

#[tokio::test]
async fn lan_client_retries_after_refused_connect_until_server_appears() {
    // The forwarder is usually started after the tablet: early dials are
    // refused, and the client must keep backing off and redialling rather
    // than giving up, then complete discovery once the server appears.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener); // nothing listening: dials are refused

    let config = LanClientConfig {
        server_addr: addr.clone(),
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-early".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (handle, mut event_rx) = start_lan_client(config);
    // Let several dials fail (backoff 200ms, 400ms, ...) before serving.
    tokio::time::sleep(Duration::from_millis(700)).await;

    let listener = tokio::net::TcpListener::bind(&addr).await.unwrap();
    let (stream, _) = timeout(Duration::from_secs(3), listener.accept())
        .await
        .expect("client never redialled after refused connects")
        .unwrap();
    let mut reader = tokio::io::BufReader::new(stream);
    let mut line = String::default();
    {
        use tokio::io::AsyncBufReadExt;
        timeout(Duration::from_secs(3), reader.read_line(&mut line))
            .await
            .expect("discover line timed out")
            .unwrap();
    }
    assert!(
        line.contains("\"op\":\"discover\""),
        "discover line: {line}"
    );
    assert!(line.contains("tablet-early"), "discover line: {line}");

    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec![],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    {
        use tokio::io::AsyncWriteExt;
        reader
            .get_mut()
            .write_all(format!("{}\n", serde_json::to_string(&discover).unwrap()).as_bytes())
            .await
            .unwrap();
    }
    let first = timeout(Duration::from_secs(3), event_rx.recv())
        .await
        .expect("timed out waiting for discovery after retry")
        .expect("channel error");
    assert!(
        matches!(first, LanEvent::Discovery(_)),
        "expected discovery after retry, got {first:?}"
    );
    handle.stop();
}

#[tokio::test]
async fn lan_client_stops_promptly_when_shutdown_lands_during_backoff() {
    // Shutdown must interrupt the reconnect backoff sleep, not wait it
    // out: with the server down the backoff grows to seconds, and a
    // stop() that only took effect after the sleep would keep the
    // client task (and its event channel) alive that long.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);

    let config = LanClientConfig {
        server_addr: addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-down".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (handle, mut event_rx) = start_lan_client(config);
    // Refused dials at ~0/0.2/0.6/1.4/3.0s; at 3.5s the client is inside
    // the 3.2s backoff sleep, with ~2.7s of it left.
    tokio::time::sleep(Duration::from_millis(3500)).await;
    handle.stop();
    let closed = timeout(Duration::from_secs(1), event_rx.recv()).await;
    assert!(
        matches!(closed, Ok(Err(broadcast::error::RecvError::Closed))),
        "client task must end promptly on shutdown during backoff, got {closed:?}"
    );
}

/// Failure-injection twin of `lan_client_plain_connects_and_receives_event`:
/// when the forwarder has no discovery payload configured, phase 1 never
/// answers the client's discover, so the first frame on the wire is a real
/// broadcast/replay event. The cleartext client forwards that line as an
/// event; the noise client used to consume it as the (unparseable)
/// discovery response and drop it, silently losing exactly one event per
/// (re)connect — a table lock or KDS transition the tablet then never sees
/// until some later snapshot or renewal happens to repeat it.
#[tokio::test]
async fn lan_client_noise_first_frame_event_is_not_eaten_as_discovery() {
    let port = 19187;
    let bind_addr = format!("127.0.0.1:{port}");
    let psk = "secret-first-frame";

    // The first-seen callback fires once the handshake has proved the
    // peer key, which is after the accept loop subscribed this peer to
    // the broadcast ring: broadcasting only after it fires puts the
    // event in the ring deterministically, with no sleep guessing how
    // long Argon2id took under load.
    let (seen_tx, mut seen_rx) = tokio::sync::mpsc::channel::<()>(1);
    let forwarder = LanEventForwarder::new(bind_addr.clone(), Some(psk.into()))
        .with_psk_v2(PskV2Config::generate(psk).unwrap().0)
        .with_require_psk(true)
        // Deliberately no `.with_discovery(...)`: nothing answers the
        // discover, so the broadcast below is the first frame back.
        .with_first_seen_peer_callback(Arc::new(move |_key_hex, _peer_addr| {
            let _ = seen_tx.try_send(());
        }));
    let handle = forwarder.handle();
    tokio::spawn(forwarder.run());
    tokio::time::sleep(Duration::from_millis(50)).await;

    let config = LanClientConfig {
        server_addr: bind_addr,
        psk: Some(psk.into()),
        noise_static_secret_hex: None,
        device_id: Some("tablet-first-frame".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (client_handle, mut event_rx) = start_lan_client(config);

    timeout(Duration::from_secs(10), seen_rx.recv())
        .await
        .expect("timed out waiting for the handshake to prove the peer")
        .expect("first-seen channel closed");

    let mut table = sample_table();
    table.status = "occupied".into();
    table.active_sale_id = Some("sale-first-frame".into());
    let status_event = TableSyncEvent::StatusChanged(TableStatusChanged {
        table,
        occurred_at: "2026-12-30T02:40:00Z".into(),
    });
    handle.broadcast(serde_json::to_string(&status_event).unwrap());

    let received = timeout(Duration::from_secs(8), event_rx.recv())
        .await
        .expect("first noise frame event was eaten as the discovery response")
        .expect("channel error");
    match received {
        LanEvent::Table(TableSyncEvent::StatusChanged(ev)) => {
            assert_eq!(ev.table.status, "occupied");
            assert_eq!(ev.table.active_sale_id.as_deref(), Some("sale-first-frame"));
        }
        other => panic!("expected the first-frame table event, got {other:?}"),
    }

    client_handle.stop();
}

/// The shared first-frame classifier both transports use while awaiting
/// discovery: a discovery payload stays a discovery event, a real event
/// that wins the race is delivered as itself, and heartbeat/empty
/// frames are noise. Pinning the classifier directly keeps the noise
/// and cleartext arms from drifting into different first-frame
/// behaviour again.
#[test]
fn discovery_reply_event_classifies_first_frame() {
    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec!["noise-psk-v2".into()],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    match discovery_reply_event(&serde_json::to_string(&discover).unwrap()) {
        Some(LanEvent::Discovery(d)) => assert_eq!(d.restaurant_pos_id, "pos-1"),
        other => panic!("expected discovery, got {other:?}"),
    }

    let table_ev = TableSyncEvent::StatusChanged(TableStatusChanged {
        table: sample_table(),
        occurred_at: "2026-12-30T02:40:00Z".into(),
    });
    match discovery_reply_event(&serde_json::to_string(&table_ev).unwrap()) {
        Some(LanEvent::Table(TableSyncEvent::StatusChanged(ev))) => {
            assert_eq!(ev.table.id, "tbl-live");
        }
        other => panic!("expected the table event itself, got {other:?}"),
    }

    assert!(discovery_reply_event(r#"{"type":"ping"}"#).is_none());
    assert!(discovery_reply_event("").is_none());
    assert!(discovery_reply_event("  \n ").is_none());
    match discovery_reply_event(r#"{"sale_id":"s-1"}"#) {
        Some(LanEvent::RawJson(s)) => assert_eq!(s, r#"{"sale_id":"s-1"}"#),
        other => panic!("expected raw json event, got {other:?}"),
    }
}

/// Twin of the peer-side oversized drop (3ebcfe418): an uplink line
/// past the transport cap can never be delivered — Noise cannot
/// encrypt it into one frame, and the server's bounded plain reader
/// drops the connection on it. The client must drop that one line
/// loudly and keep the session, so the line queued behind it still
/// arrives on the same connection (no second discovery). Treating
/// it as a write failure disconnects the terminal and silently
/// loses the oversized message the sender was told was queued.
async fn oversized_uplink_is_dropped_without_disconnecting(
    port: u16,
    psk: Option<&str>,
    oversized: String,
) {
    let bind_addr = format!("127.0.0.1:{port}");
    let (uplink_tx, mut uplink_rx) = tokio::sync::mpsc::channel(10);
    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec![],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    let mut forwarder = LanEventForwarder::new(bind_addr.clone(), psk.map(str::to_string))
        .with_discovery(serde_json::to_string(&discover).unwrap())
        .with_uplink_handler(Arc::new(move |msg| {
            let _ = uplink_tx.try_send(msg);
        }));
    if let Some(psk) = psk {
        forwarder = forwarder
            .with_psk_v2(PskV2Config::generate(psk).unwrap().0)
            .with_require_psk(true);
    }
    tokio::spawn(forwarder.run());
    tokio::time::sleep(Duration::from_millis(50)).await;

    let config = LanClientConfig {
        server_addr: bind_addr,
        psk: psk.map(str::to_string),
        noise_static_secret_hex: None,
        device_id: Some("tablet-oversized".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (client_handle, mut event_rx) = start_lan_client(config);
    let first = timeout(Duration::from_secs(8), event_rx.recv())
        .await
        .expect("timed out waiting for discovery")
        .expect("channel error");
    assert!(matches!(first, LanEvent::Discovery(_)), "got {first:?}");

    client_handle.send(oversized).expect("queue oversized");
    client_handle
        .send(r#"{"type":"kds.after_oversized"}"#.to_string())
        .expect("queue after");

    let received = timeout(Duration::from_secs(8), uplink_rx.recv())
        .await
        .expect("line behind the oversized uplink never arrived")
        .expect("uplink channel closed");
    assert_eq!(received, r#"{"type":"kds.after_oversized"}"#);
    // Same connection: a disconnect/reconnect would have queued a
    // second discovery before the surviving line could be sent.
    assert!(
        matches!(
            event_rx.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ),
        "oversized uplink disconnected the client (second discovery queued)"
    );
    client_handle.stop();
}

#[tokio::test]
async fn oversized_noise_uplink_is_dropped_without_disconnecting() {
    // One byte past the Noise plaintext cap (frame cap minus tag).
    let oversized = "x".repeat(crate::noise::NOISE_MAX_FRAME - 15);
    oversized_uplink_is_dropped_without_disconnecting(19188, Some("secret-oversized"), oversized)
        .await;
}

/// Boundary twin of the oversized drop: an uplink of exactly the
/// Noise plaintext cap (`NOISE_MAX_FRAME - 16`) is deliverable and
/// must be sent, not dropped with the oversized lines. Mutation pin
/// (2026-12-31): `>` -> `>=` on the client Noise uplink cap survived
/// the suite before the exact cap was asserted end to end.
#[tokio::test]
async fn noise_uplink_exactly_at_the_plaintext_cap_is_delivered() {
    let cap = crate::noise::NOISE_MAX_FRAME - 16;
    // A JSON object (identity-claim-free, so the peer dispatches it)
    // padded to exactly the cap.
    // Only kds./table./crdt.-prefixed lines dispatch to the uplink
    // handler, so the padding rides a kds. line.
    let overhead = r#"{"type":"kds.pad","pad":""}"#.len();
    let at_cap = format!(
        r#"{{"type":"kds.pad","pad":"{}"}}"#,
        "x".repeat(cap - overhead)
    );
    assert_eq!(at_cap.len(), cap);

    let bind_addr = "127.0.0.1:19190".to_string();
    let (uplink_tx, mut uplink_rx) = tokio::sync::mpsc::channel(10);
    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec![],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    let psk = "secret-at-cap";
    let forwarder = LanEventForwarder::new(bind_addr.clone(), Some(psk.to_string()))
        .with_discovery(serde_json::to_string(&discover).unwrap())
        .with_uplink_handler(Arc::new(move |msg| {
            let _ = uplink_tx.try_send(msg);
        }))
        .with_psk_v2(PskV2Config::generate(psk).unwrap().0)
        .with_require_psk(true);
    tokio::spawn(forwarder.run());
    tokio::time::sleep(Duration::from_millis(50)).await;

    let config = LanClientConfig {
        server_addr: bind_addr,
        psk: Some(psk.to_string()),
        noise_static_secret_hex: None,
        device_id: Some("tablet-at-cap".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (client_handle, mut event_rx) = start_lan_client(config);
    let first = timeout(Duration::from_secs(8), event_rx.recv())
        .await
        .expect("timed out waiting for discovery")
        .expect("channel error");
    assert!(matches!(first, LanEvent::Discovery(_)), "got {first:?}");

    client_handle.send(at_cap.clone()).expect("queue at-cap");
    let received = timeout(Duration::from_secs(8), uplink_rx.recv())
        .await
        .expect("uplink exactly at the Noise cap never arrived")
        .expect("uplink channel closed");
    assert_eq!(received, at_cap);
    client_handle.stop();
}

/// Only a connection that proved itself (discovery answered) earns a
/// backoff reset, and it must actually get one: after repeated
/// established sessions drop, the redial delay stays at the initial
/// 200ms instead of doubling per drop. Mutation pin (2026-12-31):
/// inverting the established check survived the suite. Margins are
/// wide (asserted under 900ms against a 200ms reset delay; the
/// mutant's fourth redial waits 1600ms).
#[tokio::test]
async fn established_sessions_reset_the_reconnect_backoff() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = LanClientConfig {
        server_addr: addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-backoff".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (handle, _event_rx) = start_lan_client(config);
    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec![],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    let response = format!("{}\n", serde_json::to_string(&discover).unwrap());

    let mut last_drop: Option<std::time::Instant> = None;
    let mut redial_delays = Vec::new();
    for _ in 0..5 {
        let (stream, _) = timeout(Duration::from_secs(5), listener.accept())
            .await
            .expect("client never redialled")
            .unwrap();
        if let Some(dropped) = last_drop {
            redial_delays.push(dropped.elapsed());
        }
        let mut reader = tokio::io::BufReader::new(stream);
        let mut line = String::default();
        timeout(Duration::from_secs(3), reader.read_line(&mut line))
            .await
            .expect("discover line timed out")
            .unwrap();
        reader
            .get_mut()
            .write_all(response.as_bytes())
            .await
            .unwrap();
        // Let the client read the discovery answer (that is what
        // marks the session established) before dropping it.
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(reader);
        last_drop = Some(std::time::Instant::now());
    }
    handle.stop();
    assert_eq!(redial_delays.len(), 4, "four redials measured");
    assert!(
        redial_delays[3] < Duration::from_millis(900),
        "fourth redial after established sessions took {:?}; \
         backoff was not reset (delays: {redial_delays:?})",
        redial_delays[3]
    );
}

#[tokio::test]
async fn oversized_plain_uplink_is_dropped_without_disconnecting() {
    // The appended newline counts against the bounded reader's cap,
    // so a line this long can never be read by the server.
    let oversized = "x".repeat(crate::noise::PLAIN_MAX_LINE);
    oversized_uplink_is_dropped_without_disconnecting(19189, None, oversized).await;
}

/// Residual of the oversized-uplink fix: the discover message itself
/// was built verbatim from config. An oversized `device_id` or a long
/// `station_ids` list made a discover past both transport caps —
/// Noise `write_message` refused it and the plain bounded reader
/// dropped the connection — so every reconnect replayed the same
/// undeliverable discover and the terminal never established a
/// session. The peer also binds at most a 128-byte device id and the
/// first 64 station ids of at most 128 bytes each
/// (`subscription_from_discover`), so anything past those caps was
/// silently unbound even when the line fit. The client must send
/// exactly what the peer can bind: oversized identity dropped (not
/// truncated — truncation could collide two devices), oversized
/// station entries dropped before the 64-entry cap.
#[tokio::test]
async fn oversized_discover_is_normalised_to_what_the_peer_binds() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();

    let mut station_ids = vec!["s".repeat(129)];
    station_ids.extend((0..100).map(|i| format!("station-{i}")));
    let config = LanClientConfig {
        server_addr: addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("d".repeat(crate::noise::PLAIN_MAX_LINE)),
        station_ids,
        want_queue: true,
        want_tables: false,
    };
    let (handle, mut event_rx) = start_lan_client(config);

    let (stream, _) = timeout(Duration::from_secs(3), listener.accept())
        .await
        .expect("client never dialled")
        .unwrap();
    let mut reader = tokio::io::BufReader::new(stream);
    let mut line = String::default();
    {
        use tokio::io::AsyncBufReadExt;
        timeout(Duration::from_secs(3), reader.read_line(&mut line))
            .await
            .expect("discover line timed out")
            .unwrap();
    }
    assert!(
        line.len() < crate::noise::PLAIN_MAX_LINE,
        "discover line of {} bytes can never be read by the peer",
        line.len()
    );
    let sent: serde_json::Value = serde_json::from_str(line.trim()).expect("discover line is JSON");
    assert_eq!(sent["op"], "discover");
    assert_eq!(sent["want_queue"], true);
    assert!(
        sent["device_id"].is_null(),
        "oversized device_id must be dropped, not sent: {}",
        sent["device_id"]
    );
    let stations: Vec<&str> = sent["station_ids"]
        .as_array()
        .expect("station_ids array")
        .iter()
        .map(|v| v.as_str().expect("station id string"))
        .collect();
    let expected: Vec<String> = (0..64).map(|i| format!("station-{i}")).collect();
    assert_eq!(stations, expected);

    let discover = KdsDiscoverResponse {
        restaurant_pos_id: "pos-1".into(),
        devices: vec![],
        version: "0.0.44".into(),
        transports: vec![],
        active_queue: None,
        table_states: None,
        active_leases: None,
    };
    {
        use tokio::io::AsyncWriteExt;
        reader
            .get_mut()
            .write_all(format!("{}\n", serde_json::to_string(&discover).unwrap()).as_bytes())
            .await
            .unwrap();
    }
    let first = timeout(Duration::from_secs(3), event_rx.recv())
        .await
        .expect("timed out waiting for discovery")
        .expect("channel error");
    assert!(
        matches!(first, LanEvent::Discovery(_)),
        "expected discovery, got {first:?}"
    );
    handle.stop();
}

/// Boundary pin for `build_discover_str`: ids exactly at the peer
/// caps bind and must be sent verbatim; one byte past, or empty,
/// must not be sent at all.
#[test]
fn discover_caps_are_inclusive_at_the_peer_limits() {
    let at_cap_device = "d".repeat(crate::peer::MAX_DEVICE_ID_LEN);
    let at_cap_station = "s".repeat(crate::peer::MAX_STATION_ID_LEN);
    let mut station_ids = vec![at_cap_station.clone(), String::default()];
    station_ids.extend((0..crate::peer::MAX_STATION_IDS).map(|i| format!("station-{i}")));
    let config = LanClientConfig {
        server_addr: "127.0.0.1:1".into(),
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some(at_cap_device.clone()),
        station_ids,
        want_queue: false,
        want_tables: true,
    };
    let sent: serde_json::Value =
        serde_json::from_str(&build_discover_str(&config)).expect("discover JSON");
    assert_eq!(sent["device_id"], at_cap_device);
    assert_eq!(sent["want_tables"], true);
    assert_eq!(
        sent["want_queue"], false,
        "want_queue must be sent as configured, not opted in by default"
    );
    let stations = sent["station_ids"].as_array().expect("station_ids array");
    assert_eq!(stations.len(), crate::peer::MAX_STATION_IDS);
    assert_eq!(stations[0], at_cap_station);
    assert_eq!(
        stations[crate::peer::MAX_STATION_IDS - 1],
        format!("station-{}", crate::peer::MAX_STATION_IDS - 2)
    );

    let past_cap = LanClientConfig {
        device_id: Some("d".repeat(crate::peer::MAX_DEVICE_ID_LEN + 1)),
        station_ids: vec!["s".repeat(crate::peer::MAX_STATION_ID_LEN + 1)],
        ..config
    };
    let sent: serde_json::Value =
        serde_json::from_str(&build_discover_str(&past_cap)).expect("discover JSON");
    assert!(sent["device_id"].is_null(), "past-cap device_id sent");
    assert_eq!(sent["station_ids"].as_array().map(Vec::len), Some(0));

    let queue_opt_in = LanClientConfig {
        want_queue: true,
        want_tables: false,
        ..past_cap.clone()
    };
    let sent: serde_json::Value =
        serde_json::from_str(&build_discover_str(&queue_opt_in)).expect("discover JSON");
    assert_eq!(sent["want_queue"], true);
    assert_eq!(sent["want_tables"], false);

    let empty = LanClientConfig {
        device_id: Some(String::default()),
        station_ids: vec![],
        ..past_cap
    };
    let sent: serde_json::Value =
        serde_json::from_str(&build_discover_str(&empty)).expect("discover JSON");
    assert!(sent["device_id"].is_null(), "empty device_id sent");
}

/// Dropping every handle clone without `stop()` must end the client:
/// the watch sender is gone, so `changed()` answers `Err` immediately
/// and forever. Treating that as "no shutdown" left the biased
/// select spinning on the always-ready shutdown arm, starving the
/// read arm — the terminal stopped receiving events and burned a
/// core while the socket stayed open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_last_client_handle_disconnects_instead_of_spinning() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let (eof_tx, eof_rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept client");
        let mut reader = BufReader::new(stream);
        let mut discover = String::default();
        reader
            .read_line(&mut discover)
            .await
            .expect("read discover");
        assert!(discover.contains("\"op\":\"discover\""), "got {discover}");
        reader
            .get_mut()
            .write_all(
                b"{\"restaurant_pos_id\":\"pos-1\",\"devices\":[],\"version\":\"0.0.44\",\"transports\":[\"noise-psk-v2\"]}\n",
            )
            .await
            .expect("write discovery");
        // The client must close the socket once its last handle is
        // dropped; report EOF (or a reset) to the test body.
        let mut buf = [0u8; 64];
        loop {
            match tokio::io::AsyncReadExt::read(&mut reader, &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        let _ = eof_tx.send(());
    });

    let config = LanClientConfig {
        server_addr: addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-drop".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (handle, mut event_rx) = start_lan_client(config);
    let first = timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("timed out waiting for discovery")
        .expect("channel error");
    assert!(
        matches!(first, LanEvent::Discovery(_)),
        "expected discovery, got {first:?}"
    );

    drop(handle);
    timeout(Duration::from_secs(5), eof_rx)
        .await
        .expect("client kept the socket open after its last handle was dropped")
        .expect("server task died before reporting EOF");
}

/// Twin of the drop test above for the reconnect backoff: dropping
/// the last handle while the client sleeps between refused dials
/// must end the task, not fall through the always-ready `Err` arm
/// and redial forever with no backoff.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_last_client_handle_during_backoff_ends_the_client() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);

    let config = LanClientConfig {
        server_addr: addr,
        psk: None,
        noise_static_secret_hex: None,
        device_id: Some("tablet-down-drop".into()),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    };
    let (handle, mut event_rx) = start_lan_client(config);
    // Refused dials at ~0/0.2/0.6s; at 0.7s the client is inside a
    // backoff sleep (or between dials — either path must end it).
    tokio::time::sleep(Duration::from_millis(700)).await;
    drop(handle);
    let closed = timeout(Duration::from_secs(2), event_rx.recv()).await;
    assert!(
        matches!(closed, Ok(Err(broadcast::error::RecvError::Closed))),
        "client task must end when its last handle drops during backoff, got {closed:?}"
    );
}
