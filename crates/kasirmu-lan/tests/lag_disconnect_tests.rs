//! A peer that falls behind the broadcast channel must be disconnected, not
//! silently skipped. The ring buffer has already overwritten what it missed, so
//! the only correct recovery is a reconnect, which re-snapshots from the server.

use std::time::Duration;

use kasirmu_lan::LanEventForwarder;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("probe bind");
    listener.local_addr().expect("probe addr").port()
}

#[tokio::test]
async fn a_lagged_peer_is_disconnected_so_it_can_re_snapshot() {
    let addr = format!("127.0.0.1:{}", free_port());
    // The broadcast loop only runs when an uplink handler is attached (that is
    // what it falls back to for uplink dispatch), so the test must provide one.
    let forwarder = LanEventForwarder::new(addr.clone(), None)
        .with_uplink_handler(std::sync::Arc::new(|_raw: String| {}));
    let handle = forwarder.handle();
    tokio::spawn(forwarder.run());

    // Wait for the listener without spending the only connection we want.
    let mut ready = false;
    for _ in 0..100 {
        if TcpStream::connect(&addr).await.is_ok() {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(ready, "the forwarder never bound {addr}");
    let mut stream = TcpStream::connect(&addr)
        .await
        .expect("forwarder stopped accepting");

    // Deliberately do not read while the flood runs: the socket buffer
    // fills, the peer task blocks on its write, and the broadcast
    // receiver falls behind the 256-slot channel. Reading continuously
    // instead would let a fast reader keep up on a contended machine,
    // so the peer never lagged and the test timed out (observed under
    // llvm-cov beside another lane's coverage run). Whichever path
    // fires first once reading resumes (lag or the send deadline),
    // the peer must go.
    let publisher = tokio::spawn(async move {
        let pad = "x".repeat(16_384);
        for n in 0..50_000u64 {
            handle.broadcast(format!(
                "{{\"type\":\"sale.completed\",\"n\":{n},\"pad\":\"{pad}\"}}"
            ));
            if n % 64 == 0 {
                tokio::task::yield_now().await;
            }
        }
    });
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut buf = [0u8; 4096];
    let closed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match stream.read(&mut buf).await {
                Ok(0) => return true,
                Ok(_) => continue,
                Err(_) => return true,
            }
        }
    })
    .await
    .unwrap_or(false);

    publisher.abort();
    assert!(
        closed,
        "a peer that fell behind must be disconnected so it reconnects and re-snapshots"
    );
}
