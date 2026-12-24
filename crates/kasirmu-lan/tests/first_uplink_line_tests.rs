//! A peer whose FIRST line is an uplink event must not lose it. Phase 1 reads one
//! line to look for a discovery request; before this fix a non-discover line was
//! discarded, so the peer's first mutation never reached the handler.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kasirmu_lan::LanEventForwarder;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("probe bind");
    listener.local_addr().expect("probe addr").port()
}

#[tokio::test]
async fn a_first_line_uplink_event_reaches_the_handler() {
    let addr = format!("127.0.0.1:{}", free_port());
    let seen = Arc::new(AtomicUsize::new(0));
    let seen_by_handler = seen.clone();
    let forwarder = LanEventForwarder::new(addr.clone(), None)
        .with_discovery("{\"version\":\"test\"}".to_string())
        .with_uplink_handler(Arc::new(move |_raw: String| {
            seen_by_handler.fetch_add(1, Ordering::SeqCst);
        }));
    tokio::spawn(forwarder.run());

    let mut ready = false;
    for _ in 0..100 {
        if TcpStream::connect(&addr).await.is_ok() {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(ready, "the forwarder never bound {addr}");

    let mut stream = TcpStream::connect(&addr).await.expect("connect");
    // The peer's first line is an uplink mutation, not a discovery request.
    stream
        .write_all(b"{\"type\":\"crdt.delta_broadcast\",\"delta\":{\"batch\":[]}}\n")
        .await
        .expect("write the first uplink line");
    stream.flush().await.ok();

    let mut delivered = false;
    for _ in 0..100 {
        if seen.load(Ordering::SeqCst) > 0 {
            delivered = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        delivered,
        "the first uplink line was consumed by the discovery read and never dispatched"
    );
}
