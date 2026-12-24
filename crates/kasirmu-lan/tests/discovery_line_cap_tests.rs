//! The plain transport must bound EVERY line a peer sends, including the first
//! one read for a discovery request — that read is unbounded `read_line` in the
//! pre-fix code even though the handshake above it was already capped.

use std::time::Duration;

use kasirmu_lan::LanEventForwarder;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("probe bind");
    listener.local_addr().expect("probe addr").port()
}

#[tokio::test]
async fn an_over_long_discovery_line_is_refused_not_buffered() {
    let addr = format!("127.0.0.1:{}", free_port());
    let forwarder = LanEventForwarder::new(addr.clone(), None)
        .with_discovery("{\"version\":\"test\"}".to_string());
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

    let mut stream = TcpStream::connect(&addr)
        .await
        .expect("forwarder stopped accepting");
    // A discovery request that never ends: no newline, far past the 65 535-byte
    // plain-line cap. The pre-fix reader buffered it until the 5 s phase-1
    // timeout expired; the capped reader refuses the line and drops the peer.
    let payload = vec![b'{'; 200 * 1024];
    let _ = stream.write_all(&payload).await;
    let _ = stream.flush().await;

    let mut buf = [0u8; 4096];
    let closed = tokio::time::timeout(Duration::from_secs(3), async {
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

    assert!(
        closed,
        "an over-long discovery line must close the peer, not sit in the buffer"
    );
}
