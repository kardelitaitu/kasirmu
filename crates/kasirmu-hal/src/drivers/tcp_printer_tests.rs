use super::*;

#[test]
fn new_stores_fields() {
    let info = DeviceInfo::new("Epson", "TM-T88VI", "SN003");
    let printer = TcpReceiptPrinter::new("192.168.1.100", info.clone());
    assert_eq!(printer.addr, "192.168.1.100");
    assert!(!printer.partial_cut);
}

#[test]
fn new_with_hostname() {
    let info = DeviceInfo::new("Star", "mC-Print3", "SN004");
    let printer = TcpReceiptPrinter::new("printer.local", info.clone());
    assert_eq!(printer.addr, "printer.local");
}

#[test]
fn new_with_custom_port() {
    let info = DeviceInfo::new("Bixolon", "SRP-350", "SN005");
    let printer = TcpReceiptPrinter::new("10.0.0.5:9999", info.clone());
    assert_eq!(printer.addr, "10.0.0.5:9999");
}

#[test]
fn device_info_returns_identity() {
    let info = DeviceInfo::new("Epson", "TM-T70", "SN006");
    let printer = TcpReceiptPrinter::new("printer.local", info.clone());
    let returned = printer.device_info();
    assert_eq!(returned.vendor, "Epson");
    assert_eq!(returned.model, "TM-T70");
    assert_eq!(returned.serial, "SN006");
}

#[test]
fn with_partial_cut_enables() {
    let info = DeviceInfo::new("Test", "TCP", "SN");
    let printer = TcpReceiptPrinter::new("localhost", info).with_partial_cut(true);
    assert!(printer.partial_cut);
}

#[test]
fn default_partial_cut_is_false() {
    let info = DeviceInfo::new("Test", "TCP", "SN");
    let printer = TcpReceiptPrinter::new("localhost", info);
    assert!(!printer.partial_cut);
}

#[tokio::test]
async fn oversized_payload_is_rejected() {
    let info = DeviceInfo::new("Test", "TCP", "SN");
    let printer = TcpReceiptPrinter::new("localhost", info);
    let huge_data = vec![0u8; escpos::MAX_PRINT_PAYLOAD_BYTES + 1];
    let res = printer.print_raw(&huge_data).await;
    assert!(matches!(res, Err(HalError::Protocol(_))));
}

// ── Loopback integration ─────────────────────────────────────────────
// A TcpListener on 127.0.0.1 stands in for the printer: the bytes it
// receives are exactly what a raw-9100 device would interpret.

use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

fn loopback_printer(port: u16) -> TcpReceiptPrinter {
    TcpReceiptPrinter::new(
        format!("127.0.0.1:{port}"),
        DeviceInfo::new("Test", "TCP", "SN"),
    )
}

async fn loopback_listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();
    (listener, port)
}

/// Accept one connection and read exactly `len` bytes from it.
fn accept_and_read(listener: TcpListener, len: usize) -> tokio::task::JoinHandle<Vec<u8>> {
    tokio::spawn(async move {
        let (mut peer, _) = listener.accept().await.expect("accept");
        let mut buf = vec![0u8; len];
        peer.read_exact(&mut buf).await.expect("read payload");
        buf
    })
}

#[tokio::test]
async fn tcp_printer_print_raw_delivers_bytes_to_the_socket() {
    let (listener, port) = loopback_listener().await;
    let payload = b"\x1b@receipt body\x1dV\x00";
    let server = accept_and_read(listener, payload.len());
    loopback_printer(port)
        .print_raw(payload)
        .await
        .expect("print_raw");
    assert_eq!(server.await.expect("server task"), payload);
}

#[tokio::test]
async fn tcp_printer_print_receipt_sends_the_formatted_receipt() {
    let (listener, port) = loopback_listener().await;
    let expected = escpos::format_receipt("TOTAL 50.000");
    let server = accept_and_read(listener, expected.len());
    loopback_printer(port)
        .print_receipt("TOTAL 50.000")
        .await
        .expect("print_receipt");
    let received = server.await.expect("server task");
    assert_eq!(received, expected);
    assert!(
        received
            .windows(b"TOTAL 50.000".len())
            .any(|w| w == b"TOTAL 50.000"),
        "the receipt body must reach the device"
    );
}

#[tokio::test]
async fn tcp_printer_cut_sends_full_or_partial_cut_bytes() {
    for (partial, expected) in [(false, escpos::CUT_FULL), (true, escpos::CUT_PARTIAL)] {
        let (listener, port) = loopback_listener().await;
        let server = accept_and_read(listener, expected.len());
        loopback_printer(port)
            .with_partial_cut(partial)
            .cut()
            .await
            .expect("cut");
        assert_eq!(
            server.await.expect("server task"),
            expected,
            "partial={partial}"
        );
    }
}

#[tokio::test]
async fn tcp_printer_reuses_the_cached_connection_for_the_next_print() {
    let (listener, port) = loopback_listener().await;
    let printer = loopback_printer(port);
    let server = tokio::spawn(async move {
        let (mut peer, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 11];
        peer.read_exact(&mut buf).await.expect("read both prints");
        // No second connection may arrive: the cached stream is reused.
        // A zero timeout is exact here, not a sleep-and-hope: any erroneous
        // reconnect happens inside `print_raw`, whose connect completes
        // before it returns, so the connection would already be queued in
        // the backlog by the time this polls.
        let second = tokio::time::timeout(Duration::ZERO, listener.accept()).await;
        (buf, second.is_err())
    });
    printer.print_raw(b"first").await.expect("first print");
    printer.print_raw(b"second").await.expect("second print");
    let (received, no_second_connection) = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("server task must finish, not hang on a split connection")
        .expect("server task");
    assert_eq!(&received, b"firstsecond");
    assert!(no_second_connection, "cached stream must be reused");
}

/// Wait until the printer's cached stream is observably closed by the
/// peer (EOF or reset), polling the condition instead of sleeping a
/// fixed duration and hoping the FIN/RST arrived under load. Peeking
/// does not consume anything, so the production path still sees the
/// same closed state.
async fn wait_until_cached_stream_is_closed(printer: &TcpReceiptPrinter) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        {
            let guard = printer.stream.lock().await;
            let stream = guard.as_ref().expect("cached stream present");
            let mut byte = [0u8; 1];
            match tokio::time::timeout(Duration::ZERO, stream.peek(&mut byte)).await {
                Ok(Ok(0)) | Ok(Err(_)) => return,
                Ok(Ok(_)) => panic!("printer sent unexpected bytes on the cached stream"),
                Err(_) => {}
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "cached stream was never observed closed"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn tcp_printer_print_to_a_refused_port_is_not_found() {
    let (listener, port) = loopback_listener().await;
    drop(listener);
    let err = loopback_printer(port)
        .print_raw(b"receipt")
        .await
        .expect_err("refused port must error");
    assert!(matches!(err, HalError::NotFound(_)), "got {err:?}");
}

#[tokio::test]
async fn tcp_printer_reconnects_when_the_cached_stream_was_closed_gracefully() {
    // A printer that idle-closes (or reboots) between receipts sends a
    // FIN. Writing to that cached socket still succeeds locally — the
    // bytes go into the kernel buffer and are then discarded — so
    // without a liveness check the receipt is silently lost while the
    // print reports success. The driver must notice the closed stream,
    // reconnect, and deliver the receipt on the fresh connection.
    let (listener, port) = loopback_listener().await;
    let printer = loopback_printer(port);
    let server = tokio::spawn(async move {
        let (mut peer, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 5];
        peer.read_exact(&mut buf).await.expect("read first print");
        assert_eq!(&buf, b"first");
        // Graceful close after reading everything: FIN, not RST.
        drop(peer);
        listener
    });
    printer.print_raw(b"first").await.expect("first print");
    let listener = server.await.expect("server task");
    wait_until_cached_stream_is_closed(&printer).await;

    printer.print_raw(b"second").await.expect("second print");

    // The reconnect completes inside `print_raw`, so the fresh
    // connection is already queued: a zero timeout is exact.
    let (mut peer, _) = tokio::time::timeout(Duration::ZERO, listener.accept())
        .await
        .expect("a reconnect must have happened before print_raw returned")
        .expect("accept reconnect");
    let mut buf = [0u8; 6];
    peer.read_exact(&mut buf).await.expect("read second print");
    assert_eq!(
        &buf, b"second",
        "the receipt must reach the fresh connection"
    );
}

#[tokio::test]
async fn tcp_printer_failed_reconnect_reports_the_first_error_not_the_connect_error() {
    // Printer accepts, reads the first payload, then dies and stops
    // listening. The next print finds the cached socket closed, and
    // the reconnect is refused. The error that matters is the dead
    // socket — the cause — not the refused reconnect, which is only
    // its consequence. The old code propagated the connect error with
    // `?` and discarded the cause.
    let (listener, port) = loopback_listener().await;
    let printer = loopback_printer(port);
    let server = tokio::spawn(async move {
        let (mut peer, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 5];
        peer.read_exact(&mut buf).await.expect("read first print");
        drop(peer);
        drop(listener);
    });
    printer.print_raw(b"first").await.expect("first print");
    server.await.expect("server task");
    wait_until_cached_stream_is_closed(&printer).await;

    let err = printer
        .print_raw(b"second")
        .await
        .expect_err("dead printer must error");
    assert!(
        matches!(err, HalError::Disconnected),
        "the first failure is the cause; a refused reconnect must not mask it, got {err:?}"
    );
}
