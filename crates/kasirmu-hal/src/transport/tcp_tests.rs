use super::*;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn raw_port_is_9100() {
    assert_eq!(RAW_PORT, 9100);
}

#[test]
fn connect_timeout_is_exactly_five_seconds() {
    // Exact, not a range: a range pin lets a deadline-scaling mutant
    // (5s -> 30s) pass while a cashier waits half a minute on a dead
    // printer at checkout.
    assert_eq!(CONNECT_TIMEOUT_SECS, 5);
}

#[test]
fn write_and_flush_timeouts_are_exactly_ten_and_five_seconds() {
    // These were bare literals in `write_chunks` with no test at all:
    // scaling either deadline (or the Timeout error value it reports,
    // which is derived from the same constant) passed every test.
    assert_eq!(WRITE_TIMEOUT_SECS, 10);
    assert_eq!(FLUSH_TIMEOUT_SECS, 5);
}

/// Bind a loopback listener and return it with its port. Loopback only:
/// these tests must never dial a real printer or the LAN.
async fn loopback_listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();
    (listener, port)
}

#[tokio::test]
async fn tcp_connect_trims_surrounding_whitespace() {
    let (listener, port) = loopback_listener().await;
    // An address pasted into a settings field with stray spaces is still
    // the printer the operator meant; it must not become a DNS failure.
    let mut stream = connect(&format!("  127.0.0.1:{port}  "))
        .await
        .expect("whitespace-padded loopback address connects");
    let (mut peer, _) = listener.accept().await.expect("accept");
    stream.write_all(b"ping").await.expect("write");
    let mut buf = [0u8; 4];
    peer.read_exact(&mut buf).await.expect("read");
    assert_eq!(&buf, b"ping");
}

#[tokio::test]
async fn tcp_connect_rejects_an_empty_address_instead_of_dialling_localhost() {
    // "" used to become ":9100" — an empty host, which resolution treats
    // as this machine. A blank printer address must fail closed, never
    // silently print to whatever listens on localhost:9100.
    for addr in ["", "   ", ":9100", ":"] {
        let err = connect(addr).await.expect_err("empty host must be refused");
        assert!(
            matches!(err, HalError::NotFound(_)),
            "addr {addr:?} must be NotFound, got {err:?}"
        );
    }
}

#[tokio::test]
async fn tcp_connect_to_a_refused_loopback_port_is_not_found() {
    let (listener, port) = loopback_listener().await;
    drop(listener);
    let err = connect(&format!("127.0.0.1:{port}"))
        .await
        .expect_err("refused port must error");
    assert!(matches!(err, HalError::NotFound(_)), "got {err:?}");
}

#[tokio::test]
async fn tcp_write_chunks_resuming_past_the_end_is_an_error_not_a_silent_ok() {
    let (listener, port) = loopback_listener().await;
    let mut stream = connect(&format!("127.0.0.1:{port}"))
        .await
        .expect("connect");
    let (mut peer, _) = listener.accept().await.expect("accept");

    // One chunk of payload; resuming at chunk 1 (== chunk count, the old
    // flush-failure index) or beyond wrote nothing and returned Ok, so a
    // retry after a flush failure reported a receipt printed that never
    // left the register.
    for start in [1usize, 2, usize::MAX] {
        let (err, index) = write_chunks(&mut stream, b"receipt", start)
            .await
            .expect_err("resume past the end must error");
        assert!(
            matches!(err, HalError::Protocol(_)),
            "start {start} must be Protocol, got {err:?}"
        );
        assert_eq!(index, start);
    }

    // Nothing reached the peer.
    stream.shutdown().await.expect("shutdown");
    let mut received = Vec::new();
    peer.read_to_end(&mut received).await.expect("read to end");
    assert!(received.is_empty(), "peer got {received:?}");
}

#[tokio::test]
async fn tcp_write_chunks_empty_payload_at_chunk_zero_is_ok_but_not_beyond() {
    let (listener, port) = loopback_listener().await;
    let mut stream = connect(&format!("127.0.0.1:{port}"))
        .await
        .expect("connect");
    let (_peer, _) = listener.accept().await.expect("accept");
    write_chunks(&mut stream, b"", 0)
        .await
        .expect("empty payload at chunk 0 is a no-op success");
    let (err, index) = write_chunks(&mut stream, b"", 1)
        .await
        .expect_err("empty payload resumed at chunk 1 is a caller bug");
    assert!(matches!(err, HalError::Protocol(_)), "got {err:?}");
    assert_eq!(index, 1);
}

#[tokio::test]
async fn tcp_write_chunks_resume_sends_only_the_remaining_chunks() {
    let (listener, port) = loopback_listener().await;
    let mut stream = connect(&format!("127.0.0.1:{port}"))
        .await
        .expect("connect");
    let (mut peer, _) = listener.accept().await.expect("accept");

    let chunk = crate::drivers::escpos::DEFAULT_PRINT_CHUNK_SIZE;
    let mut data = vec![b'a'; chunk];
    data.extend_from_slice(b"tail");
    write_chunks(&mut stream, &data, 1)
        .await
        .expect("resume at chunk 1");
    stream.shutdown().await.expect("shutdown");
    let mut received = Vec::new();
    peer.read_to_end(&mut received).await.expect("read to end");
    assert_eq!(received, b"tail", "only the un-sent chunk may be replayed");
}

#[tokio::test]
async fn tcp_write_all_delivers_the_whole_payload() {
    let (listener, port) = loopback_listener().await;
    let mut stream = connect(&format!("127.0.0.1:{port}"))
        .await
        .expect("connect");
    let (mut peer, _) = listener.accept().await.expect("accept");
    write_all(&mut stream, b"\x1b@hello\x1dV\x00")
        .await
        .expect("write_all");
    stream.shutdown().await.expect("shutdown");
    let mut received = Vec::new();
    peer.read_to_end(&mut received).await.expect("read to end");
    assert_eq!(received, b"\x1b@hello\x1dV\x00");
}

#[test]
fn tcp_normalize_addr_accepts_the_shapes_an_operator_types() {
    let cases = [
        ("192.168.1.100", "192.168.1.100:9100"),
        ("printer.local", "printer.local:9100"),
        ("10.0.0.5:9999", "10.0.0.5:9999"),
        // Half-typed custom port falls back to the raw-print default.
        ("printer.local:", "printer.local:9100"),
        // Bare and bracketed IPv6, with and without a port.
        ("::1", "[::1]:9100"),
        ("fe80::1", "[fe80::1]:9100"),
        ("[::1]", "[::1]:9100"),
        ("[::1]:", "[::1]:9100"),
        ("[::1]:9999", "[::1]:9999"),
        // Pasted with stray spaces.
        ("  printer.local  ", "printer.local:9100"),
        ("\t192.168.1.100:9100\n", "192.168.1.100:9100"),
    ];
    for (input, expected) in cases {
        assert_eq!(
            normalize_addr(input).expect("accepted shape"),
            expected,
            "input {input:?}"
        );
    }
}

#[test]
fn tcp_normalize_addr_refuses_shapes_that_mean_no_printer() {
    let cases = [
        "",
        "   ",
        ":9100",
        ":",
        "printer.local:0",
        "printer.local:abc",
        "printer.local:65536",
        "printer local",
        "printer.local: 9100",
        "[::1",
        "[printer.local]:9100",
        "[]:9100",
        "[::1]9100",
        "[::1]:0",
        // Several colons but not an IPv6 address.
        "a:b:c",
        "::ffff:999.1.1.1",
    ];
    for input in cases {
        let err = normalize_addr(input).expect_err("refused shape");
        assert!(
            matches!(err, HalError::NotFound(_)),
            "input {input:?} must be NotFound, got {err:?}"
        );
    }
}

#[test]
fn tcp_flush_failure_resumes_at_the_last_chunk_not_past_the_end() {
    // The retry after a flush failure must resend the last chunk; the
    // old index (the chunk count) resumed past the payload and the
    // retry wrote nothing yet returned Ok.
    assert_eq!(flush_failure_index(1), 0);
    assert_eq!(flush_failure_index(3), 2);
    assert_eq!(flush_failure_index(0), 0, "empty payload stays at chunk 0");
}

#[test]
fn tcp_write_error_classifies_a_dead_socket_as_disconnected() {
    use std::io::{Error, ErrorKind};
    for kind in [
        ErrorKind::ConnectionReset,
        ErrorKind::ConnectionAborted,
        ErrorKind::BrokenPipe,
    ] {
        assert!(
            matches!(write_error(Error::from(kind)), HalError::Disconnected),
            "{kind:?} is a disconnected printer"
        );
    }
    assert!(matches!(
        write_error(Error::from(ErrorKind::PermissionDenied)),
        HalError::Io(_)
    ));
}
