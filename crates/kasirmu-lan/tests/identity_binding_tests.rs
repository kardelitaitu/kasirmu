//! G2 LAN hardening: no cleartext PSK hello, and a peer may only claim
//! the terminal identity it bound at discover time.
//!
//! The shop PSK is a trusted-shop boundary (every holder is a shop
//! terminal), but inside that boundary one terminal must not be able to
//! release another terminal's table lease or drive KDS/CRDT events
//! under another terminal's id.

use std::sync::Arc;
use std::time::Duration;

use kasirmu_lan::{LanClientConfig, LanEvent, LanEventForwarder, start_lan_client};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const PSK: &str = "identity-binding-psk";

fn free_addr() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("probe bind");
    format!(
        "127.0.0.1:{}",
        listener.local_addr().expect("probe addr").port()
    )
}

async fn spawn_forwarder() -> (
    String,
    kasirmu_lan::LanForwarderHandle,
    tokio::sync::mpsc::Receiver<String>,
) {
    let addr = free_addr();
    let (uplink_tx, uplink_rx) = tokio::sync::mpsc::channel(32);
    let discovery = serde_json::json!({
        "restaurant_pos_id": "pos-1",
        "devices": [],
        "version": "test",
        "transports": ["noise-psk-v1"],
    })
    .to_string();
    let forwarder = LanEventForwarder::new(addr.clone(), Some(PSK.to_string()))
        .with_psk_v2(kasirmu_lan::PskV2Config::generate(PSK).unwrap().0)
        .with_require_psk(true)
        .with_discovery(discovery)
        .with_uplink_handler(Arc::new(move |raw| {
            let _ = uplink_tx.try_send(raw);
        }));
    let handle = forwarder.handle();
    tokio::spawn(forwarder.run());
    tokio::time::sleep(Duration::from_millis(50)).await;
    (addr, handle, uplink_rx)
}

async fn connect_client(
    addr: &str,
    device_id: Option<&str>,
) -> (
    kasirmu_lan::LanClientHandle,
    tokio::sync::broadcast::Receiver<LanEvent>,
) {
    let (client, mut rx) = start_lan_client(LanClientConfig {
        server_addr: addr.to_string(),
        psk: Some(PSK.to_string()),
        noise_static_secret_hex: None,
        device_id: device_id.map(str::to_string),
        station_ids: vec![],
        want_queue: false,
        want_tables: false,
    });
    // Discovery receipt proves the noise handshake + discover (identity
    // binding) completed before any uplink is sent.
    let ev = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("discovery timeout")
        .expect("discovery channel");
    assert!(matches!(ev, LanEvent::Discovery(_)), "got {ev:?}");
    (client, rx)
}

#[tokio::test]
async fn cleartext_hello_with_correct_psk_is_refused() {
    let (addr, handle, _uplink_rx) = spawn_forwarder().await;
    let mut raw = TcpStream::connect(&addr).await.expect("connect");
    raw.write_all(
        format!("{{\"op\":\"hello\",\"psk\":\"{PSK}\",\"device_id\":\"term-a\"}}\n").as_bytes(),
    )
    .await
    .expect("write hello");
    handle.broadcast(r#"{"event":"must-not-arrive"}"#.to_string());

    let mut buf = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), raw.read_to_end(&mut buf)).await;
    assert!(
        read.is_ok(),
        "cleartext peer must be dropped, not held open"
    );
    assert!(
        buf.is_empty(),
        "cleartext hello peer received bytes: {}",
        String::from_utf8_lossy(&buf)
    );
}

#[tokio::test]
async fn bound_peer_cannot_act_as_another_terminal() {
    let (addr, _handle, mut uplink_rx) = spawn_forwarder().await;
    let (client, _rx) = connect_client(&addr, Some("term-a")).await;

    // Every identity-bearing uplink namespace, claiming term-b.
    for forged in [
        r#"{"type":"table.lock_released","table_id":"t1","terminal_id":"term-b","released_at":"2026-12-25T00:00:00Z"}"#,
        r#"{"type":"table.lock_acquired","table_id":"t1","terminal_id":"term-b","acquired_at":"2026-12-25T00:00:00Z"}"#,
        r#"{"type":"table.claim_requested","table_id":"t1","requester_terminal_id":"term-b","requested_at":"2026-12-25T00:00:00Z"}"#,
        r#"{"type":"kds.line_item_bumped","kds_order_id":"o1","sale_id":"s1","line_item_id":"l1","bumped_by":"term-b","occurred_at":"2026-12-25T00:00:00Z"}"#,
        r#"{"type":"crdt.delta_broadcast","batch":[],"origin_terminal_id":"term-b","occurred_at":"2026-12-25T00:00:00Z"}"#,
        // Own envelope, forged batch-item origin.
        r#"{"type":"crdt.delta_broadcast","batch":[{"origin_terminal_id":"term-b"}],"origin_terminal_id":"term-a","occurred_at":"2026-12-25T00:00:00Z"}"#,
    ] {
        client.send_async(forged.to_string()).await.expect("send");
    }
    // Sentinel: the peer acting as itself must still get through, and
    // must be the FIRST line the handler sees (forgeries dropped).
    client
        .send_async(
            r#"{"type":"table.lock_released","table_id":"t1","terminal_id":"term-a","released_at":"2026-12-25T00:01:00Z"}"#
                .to_string(),
        )
        .await
        .expect("send sentinel");

    let first = tokio::time::timeout(Duration::from_secs(5), uplink_rx.recv())
        .await
        .expect("sentinel timeout")
        .expect("uplink channel closed");
    assert!(
        first.contains(r#""terminal_id":"term-a""#),
        "forged uplink reached handler before own-identity sentinel: {first}"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        uplink_rx.try_recv().is_err(),
        "a forged uplink was dispatched after the sentinel"
    );
    client.stop();
}

#[tokio::test]
async fn bound_peer_own_identity_uplinks_are_accepted() {
    let (addr, _handle, mut uplink_rx) = spawn_forwarder().await;
    let (client, _rx) = connect_client(&addr, Some("term-a")).await;
    client
        .send_async(
            r#"{"type":"kds.line_item_bumped","kds_order_id":"o1","sale_id":"s1","line_item_id":"l1","bumped_by":"term-a","occurred_at":"2026-12-25T00:00:00Z"}"#
                .to_string(),
        )
        .await
        .expect("send kds");
    let got = tokio::time::timeout(Duration::from_secs(5), uplink_rx.recv())
        .await
        .expect("uplink timeout")
        .expect("uplink channel closed");
    assert!(got.contains("kds.line_item_bumped"), "got {got}");
    client.stop();
}

#[tokio::test]
async fn unbound_peer_cannot_claim_a_terminal_identity() {
    let (addr, _handle, mut uplink_rx) = spawn_forwarder().await;
    // No device_id at discover: the peer bound no identity, so any
    // identity claim is unverifiable and must be refused.
    let (client, _rx) = connect_client(&addr, None).await;
    client
        .send_async(
            r#"{"type":"table.lock_released","table_id":"t1","terminal_id":"term-a","released_at":"2026-12-25T00:00:00Z"}"#
                .to_string(),
        )
        .await
        .expect("send forged");
    // Identity-less sentinel still flows (trusted-shop peer).
    client
        .send_async(
            r#"{"type":"kds.order_ready","kds_order_id":"o1","sale_id":"s1","occurred_at":"2026-12-25T00:00:00Z"}"#
                .to_string(),
        )
        .await
        .expect("send sentinel");
    let first = tokio::time::timeout(Duration::from_secs(5), uplink_rx.recv())
        .await
        .expect("sentinel timeout")
        .expect("uplink channel closed");
    assert!(
        first.contains("kds.order_ready"),
        "unbound identity claim reached handler: {first}"
    );
    client.stop();
}
