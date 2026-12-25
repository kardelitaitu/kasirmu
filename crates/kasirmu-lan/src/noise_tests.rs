//! Refusal-boundary tests for the noise-psk-v1 transport: frame codec
//! limits, handshake garbage/EOF at every step, the bounded plain line,
//! and the `PeerTx` read/write surface. Everything runs over
//! `tokio::io::duplex` or a loopback TCP pair — no external network.
//!
//! The contract pinned here: a clean EOF at a frame boundary is the only
//! EOF that reads as "peer went away" (`UnexpectedEof`, mapped to
//! `Ok(None)` by `PeerTx::read_line`). A partial header, a truncated
//! payload, an oversized length, an empty transport frame, and tampered
//! ciphertext are all `InvalidData` refusals, so truncation can never
//! masquerade as a clean disconnect in the peer log.

use super::*;
use std::io::ErrorKind;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

const PSK: &str = "noise-refusal-test-psk";

fn err_kind<T>(result: std::io::Result<T>) -> ErrorKind {
    match result {
        Ok(_) => panic!("expected an error, got Ok"),
        Err(e) => e.kind(),
    }
}

/// Drive a full initiator/responder pair over one duplex stream. The
/// initiator writes the selector byte first; the responder side consumes
/// it exactly as `handle_peer` phase 0 does before the handshake.
async fn handshake_pair(
    initiator_psk: &str,
    responder_psk: &str,
) -> (
    std::io::Result<snow::TransportState>,
    std::io::Result<snow::TransportState>,
) {
    let (mut a, mut b) = tokio::io::duplex(8192);
    tokio::join!(
        noise_handshake_initiator(&mut a, initiator_psk),
        async move {
            let mut magic = [0u8; 1];
            b.read_exact(&mut magic).await?;
            assert_eq!(magic[0], NOISE_MAGIC_BYTE);
            noise_handshake_responder(&mut b, responder_psk).await
        }
    )
}

/// A raw snow initiator state, for tests that must corrupt or withhold
/// individual handshake messages instead of completing the handshake.
fn snow_initiator(psk: &str) -> snow::HandshakeState {
    let params: snow::params::NoiseParams = NOISE_PATTERN.parse().unwrap();
    let static_secret = noise_static_secret(psk);
    let psk_bytes = noise_psk_bytes(psk);
    snow::Builder::new(params)
        .local_private_key(&static_secret)
        .unwrap()
        .psk(3, &psk_bytes)
        .unwrap()
        .build_initiator()
        .unwrap()
}

/// A raw snow responder state, the mirror of [`snow_initiator`].
fn snow_responder(psk: &str) -> snow::HandshakeState {
    let params: snow::params::NoiseParams = NOISE_PATTERN.parse().unwrap();
    let static_secret = noise_static_secret(psk);
    let psk_bytes = noise_psk_bytes(psk);
    snow::Builder::new(params)
        .local_private_key(&static_secret)
        .unwrap()
        .psk(3, &psk_bytes)
        .unwrap()
        .build_responder()
        .unwrap()
}

/// Loopback TCP pair: `(server socket, client socket)`.
async fn tcp_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let client = TcpStream::connect(addr).await.unwrap();
    let (server, _) = listener.accept().await.unwrap();
    (server, client)
}

/// An established noise `PeerTx` on the server end of a loopback pair,
/// plus the client socket and its transport state for crafting frames.
async fn noise_peer_pair() -> (PeerTx, TcpStream, snow::TransportState) {
    let (server, mut client) = tcp_pair().await;
    let (initiator, responder) =
        tokio::join!(noise_handshake_initiator(&mut client, PSK), async move {
            let mut reader = BufReader::new(server);
            let mut magic = [0u8; 1];
            reader.read_exact(&mut magic).await?;
            assert_eq!(magic[0], NOISE_MAGIC_BYTE);
            let state = noise_handshake_responder(&mut reader, PSK).await?;
            Ok::<_, std::io::Error>((reader, state))
        });
    let client_state = initiator.unwrap();
    let (reader, server_state) = responder.unwrap();
    (
        PeerTx::new_noise(reader, server_state),
        client,
        client_state,
    )
}

/// Encrypt `plaintext` with the client transport and write it as one frame.
async fn client_send(client: &mut TcpStream, state: &mut snow::TransportState, plaintext: &[u8]) {
    let mut out = vec![0u8; plaintext.len() + 32];
    let n = state.write_message(plaintext, &mut out).unwrap();
    write_frame(client, &out[..n]).await.unwrap();
}

// ── Key derivation ───────────────────────────────────────────────────

#[test]
fn noise_psk_and_static_secret_are_domain_separated() {
    // Both keys derive from the same passphrase; if they ever collided,
    // the static identity key would BE the PSK. They must differ, be
    // deterministic across calls (both ends derive independently), and
    // change with the passphrase.
    assert_eq!(noise_psk_bytes(PSK), noise_psk_bytes(PSK));
    assert_eq!(noise_static_secret(PSK), noise_static_secret(PSK));
    assert_ne!(noise_psk_bytes(PSK), noise_static_secret(PSK));
    assert_ne!(noise_psk_bytes(PSK), noise_psk_bytes("other-psk"));
    assert_ne!(noise_static_secret(PSK), noise_static_secret("other-psk"));
}

// ── Frame codec (duplex) ─────────────────────────────────────────────

#[tokio::test]
async fn noise_frame_exactly_max_round_trips() {
    let (mut a, mut b) = tokio::io::duplex(NOISE_MAX_FRAME + 64);
    let payload: Vec<u8> = (0..NOISE_MAX_FRAME).map(|i| (i % 251) as u8).collect();
    write_frame(&mut a, &payload).await.unwrap();
    let frame = read_frame(&mut b).await.unwrap();
    assert_eq!(frame, payload);
}

#[tokio::test]
async fn noise_frame_max_plus_one_header_is_refused_before_payload() {
    // Only the header is sent and the writer stays open: refusal must
    // come from the length alone, without waiting for (or buffering)
    // the announced payload.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&((NOISE_MAX_FRAME + 1) as u32).to_be_bytes())
        .await
        .unwrap();
    let err = read_frame(&mut b).await.expect_err("oversized frame");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // The largest encodable length is refused the same way.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&u32::MAX.to_be_bytes()).await.unwrap();
    let err = read_frame(&mut b).await.expect_err("huge frame");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_write_frame_refuses_payload_past_max() {
    // The codec must not emit a frame its own reader would refuse.
    let (mut a, _b) = tokio::io::duplex(64);
    let payload = vec![0u8; NOISE_MAX_FRAME + 1];
    // Timeout-guarded: without the refusal this write blocks forever
    // on the 64-byte duplex buffer instead of failing.
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        write_frame(&mut a, &payload),
    )
    .await
    .expect("oversized write must refuse, not block")
    .expect_err("oversized write");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_frame_zero_length_is_an_empty_frame_not_eof() {
    // At the codec layer a zero length prefix is a well-formed empty
    // frame; refusing it as transport garbage is `PeerTx`'s job.
    let (mut a, mut b) = tokio::io::duplex(64);
    write_frame(&mut a, &[]).await.unwrap();
    let frame = read_frame(&mut b).await.unwrap();
    assert!(frame.is_empty());
}

#[tokio::test]
async fn noise_frame_clean_eof_before_header_is_unexpected_eof() {
    let (a, mut b) = tokio::io::duplex(64);
    drop(a);
    let err = read_frame(&mut b).await.expect_err("clean EOF");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn noise_frame_partial_header_eof_is_truncation_not_clean_eof() {
    // Two of four length bytes, then the peer vanishes mid-frame. This
    // must not read as a clean disconnect.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&[0, 0]).await.unwrap();
    drop(a);
    let err = read_frame(&mut b).await.expect_err("partial header");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_frame_truncated_payload_eof_is_truncation_not_clean_eof() {
    // Header promises 10 payload bytes; 4 arrive, then EOF.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&10u32.to_be_bytes()).await.unwrap();
    a.write_all(&[1, 2, 3, 4]).await.unwrap();
    drop(a);
    let err = read_frame(&mut b).await.expect_err("truncated payload");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // Header complete, zero payload bytes, then EOF: still truncation —
    // the frame boundary was crossed once the length was read.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&10u32.to_be_bytes()).await.unwrap();
    drop(a);
    let err = read_frame(&mut b).await.expect_err("missing payload");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

// ── Handshake: happy path and PSK refusal ────────────────────────────

#[tokio::test]
async fn noise_handshake_pair_completes_and_transport_round_trips() {
    let (initiator, responder) = handshake_pair(PSK, PSK).await;
    let mut initiator = initiator.unwrap();
    let mut responder = responder.unwrap();
    let mut out = vec![0u8; 128];
    let n = initiator
        .write_message(b"{\"op\":\"discover\"}", &mut out)
        .unwrap();
    let mut pt = vec![0u8; n];
    let m = responder.read_message(&out[..n], &mut pt).unwrap();
    assert_eq!(&pt[..m], b"{\"op\":\"discover\"}");
    let n = responder.write_message(b"{\"event\":1}", &mut out).unwrap();
    let m = initiator.read_message(&out[..n], &mut pt).unwrap();
    assert_eq!(&pt[..m], b"{\"event\":1}");
}

#[tokio::test]
async fn noise_handshake_wrong_psk_is_refused_at_msg3() {
    // The initiator completes locally (psk3 is only checked by the
    // responder); the responder must refuse with InvalidData.
    let (initiator, responder) = handshake_pair("wrong-psk", PSK).await;
    assert!(initiator.is_ok(), "initiator cannot see the PSK mismatch");
    assert_eq!(err_kind(responder), ErrorKind::InvalidData);
}

// ── Handshake: responder garbage / EOF at each step ──────────────────

#[tokio::test]
async fn noise_responder_garbage_msg1_is_refused() {
    // A frame too short to carry the 32-byte ephemeral key.
    let (mut a, mut b) = tokio::io::duplex(8192);
    write_frame(&mut a, &[0xaa; 10]).await.unwrap();
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .err()
        .expect("garbage msg1 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // An empty frame is refused the same way, not read as EOF.
    let (mut a, mut b) = tokio::io::duplex(8192);
    write_frame(&mut a, &[]).await.unwrap();
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .err()
        .expect("empty msg1 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_oversized_msg1_header_is_refused() {
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&((NOISE_MAX_FRAME + 1) as u32).to_be_bytes())
        .await
        .unwrap();
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .err()
        .expect("oversized msg1 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_eof_before_msg1_is_unexpected_eof() {
    let (a, mut b) = tokio::io::duplex(64);
    drop(a);
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .err()
        .expect("EOF before msg1");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn noise_responder_truncated_msg1_frame_is_invalid_data() {
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&32u32.to_be_bytes()).await.unwrap();
    a.write_all(&[7u8; 10]).await.unwrap();
    drop(a);
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .err()
        .expect("truncated msg1");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_write_msg2_to_vanished_peer_is_broken_pipe() {
    let (mut a, mut b) = tokio::io::duplex(8192);
    let responder = tokio::spawn(async move { noise_handshake_responder(&mut b, PSK).await });
    let mut hs = snow_initiator(PSK);
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut a, &buf[..n]).await.unwrap();
    drop(a);
    let err = responder
        .await
        .unwrap()
        .err()
        .expect("msg2 write to a vanished peer");
    assert_eq!(err.kind(), ErrorKind::BrokenPipe, "got {err}");
}

/// Spawn a responder and drive a genuine msg1/msg2 exchange, returning
/// the peer end, the initiator state, and the responder handle — the
/// setup for corrupting or withholding msg3.
async fn responder_awaiting_msg3() -> (
    tokio::io::DuplexStream,
    snow::HandshakeState,
    tokio::task::JoinHandle<std::io::Result<snow::TransportState>>,
) {
    let (mut a, mut b) = tokio::io::duplex(8192);
    let responder = tokio::spawn(async move { noise_handshake_responder(&mut b, PSK).await });
    let mut hs = snow_initiator(PSK);
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut a, &buf[..n]).await.unwrap();
    let msg2 = read_frame(&mut a).await.unwrap();
    let mut pt = vec![0u8; msg2.len()];
    hs.read_message(&msg2, &mut pt).unwrap();
    (a, hs, responder)
}

#[tokio::test]
async fn noise_responder_garbage_msg3_is_refused() {
    let (mut a, _hs, responder) = responder_awaiting_msg3().await;
    write_frame(&mut a, &[0xaa; 10]).await.unwrap();
    let err = responder
        .await
        .unwrap()
        .err()
        .expect("garbage msg3 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_tampered_msg3_is_refused() {
    // A genuine msg3 with one ciphertext byte flipped: the psk3 MAC
    // check is what stands between this and an authenticated session.
    let (mut a, mut hs, responder) = responder_awaiting_msg3().await;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    buf[n - 1] ^= 0x01;
    write_frame(&mut a, &buf[..n]).await.unwrap();
    let err = responder
        .await
        .unwrap()
        .err()
        .expect("tampered msg3 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_eof_before_msg3_is_unexpected_eof() {
    let (a, _hs, responder) = responder_awaiting_msg3().await;
    drop(a);
    let err = responder.await.unwrap().err().expect("EOF before msg3");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn noise_responder_silent_peer_times_out() {
    // The peer connects and says nothing: the msg1 read is bounded by
    // PSK_HANDSHAKE_TIMEOUT_SECS (5s) and surfaces as TimedOut, not a
    // hang. This is the one deliberately slow test in the file.
    let (_a, mut b) = tokio::io::duplex(64);
    let started = std::time::Instant::now();
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .err()
        .expect("silent peer must time out");
    assert_eq!(err.kind(), ErrorKind::TimedOut, "got {err}");
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "timeout fired suspiciously early: {:?}",
        started.elapsed()
    );
}

// ── Handshake: initiator garbage / EOF at each step ──────────────────

/// Spawn an initiator and consume its selector byte + msg1, returning
/// the peer end and the initiator handle — the setup for corrupting or
/// withholding msg2.
async fn initiator_awaiting_msg2() -> (
    tokio::io::DuplexStream,
    tokio::task::JoinHandle<std::io::Result<snow::TransportState>>,
) {
    let (mut a, mut b) = tokio::io::duplex(8192);
    let initiator = tokio::spawn(async move { noise_handshake_initiator(&mut a, PSK).await });
    let mut magic = [0u8; 1];
    b.read_exact(&mut magic).await.unwrap();
    assert_eq!(magic[0], NOISE_MAGIC_BYTE);
    let _msg1 = read_frame(&mut b).await.unwrap();
    (b, initiator)
}

#[tokio::test]
async fn noise_initiator_garbage_msg2_is_refused() {
    let (mut b, initiator) = initiator_awaiting_msg2().await;
    write_frame(&mut b, &[0xaa; 10]).await.unwrap();
    let err = initiator
        .await
        .unwrap()
        .err()
        .expect("garbage msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // An empty msg2 frame is refused the same way, not read as EOF.
    let (mut b, initiator) = initiator_awaiting_msg2().await;
    write_frame(&mut b, &[]).await.unwrap();
    let err = initiator
        .await
        .unwrap()
        .err()
        .expect("empty msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_initiator_oversized_msg2_header_is_refused() {
    let (mut b, initiator) = initiator_awaiting_msg2().await;
    b.write_all(&((NOISE_MAX_FRAME + 1) as u32).to_be_bytes())
        .await
        .unwrap();
    let err = initiator
        .await
        .unwrap()
        .err()
        .expect("oversized msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_initiator_eof_before_msg2_is_unexpected_eof() {
    let (b, initiator) = initiator_awaiting_msg2().await;
    drop(b);
    let err = initiator.await.unwrap().err().expect("EOF before msg2");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn noise_initiator_tampered_msg2_is_refused() {
    // Drive a genuine responder by hand so msg2 can be flipped in
    // transit; the initiator's MAC check must refuse it.
    let (mut a, mut b) = tokio::io::duplex(8192);
    let initiator = tokio::spawn(async move { noise_handshake_initiator(&mut a, PSK).await });
    let mut magic = [0u8; 1];
    b.read_exact(&mut magic).await.unwrap();
    let msg1 = read_frame(&mut b).await.unwrap();
    let mut hs = snow_responder(PSK);
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    hs.read_message(&msg1, &mut buf).unwrap();
    let n = hs.write_message(&[], &mut buf).unwrap();
    buf[n - 1] ^= 0x01;
    write_frame(&mut b, &buf[..n]).await.unwrap();
    let err = initiator
        .await
        .unwrap()
        .err()
        .expect("tampered msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_initiator_write_to_vanished_peer_is_broken_pipe() {
    // Peer end dropped before the initiator task runs: the selector
    // byte write itself is refused.
    let (mut a, b) = tokio::io::duplex(64);
    drop(b);
    let err = noise_handshake_initiator(&mut a, PSK)
        .await
        .err()
        .expect("write to a vanished peer");
    assert_eq!(err.kind(), ErrorKind::BrokenPipe, "got {err}");
}

#[tokio::test]
async fn noise_initiator_msg3_write_to_vanished_peer_is_broken_pipe() {
    // Genuine msg2, then the peer vanishes before msg3 is written.
    let (mut a, mut b) = tokio::io::duplex(8192);
    let initiator = tokio::spawn(async move { noise_handshake_initiator(&mut a, PSK).await });
    let mut magic = [0u8; 1];
    b.read_exact(&mut magic).await.unwrap();
    let msg1 = read_frame(&mut b).await.unwrap();
    let mut hs = snow_responder(PSK);
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    hs.read_message(&msg1, &mut buf).unwrap();
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut b, &buf[..n]).await.unwrap();
    drop(b);
    let err = initiator
        .await
        .unwrap()
        .err()
        .expect("msg3 write to a vanished peer");
    assert_eq!(err.kind(), ErrorKind::BrokenPipe, "got {err}");
}

// ── Bounded plain line (loopback) ────────────────────────────────────

/// Write `bytes` from the client end in a spawned task (so a full
/// socket buffer cannot deadlock the reader), then drop the client.
fn spawn_writer(mut client: TcpStream, bytes: Vec<u8>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        // The reader may refuse and drop its end first; a broken pipe
        // here is the expected end of the writer, not a failure.
        let _ = client.write_all(&bytes).await;
        let _ = client.flush().await;
    })
}

#[tokio::test]
async fn noise_plain_line_exactly_at_cap_is_accepted() {
    // PLAIN_MAX_LINE bytes including the newline: the largest legal line.
    let (server, client) = tcp_pair().await;
    let mut line = vec![b'x'; PLAIN_MAX_LINE - 1];
    line.push(b'\n');
    let writer = spawn_writer(client, line);
    let mut reader = BufReader::new(server);
    let got = read_bounded_line(&mut reader).await.unwrap().unwrap();
    assert_eq!(got.len(), PLAIN_MAX_LINE);
    assert!(got.ends_with('\n'));
    writer.await.unwrap();
}

#[tokio::test]
async fn noise_plain_line_one_past_cap_is_refused() {
    let (server, client) = tcp_pair().await;
    let mut line = vec![b'x'; PLAIN_MAX_LINE];
    line.push(b'\n');
    let writer = spawn_writer(client, line);
    let mut reader = BufReader::new(server);
    let err = read_bounded_line(&mut reader)
        .await
        .expect_err("line past the cap");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    drop(reader);
    writer.await.unwrap();
}

#[tokio::test]
async fn noise_plain_line_at_cap_without_newline_then_eof_is_returned() {
    // Exactly at the cap with no newline: EOF ends the line, the cap
    // does not refuse it. One more byte would cross into refusal.
    let (server, client) = tcp_pair().await;
    let writer = spawn_writer(client, vec![b'x'; PLAIN_MAX_LINE]);
    let mut reader = BufReader::new(server);
    let got = read_bounded_line(&mut reader).await.unwrap().unwrap();
    assert_eq!(got.len(), PLAIN_MAX_LINE);
    writer.await.unwrap();
}

#[tokio::test]
async fn noise_plain_line_eof_partial_is_returned_and_clean_eof_is_none() {
    let (server, mut client) = tcp_pair().await;
    client.write_all(b"{\"op\":\"disc").await.unwrap();
    drop(client);
    let mut reader = BufReader::new(server);
    assert_eq!(
        read_bounded_line(&mut reader).await.unwrap().as_deref(),
        Some("{\"op\":\"disc")
    );
    // Nothing at all before EOF is the only None.
    let (server, client) = tcp_pair().await;
    drop(client);
    let mut reader = BufReader::new(server);
    assert_eq!(read_bounded_line(&mut reader).await.unwrap(), None);
}

#[tokio::test]
async fn noise_plain_line_empty_line_is_some_not_eof() {
    let (server, mut client) = tcp_pair().await;
    client.write_all(b"\n").await.unwrap();
    let mut reader = BufReader::new(server);
    assert_eq!(
        read_bounded_line(&mut reader).await.unwrap().as_deref(),
        Some("\n")
    );
}

#[tokio::test]
async fn noise_plain_line_invalid_utf8_is_lossy_not_refused() {
    // Pinned semantics: the plain path lossy-decodes instead of
    // refusing, so invalid bytes surface as U+FFFD for the JSON parser
    // above to reject — they never reach it as raw bytes.
    let (server, mut client) = tcp_pair().await;
    client.write_all(&[0xff, 0xfe, b'\n']).await.unwrap();
    let mut reader = BufReader::new(server);
    assert_eq!(
        read_bounded_line(&mut reader).await.unwrap().as_deref(),
        Some("\u{fffd}\u{fffd}\n")
    );
}

#[tokio::test]
async fn noise_plain_line_buffered_second_line_survives() {
    // Both lines arrive in one segment; the BufReader over-read must
    // not swallow the second line.
    let (server, mut client) = tcp_pair().await;
    client.write_all(b"{\"a\":1}\n{\"b\":2}\n").await.unwrap();
    let mut reader = BufReader::new(server);
    assert_eq!(
        read_bounded_line(&mut reader).await.unwrap().as_deref(),
        Some("{\"a\":1}\n")
    );
    assert_eq!(
        read_bounded_line(&mut reader).await.unwrap().as_deref(),
        Some("{\"b\":2}\n")
    );
}

// ── PeerTx over loopback ─────────────────────────────────────────────

#[tokio::test]
async fn noise_peer_tx_round_trips_both_directions() {
    let (mut peer, mut client, mut client_state) = noise_peer_pair().await;
    peer.send_line("{\"event\":\"noise\"}").await.unwrap();
    let ct = read_frame(&mut client).await.unwrap();
    let mut pt = vec![0u8; ct.len()];
    let n = client_state.read_message(&ct, &mut pt).unwrap();
    // The frame boundary replaces the newline: no trailing '\n' inside.
    assert_eq!(&pt[..n], b"{\"event\":\"noise\"}");
    client_send(&mut client, &mut client_state, b"{\"op\":\"uplink\"}").await;
    assert_eq!(
        peer.read_line().await.unwrap().as_deref(),
        Some("{\"op\":\"uplink\"}")
    );
}

#[tokio::test]
async fn noise_peer_tx_send_at_plaintext_cap_and_one_past() {
    // Ciphertext cap is NOISE_MAX_FRAME including the 16-byte
    // ChaChaPoly tag, so the largest sendable line is cap - 16 and
    // one byte more is refused before anything hits the wire.
    let (mut peer, mut client, mut client_state) = noise_peer_pair().await;
    let max_line = "x".repeat(NOISE_MAX_FRAME - 16);
    peer.send_line(&max_line).await.unwrap();
    let ct = read_frame(&mut client).await.unwrap();
    assert_eq!(ct.len(), NOISE_MAX_FRAME);
    let mut pt = vec![0u8; ct.len()];
    let n = client_state.read_message(&ct, &mut pt).unwrap();
    assert_eq!(n, NOISE_MAX_FRAME - 16);
    let err = peer
        .send_line(&"x".repeat(NOISE_MAX_FRAME - 15))
        .await
        .expect_err("line past the encryptable cap");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_tampered_ciphertext_is_refused() {
    let (mut peer, mut client, mut client_state) = noise_peer_pair().await;
    let mut out = vec![0u8; 128];
    let n = client_state
        .write_message(b"{\"op\":\"uplink\"}", &mut out)
        .unwrap();
    out[n - 1] ^= 0x01;
    write_frame(&mut client, &out[..n]).await.unwrap();
    let err = peer
        .read_line()
        .await
        .expect_err("tampered ciphertext must not decrypt");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_garbage_and_short_frames_are_refused() {
    // Random bytes are not a transport message.
    let (mut peer, mut client, _state) = noise_peer_pair().await;
    write_frame(&mut client, &[0xaa; 32]).await.unwrap();
    let err = peer.read_line().await.expect_err("garbage frame");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // A frame shorter than the 16-byte tag cannot authenticate either.
    let (mut peer, mut client, _state) = noise_peer_pair().await;
    write_frame(&mut client, &[0xaa; 8]).await.unwrap();
    let err = peer.read_line().await.expect_err("short frame");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_empty_frame_is_invalid_data_not_eof() {
    // A zero-length frame is protocol garbage (a real transport
    // message carries at least the 16-byte tag); it must not read as
    // a clean disconnect.
    let (mut peer, mut client, _state) = noise_peer_pair().await;
    write_frame(&mut client, &[]).await.unwrap();
    let err = peer
        .read_line()
        .await
        .expect_err("empty frame must be refused, not EOF");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_clean_eof_is_none() {
    let (mut peer, client, _state) = noise_peer_pair().await;
    drop(client);
    assert_eq!(peer.read_line().await.unwrap(), None);
}

#[tokio::test]
async fn noise_peer_tx_mid_frame_eof_is_invalid_data_not_none() {
    // Header promises 20 bytes, 5 arrive, peer vanishes: truncation,
    // not a clean disconnect.
    let (mut peer, mut client, _state) = noise_peer_pair().await;
    client.write_all(&20u32.to_be_bytes()).await.unwrap();
    client.write_all(&[1, 2, 3, 4, 5]).await.unwrap();
    drop(client);
    let err = peer
        .read_line()
        .await
        .expect_err("mid-frame EOF must be refused, not EOF");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_oversized_frame_header_is_refused() {
    let (mut peer, mut client, _state) = noise_peer_pair().await;
    client
        .write_all(&((NOISE_MAX_FRAME + 1) as u32).to_be_bytes())
        .await
        .unwrap();
    let err = peer.read_line().await.expect_err("oversized frame");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_non_utf8_plaintext_is_refused() {
    // Authenticated but not UTF-8: the decrypt succeeds, the text
    // conversion refuses. Unlike the plain path, no lossy decode here.
    let (mut peer, mut client, mut client_state) = noise_peer_pair().await;
    client_send(&mut client, &mut client_state, &[0xff, 0xfe]).await;
    let err = peer.read_line().await.expect_err("non-UTF8 plaintext");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_peer_tx_plain_round_trip_and_eof() {
    let (server, mut client) = tcp_pair().await;
    let mut peer = PeerTx::Plain(BufReader::new(server));
    peer.send_line("{\"event\":\"plain\"}").await.unwrap();
    let mut got = [0u8; 18];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"{\"event\":\"plain\"}\n");
    client.write_all(b"{\"op\":\"uplink\"}\n").await.unwrap();
    assert_eq!(
        peer.read_line().await.unwrap().as_deref(),
        Some("{\"op\":\"uplink\"}\n")
    );
    drop(client);
    assert_eq!(peer.read_line().await.unwrap(), None);
}
