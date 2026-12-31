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
    assert_eq!(frame, [] as [u8; 0]);
}

#[tokio::test]
async fn noise_frame_clean_eof_before_header_is_unexpected_eof() {
    let (a, mut b) = tokio::io::duplex(64);
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = read_frame(&mut b).await.expect_err("clean EOF");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn noise_frame_partial_header_eof_is_truncation_not_clean_eof() {
    // Two of four length bytes, then the peer vanishes mid-frame. This
    // must not read as a clean disconnect.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&[0, 0]).await.unwrap();
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = read_frame(&mut b).await.expect_err("partial header");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_frame_truncated_payload_eof_is_truncation_not_clean_eof() {
    // Header promises 10 payload bytes; 4 arrive, then EOF.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&10u32.to_be_bytes()).await.unwrap();
    a.write_all(&[1, 2, 3, 4]).await.unwrap();
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = read_frame(&mut b).await.expect_err("truncated payload");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // Header complete, zero payload bytes, then EOF: still truncation —
    // the frame boundary was crossed once the length was read.
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&10u32.to_be_bytes()).await.unwrap();
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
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
        .expect_err("garbage msg1 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // An empty frame is refused the same way, not read as EOF.
    let (mut a, mut b) = tokio::io::duplex(8192);
    write_frame(&mut a, &[]).await.unwrap();
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .expect_err("empty msg1 must be refused");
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
        .expect_err("oversized msg1 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_eof_before_msg1_is_unexpected_eof() {
    let (a, mut b) = tokio::io::duplex(64);
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .expect_err("EOF before msg1");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn noise_responder_truncated_msg1_frame_is_invalid_data() {
    let (mut a, mut b) = tokio::io::duplex(64);
    a.write_all(&32u32.to_be_bytes()).await.unwrap();
    a.write_all(&[7u8; 10]).await.unwrap();
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = noise_handshake_responder(&mut b, PSK)
        .await
        .expect_err("truncated msg1");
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
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = responder
        .await
        .unwrap()
        .expect_err("msg2 write to a vanished peer");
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
        .expect_err("garbage msg3 must be refused");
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
        .expect_err("tampered msg3 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_responder_eof_before_msg3_is_unexpected_eof() {
    let (a, _hs, responder) = responder_awaiting_msg3().await;
    drop(a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = responder.await.unwrap().expect_err("EOF before msg3");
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
        .expect_err("silent peer must time out");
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
        .expect_err("garbage msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    // An empty msg2 frame is refused the same way, not read as EOF.
    let (mut b, initiator) = initiator_awaiting_msg2().await;
    write_frame(&mut b, &[]).await.unwrap();
    let err = initiator
        .await
        .unwrap()
        .expect_err("empty msg2 must be refused");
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
        .expect_err("oversized msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_initiator_eof_before_msg2_is_unexpected_eof() {
    let (b, initiator) = initiator_awaiting_msg2().await;
    drop(b); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = initiator.await.unwrap().expect_err("EOF before msg2");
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
        .expect_err("tampered msg2 must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn noise_initiator_write_to_vanished_peer_is_broken_pipe() {
    // Peer end dropped before the initiator task runs: the selector
    // byte write itself is refused.
    let (mut a, b) = tokio::io::duplex(64);
    drop(b); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = noise_handshake_initiator(&mut a, PSK)
        .await
        .expect_err("write to a vanished peer");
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
    drop(b); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = initiator
        .await
        .unwrap()
        .expect_err("msg3 write to a vanished peer");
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
    drop(reader); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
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
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let mut reader = BufReader::new(server);
    assert_eq!(
        read_bounded_line(&mut reader).await.unwrap().as_deref(),
        Some("{\"op\":\"disc")
    );
    // Nothing at all before EOF is the only None.
    let (server, client) = tcp_pair().await;
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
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
async fn peer_tx_can_carry_boundaries_match_each_transport_cap() {
    // Noise: plaintext cap is frame cap minus the 16-byte tag, and
    // a line exactly at it is deliverable. Plain: the appended
    // newline counts against the bounded reader's cap, so the
    // largest deliverable line is one byte under it.
    let (peer, _client, _state) = noise_peer_pair().await;
    assert!(peer.can_carry(&"x".repeat(NOISE_MAX_FRAME - 16)));
    assert!(!peer.can_carry(&"x".repeat(NOISE_MAX_FRAME - 15)));
    let (server, _client) = tcp_pair().await;
    let plain = PeerTx::new_plain(BufReader::new(server));
    assert!(plain.can_carry(&"x".repeat(PLAIN_MAX_LINE - 1)));
    assert!(!plain.can_carry(&"x".repeat(PLAIN_MAX_LINE)));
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
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert_eq!(peer.read_line().await.unwrap(), None);
}

#[tokio::test]
async fn noise_peer_tx_mid_frame_eof_is_invalid_data_not_none() {
    // Header promises 20 bytes, 5 arrive, peer vanishes: truncation,
    // not a clean disconnect.
    let (mut peer, mut client, _state) = noise_peer_pair().await;
    client.write_all(&20u32.to_be_bytes()).await.unwrap();
    client.write_all(&[1, 2, 3, 4, 5]).await.unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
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
    let mut peer = PeerTx::new_plain(BufReader::new(server));
    peer.send_line("{\"event\":\"plain\"}").await.unwrap();
    let mut got = [0u8; 18];
    client.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"{\"event\":\"plain\"}\n");
    client.write_all(b"{\"op\":\"uplink\"}\n").await.unwrap();
    assert_eq!(
        peer.read_line().await.unwrap().as_deref(),
        Some("{\"op\":\"uplink\"}\n")
    );
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert_eq!(peer.read_line().await.unwrap(), None);
}

// ── Cancellation safety: phase-3 select! / phase-1 timeout ──────────
//
// handle_peer phase 3 races conn.read_line() against broadcast and
// heartbeat in one select!, and phase 1 races it against the
// discovery deadline; the client loop races its read against uplink
// and shutdown. Cancelling a read that already consumed part of a
// line/frame must not lose those bytes: the next read resumes the
// same line/frame. A split uplink (large line, slow segment) that
// straddles a heartbeat otherwise loses its prefix (plain) or
// desyncs framing and drops the peer (noise).

#[tokio::test]
async fn plain_peer_tx_cancelled_read_keeps_partial_line() {
    let (server, mut client) = tcp_pair().await;
    let mut peer = PeerTx::new_plain(BufReader::new(server));
    client
        .write_all(b"{\"op\":\"uplink\",\"id\":")
        .await
        .unwrap();
    // The read consumes the partial line, then the deadline (standing
    // in for a winning select! branch) cancels it.
    let cancelled =
        tokio::time::timeout(std::time::Duration::from_millis(100), peer.read_line()).await;
    assert!(cancelled.is_err(), "partial line must not complete a read");
    client.write_all(b"7}\n").await.unwrap();
    assert_eq!(
        peer.read_line().await.unwrap().as_deref(),
        Some("{\"op\":\"uplink\",\"id\":7}\n"),
        "cancelled read must resume the same line, prefix intact"
    );
}

#[tokio::test]
async fn noise_peer_tx_cancelled_read_keeps_partial_frame() {
    let (mut peer, mut client, mut client_state) = noise_peer_pair().await;
    let mut out = vec![0u8; 128];
    let n = client_state
        .write_message(b"{\"op\":\"uplink\",\"id\":7}", &mut out)
        .unwrap();
    let mut frame = (n as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&out[..n]);
    // Split inside the header first, cancel, then split inside the
    // payload and cancel again: both resumes must keep framing.
    client.write_all(&frame[..2]).await.unwrap();
    let cancelled =
        tokio::time::timeout(std::time::Duration::from_millis(100), peer.read_line()).await;
    assert!(
        cancelled.is_err(),
        "partial header must not complete a read"
    );
    let split = frame.len() - 3;
    client.write_all(&frame[2..split]).await.unwrap();
    let cancelled =
        tokio::time::timeout(std::time::Duration::from_millis(100), peer.read_line()).await;
    assert!(
        cancelled.is_err(),
        "partial payload must not complete a read"
    );
    client.write_all(&frame[split..]).await.unwrap();
    assert_eq!(
        peer.read_line().await.unwrap().as_deref(),
        Some("{\"op\":\"uplink\",\"id\":7}"),
        "cancelled reads must resume the same frame, framing intact"
    );
}

// ── M6: noise-psk-v2 - Argon2id PSK, per-device keys, v1 read-only ───

/// Passphrase used by the v2 tests; long enough that Argon2id parameters,
/// not length, decide the cost.
const V2_PASS: &str = "correct-horse-battery-staple-v2";

/// A deterministic salt for the derivation tests (never generated from RNG).
fn salt_of(byte: u8) -> [u8; LAN_PSK_SALT_LEN] {
    [byte; LAN_PSK_SALT_LEN]
}

/// A fresh random 32-byte static secret, the way a device that has not yet
/// been given a store salt would hold its own key.
fn fresh_secret_hex() -> String {
    let mut secret = [0u8; 32];
    rand::Rng::fill_bytes(&mut rand::rng(), &mut secret);
    hex::encode(secret)
}

/// Read the peer's selector byte, assert it negotiates v2, then run the v2
/// responder - exactly what phase 0 does in production.
async fn serve_v2<S>(
    stream: &mut S,
    cfg: &PskV2Config,
) -> std::io::Result<(snow::TransportState, Option<[u8; 32]>)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut sel = [0u8; 1];
    stream.read_exact(&mut sel).await?;
    assert_eq!(negotiate_version(sel[0], true), Some(PskVersion::V2));
    noise_handshake_responder_v2(stream, cfg).await
}

#[test]
fn v2_psk_matches_for_the_same_salt_and_differs_across_salts_and_passphrases() {
    let a = derive_psk_v2(V2_PASS, &salt_of(0x11)).expect("derive");
    let same = derive_psk_v2(V2_PASS, &salt_of(0x11)).expect("derive");
    let other_salt = derive_psk_v2(V2_PASS, &salt_of(0x22)).expect("derive");
    let other_pass = derive_psk_v2("another-passphrase", &salt_of(0x11)).expect("derive");
    assert_eq!(
        a, same,
        "the same passphrase and salt must derive the same PSK on every start"
    );
    assert_ne!(
        a, other_salt,
        "the per-store salt must change the derived PSK"
    );
    assert_ne!(a, other_pass, "the passphrase must change the derived PSK");
}

#[test]
fn v2_psk_uses_argon2id_and_not_the_legacy_sha256() {
    let salt = salt_of(0x33);
    let key = derive_psk_v2(V2_PASS, &salt).expect("derive");
    // v1 was a bare SHA-256 of the passphrase: it must not reproduce v2.
    assert_ne!(key, noise_psk_bytes(V2_PASS));
    // Independent recomputation with the documented parameters: this fails if
    // anyone swaps the KDF, the algorithm or a cost constant.
    let params = argon2::Params::new(ARGON2_M_COST_KIB, ARGON2_T_COST, ARGON2_P_COST, Some(32))
        .expect("params");
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut expected = [0u8; 32];
    argon
        .hash_password_into(V2_PASS.as_bytes(), &salt, &mut expected)
        .expect("recompute");
    assert_eq!(
        key, expected,
        "v2 must be Argon2id with the documented parameters"
    );
}

// The floor comparisons below have constant operands by design: clippy's
// suggested `const { assert!(..) }` form turns lowering a cost constant into
// a build failure, not a test failure for whoever runs the suite. The level
// sits on the function because, as a statement attribute on `assert!`
// itself, rustc reports `unused_attribute`.
#[allow(clippy::assertions_on_constants)]
#[test]
fn v2_argon2_parameters_meet_the_documented_owasp_floor() {
    assert!(
        ARGON2_M_COST_KIB >= 19 * 1024,
        "memory cost is below the documented OWASP floor of 19 MiB"
    );
    assert!(ARGON2_T_COST >= 2, "iteration count is below 2");
    assert_eq!(ARGON2_P_COST, 1);
    assert_eq!(LAN_PSK_SALT_LEN, 16);
    // The prologue binds version and salt: both peers must hash the same bytes.
    let salt = salt_of(0x44);
    let prologue = v2_prologue(&salt);
    assert!(prologue.starts_with(NOISE_V2_PROLOGUE_TAG));
    assert!(prologue.ends_with(&salt));
    assert_eq!(
        prologue.len(),
        NOISE_V2_PROLOGUE_TAG.len() + LAN_PSK_SALT_LEN
    );
}

#[test]
fn negotiation_refuses_v1_and_refuses_to_serve_v2_as_v1() {
    // v1 serving is dropped (owner ruling 2026-12-26): the SHA-256 PSK
    // derivation is offline-brute-forceable from a captured handshake.
    assert_eq!(negotiate_version(NOISE_MAGIC_BYTE, false), None);
    assert_eq!(negotiate_version(NOISE_MAGIC_BYTE, true), None);
    // v2 only when this server holds v2 material.
    assert_eq!(
        negotiate_version(NOISE_V2_MAGIC_BYTE, true),
        Some(PskVersion::V2)
    );
    // THE ANTI-DOWNGRADE RULE: a v2 selector is refused, never answered v1.
    assert_eq!(negotiate_version(NOISE_V2_MAGIC_BYTE, false), None);
    // Anything else (the legacy cleartext hello included) is refused.
    assert_eq!(negotiate_version(b'{', true), None);
    assert_eq!(negotiate_version(0x7f, true), None);
}

#[tokio::test]
async fn v1_selector_is_refused_even_on_a_v2_capable_server() {
    let (client, mut server) = tokio::io::duplex(8192);
    let srv = tokio::spawn(async move {
        let mut sel = [0u8; 1];
        server.read_exact(&mut sel).await.expect("selector");
        assert_eq!(negotiate_version(sel[0], true), None);
        Err::<(), _>(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "noise-psk-v1 removed",
        ))
    });
    let mut client = client;
    // The old peer gets no session: the responder refuses the selector
    // and drops the connection (its handshake then fails on EOF).
    let outcome = noise_handshake_initiator(&mut client, PSK).await;
    assert!(outcome.is_err(), "a v1 peer must not complete");
    assert!(srv.await.expect("join").is_err());
}

#[tokio::test]
async fn v2_handshake_completes_with_per_device_static_keys() {
    // One store: one salt, two different device identities.
    let (host, host_public_hex) = PskV2Config::generate(V2_PASS).expect("host");
    let salt_hex = host.salt_hex();
    let tablet_secret_hex = fresh_secret_hex();
    let tablet = PskV2Config::from_stored(V2_PASS, &salt_hex, &tablet_secret_hex).expect("tablet");
    assert_eq!(tablet.salt_hex(), salt_hex, "one store, one salt");
    let expected_host_public: [u8; 32] = hex::decode(&host_public_hex)
        .expect("hex")
        .try_into()
        .expect("32 bytes");

    let (mut client, mut server) = tokio::io::duplex(8192);
    let srv = tokio::spawn(async move { serve_v2(&mut server, &host).await });
    let (client_state, learned_host) = noise_handshake_initiator_v2(&mut client, &tablet)
        .await
        .expect("v2 handshake must complete");
    let (server_state, learned_tablet) = srv.await.expect("join").expect("v2 responder");
    assert_eq!(
        learned_host,
        Some(expected_host_public),
        "the initiator must learn the responder's own static key"
    );
    let first_learned_tablet =
        learned_tablet.expect("the responder must learn the initiator static");

    // The same device key, a second peer and a second handshake: what the peer
    // learns is the device identity, not a per-connection value.
    let second_peer =
        PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("second peer");
    let tablet_again =
        PskV2Config::from_stored(V2_PASS, &salt_hex, &tablet_secret_hex).expect("tablet again");
    let (mut client2, mut server2) = tokio::io::duplex(8192);
    let srv2 = tokio::spawn(async move { serve_v2(&mut server2, &second_peer).await });
    let (client_state2, _) = noise_handshake_initiator_v2(&mut client2, &tablet_again)
        .await
        .expect("second handshake");
    let (_, learned_tablet_again) = srv2.await.expect("join").expect("responder two");
    assert_eq!(
        learned_tablet_again,
        Some(first_learned_tablet),
        "the same device presents the same static key on every handshake"
    );
    drop(client_state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(server_state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(client_state2); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

#[tokio::test]
async fn downgrade_to_v1_fails_instead_of_silently_downgrading() {
    // A MITM that tells the client "the server is v1" cannot make both sides
    // agree: the v2 peer only speaks v2 and refuses the v1 transcript.
    // Only the host's salt is needed; the host config itself never serves.
    let salt_hex = PskV2Config::generate(V2_PASS).expect("host").0.salt_hex();
    let tablet = PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("tablet");
    let (mut client, mut server) = tokio::io::duplex(8192);
    let srv = tokio::spawn(async move {
        let mut sel = [0u8; 1];
        server.read_exact(&mut sel).await.expect("selector");
        // A v1-only server refuses this selector outright; serving v1 here
        // models a MITM that answered "speak v1" instead.
        assert_eq!(negotiate_version(sel[0], false), None);
        noise_handshake_responder(&mut server, V2_PASS).await
    });
    let outcome = noise_handshake_initiator_v2(&mut client, &tablet).await;
    assert!(
        outcome.is_err(),
        "a v2 peer must fail, not complete on the v1 transcript"
    );
    srv.abort();
}

#[tokio::test]
async fn v2_wrong_passphrase_fails_at_the_responder() {
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let salt_hex = host.salt_hex();
    let wrong = PskV2Config::from_stored("the-wrong-passphrase", &salt_hex, &fresh_secret_hex())
        .expect("wrong-passphrase config");

    let (mut client, mut server) = tokio::io::duplex(8192);
    let srv = tokio::spawn(async move { serve_v2(&mut server, &host).await });
    let _ = noise_handshake_initiator_v2(&mut client, &wrong).await;
    let refused = srv.await.expect("join");
    assert!(
        refused.is_err(),
        "the responder must refuse a peer with the wrong passphrase"
    );
}

#[tokio::test]
async fn v2_salt_mismatch_fails_before_a_session_exists() {
    // Same passphrase, different store salt: the prologue and the PSK differ,
    // so the handshake cannot verify.
    let (mut client, mut server) = tokio::io::duplex(8192);
    let (host_a, _) = PskV2Config::generate(V2_PASS).expect("host a");
    let (tablet_b, _) = PskV2Config::generate(V2_PASS).expect("tablet b");
    let srv = tokio::spawn(async move { serve_v2(&mut server, &host_a).await });
    let outcome = noise_handshake_initiator_v2(&mut client, &tablet_b).await;
    assert!(outcome.is_err(), "a salt mismatch must fail the handshake");
    srv.abort();
}

#[test]
fn corrupted_static_key_material_is_refused() {
    assert!(matches!(
        DeviceStaticKey::from_slice(&[0u8; 32]),
        Err(PskV2Error::StaticKeyZero)
    ));
    assert!(matches!(
        DeviceStaticKey::from_slice(&[7u8; 31]),
        Err(PskV2Error::StaticKeyLength)
    ));
    assert!(matches!(
        DeviceStaticKey::from_slice(&[7u8; 33]),
        Err(PskV2Error::StaticKeyLength)
    ));
    let salt_hex = hex::encode(salt_of(0x55));
    // A stored identity whose secret is a zero buffer must not build a config.
    assert!(matches!(
        PskV2Config::from_stored(V2_PASS, &salt_hex, &hex::encode([0u8; 32])),
        Err(PskV2Error::StaticKeyZero)
    ));
    // Non-hex or wrong-length salt/secret are refused, never truncated.
    assert!(matches!(
        PskV2Config::from_stored(V2_PASS, "ab", &hex::encode([1u8; 32])),
        Err(PskV2Error::Salt)
    ));
    assert!(matches!(
        PskV2Config::from_stored(V2_PASS, &salt_hex, "zz"),
        Err(PskV2Error::StaticKeyLength)
    ));
}

#[test]
fn sealed_v2_material_is_not_plaintext_and_round_trips() {
    let (cfg, _public) = PskV2Config::generate(V2_PASS).expect("generate");
    let secret_hex = hex::encode(cfg.static_key.secret);
    let sealed = cfg.seal().expect("seal");
    assert!(
        !sealed.contains(&secret_hex),
        "the static secret must never appear in the at-rest blob"
    );
    assert!(
        !sealed.contains("static_secret"),
        "the blob must be sealed, not the JSON that was sealed"
    );
    let again = cfg.seal().expect("seal again");
    assert_ne!(sealed, again, "each seal uses a fresh nonce");
    let reopened = PskV2Config::unseal(V2_PASS, &sealed).expect("unseal");
    assert_eq!(
        reopened.salt_hex(),
        cfg.salt_hex(),
        "the salt is generated once and reused"
    );
    assert_eq!(
        hex::encode(reopened.static_key.secret),
        secret_hex,
        "the per-device static key survives the seal"
    );
    // A tampered blob must not open (AEAD tag).
    let mut bytes = sealed.into_bytes();
    let last = bytes.len() - 1;
    bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
    let tampered = String::from_utf8(bytes).expect("ascii");
    assert!(PskV2Config::unseal(V2_PASS, &tampered).is_err());
}
#[test]
fn the_pin_list_parses_only_a_json_array_of_32_byte_hex_keys() {
    assert_eq!(
        PskV2Config::parse_pinned_peers(None).unwrap(),
        [] as [[u8; 32]; 0]
    );
    assert_eq!(
        PskV2Config::parse_pinned_peers(Some("   ")).unwrap(),
        [] as [[u8; 32]; 0]
    );
    assert_eq!(
        PskV2Config::parse_pinned_peers(Some("[]")).unwrap(),
        [] as [[u8; 32]; 0]
    );
    let key_hex = hex::encode([9u8; 32]);
    let parsed = PskV2Config::parse_pinned_peers(Some(&format!("[\"{key_hex}\"]"))).unwrap();
    assert_eq!(parsed, vec![[9u8; 32]]);
    assert!(PskV2Config::parse_pinned_peers(Some("\"not-an-array\"")).is_err());
    assert!(PskV2Config::parse_pinned_peers(Some("[\"zz\"]")).is_err());
    assert!(
        PskV2Config::parse_pinned_peers(Some("[\"0011\"]")).is_err(),
        "a key that is not 32 bytes must refuse, not be padded"
    );
}

#[test]
fn peer_key_policy_is_open_until_a_pin_exists() {
    let (config, public_hex) = PskV2Config::generate(V2_PASS).expect("config");
    assert!(
        config.peer_key_allowed(None),
        "an empty pin list is the enrolment mode and must not block"
    );
    assert!(!config.requires_pinning());

    let key: [u8; 32] = hex::decode(public_hex).unwrap().try_into().unwrap();
    let pinned = config.with_pinned_peers([key]);
    assert!(pinned.requires_pinning());
    assert!(
        pinned.peer_key_allowed(Some(&key)),
        "the pinned key is accepted"
    );
    assert!(
        !pinned.peer_key_allowed(Some(&[7u8; 32])),
        "a different device key must be refused once the list is closed"
    );
    assert!(
        !pinned.peer_key_allowed(None),
        "a handshake that reports no peer static key cannot be checked and must be refused"
    );
}

#[tokio::test]
async fn a_closed_pin_list_distinguishes_the_two_real_device_identities() {
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let salt_hex = host.salt_hex();
    let trusted =
        PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("trusted");
    let stranger =
        PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("stranger");

    let (mut client, mut server) = tokio::io::duplex(8192);
    let srv = tokio::spawn(async move { serve_v2(&mut server, &host).await });
    let (trusted_state, _) = noise_handshake_initiator_v2(&mut client, &trusted)
        .await
        .expect("trusted handshake");
    let (_, trusted_key) = srv.await.expect("join").expect("responder");
    let trusted_key = trusted_key.expect("the responder learns the trusted device key");

    let closed = PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex())
        .expect("host again")
        .with_pinned_peers([trusted_key]);
    assert!(closed.peer_key_allowed(Some(&trusted_key)));

    let host2 =
        PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("host two");
    let (mut client2, mut server2) = tokio::io::duplex(8192);
    let srv2 = tokio::spawn(async move { serve_v2(&mut server2, &host2).await });
    let (stranger_state, _) = noise_handshake_initiator_v2(&mut client2, &stranger)
        .await
        .expect("stranger handshake");
    let (_, stranger_key) = srv2.await.expect("join").expect("responder two");
    let stranger_key = stranger_key.expect("the responder learns the stranger key");

    assert_ne!(stranger_key, trusted_key, "two devices, two identities");
    assert!(
        !closed.peer_key_allowed(Some(&stranger_key)),
        "the pinned store must refuse a second device identity"
    );
    drop(trusted_state);
    drop(stranger_state);
}

// -- LAN passphrase strength gate (re-exported from foundation) ------

#[test]
fn lan_passphrase_gate_refuses_weak_and_accepts_strong_sentence() {
    // The gate is reachable from the noise module that owns the
    // handshake it protects; the refusal matrix itself is pinned in
    // foundation::lan_passphrase tests.
    assert_eq!(
        validate_lan_passphrase("kasir1234567"),
        Err(LanPassphraseError::CommonPassword)
    );
    assert_eq!(
        validate_lan_passphrase("kucing oranye tidur di atas meja kayu"),
        Ok(())
    );
}

#[test]
fn existing_weak_passphrase_still_derives_v2_material() {
    // Strength is a set/change-door rule, never a startup rule: a
    // store that already holds a weak passphrase must keep deriving
    // its v2 material until the operator rotates it, not brick its
    // LAN on upgrade.
    assert!(validate_lan_passphrase("hunter2").is_err());
    let (_config, public_hex) =
        PskV2Config::generate("hunter2").expect("weak stored passphrase still derives");
    assert_eq!(public_hex.len(), 64);
}

// -- v2 handshake refusal matrix (production paths) ------------------

/// Spawn the production v2 responder and consume its salt announcement,
/// returning the peer end and the responder handle.
async fn v2_responder_awaiting_msg1() -> (
    tokio::io::DuplexStream,
    tokio::task::JoinHandle<std::io::Result<(snow::TransportState, Option<[u8; 32]>)>>,
) {
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let (mut client, mut server) = tokio::io::duplex(8192);
    let responder =
        tokio::spawn(async move { noise_handshake_responder_v2(&mut server, &host).await });
    let salt = read_frame(&mut client).await.expect("salt announcement");
    assert_eq!(salt.len(), LAN_PSK_SALT_LEN);
    (client, responder)
}

#[tokio::test]
async fn v2_responder_salt_write_to_vanished_peer_is_broken_pipe() {
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let (client, mut server) = tokio::io::duplex(64);
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = noise_handshake_responder_v2(&mut server, &host)
        .await
        .expect_err("salt write to a vanished peer");
    assert_eq!(err.kind(), ErrorKind::BrokenPipe, "got {err}");
}

#[tokio::test]
async fn v2_responder_eof_before_msg1_is_unexpected_eof() {
    let (client, responder) = v2_responder_awaiting_msg1().await;
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = responder.await.unwrap().expect_err("EOF before v2 msg1");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn v2_responder_garbage_msg1_is_refused() {
    // A well-formed frame carrying garbage is a cryptographic refusal,
    // not an EOF: no session, and the step is named for the peer log.
    let (mut client, responder) = v2_responder_awaiting_msg1().await;
    write_frame(&mut client, &[0xaa; 10]).await.unwrap();
    let err = responder.await.unwrap().expect_err("garbage v2 msg1");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    assert!(err.to_string().contains("v2 msg1"), "got {err}");
    // An empty msg1 frame is refused the same way, not read as EOF.
    let (mut client, responder) = v2_responder_awaiting_msg1().await;
    write_frame(&mut client, &[]).await.unwrap();
    let err = responder.await.unwrap().expect_err("empty v2 msg1");
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
}

#[tokio::test]
async fn v2_responder_msg2_write_to_vanished_peer_is_broken_pipe() {
    // A genuine msg1 (built from the announced salt), then the peer
    // vanishes before msg2 can be written.
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let salt_hex = host.salt_hex();
    let (mut client, mut server) = tokio::io::duplex(8192);
    let responder =
        tokio::spawn(async move { noise_handshake_responder_v2(&mut server, &host).await });
    let _salt = read_frame(&mut client).await.expect("salt announcement");
    let tablet = PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("tablet");
    let mut hs = v2_initiator_state(&tablet).expect("initiator state");
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = responder
        .await
        .unwrap()
        .expect_err("msg2 write to a vanished peer");
    assert_eq!(err.kind(), ErrorKind::BrokenPipe, "got {err}");
}

#[tokio::test]
async fn v2_responder_eof_before_msg3_is_unexpected_eof() {
    // Genuine msg1/msg2 exchange, then the peer vanishes instead of
    // sending the PSK-authenticating msg3: no session is handed back.
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let salt_hex = host.salt_hex();
    let (mut client, mut server) = tokio::io::duplex(8192);
    let responder =
        tokio::spawn(async move { noise_handshake_responder_v2(&mut server, &host).await });
    let _salt = read_frame(&mut client).await.expect("salt announcement");
    let tablet = PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("tablet");
    let mut hs = v2_initiator_state(&tablet).expect("initiator state");
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    let msg2 = read_frame(&mut client).await.expect("msg2");
    let mut pt = vec![0u8; msg2.len()];
    hs.read_message(&msg2, &mut pt).unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = responder.await.unwrap().expect_err("EOF before v2 msg3");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof, "got {err}");
}

#[tokio::test]
async fn v2_passphrase_initiator_refuses_malformed_salt_announcement() {
    // The tablet shape: selector out, then the responder's salt frame
    // decides derivation. A short or long frame must refuse by name
    // rather than derive a PSK from padded/truncated salt.
    for announced in [
        vec![0x11; LAN_PSK_SALT_LEN - 1],
        vec![0x11; LAN_PSK_SALT_LEN + 1],
    ] {
        let (mut client, mut server) = tokio::io::duplex(8192);
        let initiator = tokio::spawn(async move {
            noise_handshake_initiator_v2_passphrase(
                &mut client,
                V2_PASS,
                &fresh_secret_hex(),
                &mut V2InitiatorCache::default(),
            )
            .await
        });
        let mut sel = [0u8; 1];
        server.read_exact(&mut sel).await.unwrap();
        assert_eq!(sel[0], NOISE_V2_MAGIC_BYTE);
        write_frame(&mut server, &announced).await.unwrap();
        let err = match initiator.await.unwrap() {
            Ok(_) => panic!("malformed salt announcement must refuse"),
            Err(e) => e,
        };
        assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
        assert!(
            err.to_string().contains(&format!(
                "expected {LAN_PSK_SALT_LEN} salt bytes, got {}",
                announced.len()
            )),
            "got {err}"
        );
    }
    // EOF instead of a salt frame is a vanished peer, not a refusal
    // to derive: UnexpectedEof, so the caller can tell them apart.
    let (mut client, mut server) = tokio::io::duplex(8192);
    let initiator = tokio::spawn(async move {
        noise_handshake_initiator_v2_passphrase(
            &mut client,
            V2_PASS,
            &fresh_secret_hex(),
            &mut V2InitiatorCache::default(),
        )
        .await
    });
    let mut sel = [0u8; 1];
    server.read_exact(&mut sel).await.unwrap();
    drop(server); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert_eq!(err_kind(initiator.await.unwrap()), ErrorKind::UnexpectedEof);
    // And a peer that is already gone refuses the selector write itself.
    let (mut client, server) = tokio::io::duplex(64);
    drop(server); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let outcome = noise_handshake_initiator_v2_passphrase(
        &mut client,
        V2_PASS,
        &fresh_secret_hex(),
        &mut V2InitiatorCache::default(),
    )
    .await;
    assert_eq!(err_kind(outcome), ErrorKind::BrokenPipe);
}

#[test]
fn v2_initiator_cache_derives_once_per_salt_until_proven_then_pins_it() {
    // Pointer identity is the derivation counter: a cache hit returns
    // the same allocation, a derivation builds a new one. No timing
    // assertions.
    let secret = fresh_secret_hex();
    let mut cache = V2InitiatorCache::default();
    let first = cache
        .material_for(V2_PASS, &secret, salt_of(0x11))
        .expect("first derivation");
    let retry = cache
        .material_for(V2_PASS, &secret, salt_of(0x11))
        .expect("same-salt retry");
    assert!(
        std::sync::Arc::ptr_eq(&first, &retry),
        "same salt must reuse material even if no handshake completed"
    );
    // Unproven, a different announced salt is trust-on-first-use: it
    // derives (the store may have been re-provisioned before this
    // device ever connected) and replaces the cached material.
    let churned = cache
        .material_for(V2_PASS, &secret, salt_of(0x22))
        .expect("unproven fresh salt derives");
    assert!(!std::sync::Arc::ptr_eq(&first, &churned));
    // Once proven, the salt is pinned: fresh salts refuse before any
    // derivation and the proven allocation survives untouched.
    cache.mark_proven();
    let err = match cache.material_for(V2_PASS, &secret, salt_of(0x33)) {
        Ok(_) => panic!("proven cache must refuse a fresh salt"),
        Err(e) => e,
    };
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    let again = cache
        .material_for(V2_PASS, &secret, salt_of(0x22))
        .expect("proven salt still served");
    assert!(std::sync::Arc::ptr_eq(&churned, &again));
}

#[tokio::test]
async fn v2_passphrase_initiator_fresh_salt_after_proven_material_must_refuse() {
    // Salt churn: once this device holds derived material for the
    // store salt, a responder announcing a different (fresh) salt on
    // every reconnect must not make the initiator run Argon2id again
    // and complete on the new salt. The announced salt is public and
    // unauthenticated at that point, so deriving from it is work an
    // unauthenticated fake server can force at reconnect cadence.
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let secret = fresh_secret_hex();
    let mut cache = V2InitiatorCache::default();
    let proven = cache
        .material_for(V2_PASS, &secret, host.material.salt)
        .expect("derive for the store salt");
    cache.mark_proven();
    let (fake, _) = PskV2Config::generate(V2_PASS).expect("fake host");
    assert_ne!(fake.salt_hex(), host.salt_hex(), "fresh salt each time");
    let (mut client, mut server) = tokio::io::duplex(8192);
    let responder = tokio::spawn(async move { serve_v2(&mut server, &fake).await });
    let outcome =
        noise_handshake_initiator_v2_passphrase(&mut client, V2_PASS, &secret, &mut cache).await;
    // The refusal must not have replaced (or re-derived) the proven
    // material: the same allocation is still cached for the store salt.
    let again = cache
        .material_for(V2_PASS, &secret, host.material.salt)
        .expect("proven material still cached");
    assert!(
        std::sync::Arc::ptr_eq(&proven, &again),
        "fresh-salt churn must not evict or re-derive proven material"
    );
    let err = match outcome {
        Ok(_) => panic!("fresh salt after cached material must refuse, not derive and complete"),
        Err(e) => e,
    };
    assert_eq!(err.kind(), ErrorKind::InvalidData, "got {err}");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(
        responder.await.expect("join").is_err(),
        "the fake responder must not get a session"
    );
}

#[tokio::test]
async fn v2_initiator_msg3_write_to_vanished_peer_is_broken_pipe() {
    // Genuine salt + msg2 from a hand-driven responder, then the peer
    // vanishes before the PSK-authenticating msg3 is written.
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let salt_hex = host.salt_hex();
    let tablet = PskV2Config::from_stored(V2_PASS, &salt_hex, &fresh_secret_hex()).expect("tablet");
    let (mut client, mut server) = tokio::io::duplex(8192);
    let initiator =
        tokio::spawn(async move { noise_handshake_initiator_v2(&mut client, &tablet).await });
    let mut sel = [0u8; 1];
    server.read_exact(&mut sel).await.unwrap();
    assert_eq!(sel[0], NOISE_V2_MAGIC_BYTE);
    write_frame(&mut server, &host.material.salt).await.unwrap();
    let msg1 = read_frame(&mut server).await.expect("msg1");
    let mut hs = v2_responder_state(&host).expect("responder state");
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    hs.read_message(&msg1, &mut buf).unwrap();
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut server, &buf[..n]).await.unwrap();
    drop(server); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = initiator
        .await
        .unwrap()
        .expect_err("msg3 write to a vanished peer");
    assert_eq!(err.kind(), ErrorKind::BrokenPipe, "got {err}");
}

#[test]
fn sealed_material_with_unsupported_version_is_refused() {
    // A blob sealed by a newer build (v3) must refuse by version, not
    // be misread as v2 shape; a version past u8 (258) must not wrap
    // around to 2 and open either.
    for (version, expected) in [(3u64, 3u8), (258, 0)] {
        let payload = serde_json::json!({
            "v": version,
            "salt": hex::encode(salt_of(0x66)),
            "static_secret": hex::encode([7u8; 32]),
        });
        let sealed = kasirmu_core::crypto::encrypt_lan_psk(&payload.to_string())
            .expect("seal foreign-version payload");
        assert!(
            matches!(
                PskV2Config::unseal(V2_PASS, &sealed),
                Err(PskV2Error::UnsupportedVersion(v)) if v == expected
            ),
            "version {version} must refuse as UnsupportedVersion({expected})"
        );
    }
}

#[test]
fn pinned_peers_hex_reports_the_folded_set_for_the_startup_log() {
    let (config, _) = PskV2Config::generate(V2_PASS).expect("config");
    assert!(config.pinned_peers_hex().is_empty());
    let pinned = config.with_pinned_peers([[0xabu8; 32], [0x01u8; 32], [0xabu8; 32]]);
    assert_eq!(
        pinned.pinned_peers_hex(),
        vec![hex::encode([0xabu8; 32]), hex::encode([0x01u8; 32])],
        "duplicates fold, order is kept, hex is lowercase"
    );
}

// -- Handshake stage timeouts (stalled peer, paused clock) ------------

/// A duplex end that goes silent once a byte budget is spent: writes
/// past `write_budget` (or reads past `read_budget`) pend forever, the
/// way a peer that stopped reading / stopped sending mid-handshake
/// presents. `None` is an unlimited budget. Budgets are chosen on frame
/// boundaries (selector 1 byte, salt frame 20, msg1 frame 52), so the
/// stall lands exactly on the stage under test.
struct StallStream {
    inner: tokio::io::DuplexStream,
    write_budget: Option<usize>,
    read_budget: Option<usize>,
}

impl StallStream {
    fn new(
        inner: tokio::io::DuplexStream,
        write_budget: Option<usize>,
        read_budget: Option<usize>,
    ) -> Self {
        Self {
            inner,
            write_budget,
            read_budget,
        }
    }
}

impl tokio::io::AsyncRead for StallStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.read_budget == Some(0) {
            return std::task::Poll::Pending;
        }
        let before = buf.filled().len();
        let result = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        if let std::task::Poll::Ready(Ok(())) = result
            && let Some(budget) = &mut self.read_budget
        {
            *budget = budget.saturating_sub(buf.filled().len() - before);
        }
        result
    }
}

impl tokio::io::AsyncWrite for StallStream {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let allowed = match self.write_budget {
            Some(0) => return std::task::Poll::Pending,
            Some(budget) => budget.min(buf.len()),
            None => buf.len(),
        };
        let result = std::pin::Pin::new(&mut self.inner).poll_write(cx, &buf[..allowed]);
        if let std::task::Poll::Ready(Ok(written)) = result
            && let Some(budget) = &mut self.write_budget
        {
            *budget = budget.saturating_sub(written);
        }
        result
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Every handshake stage is bounded: a peer that stalls at `stage`
/// surfaces as `TimedOut` naming that stage, never as a hang and never
/// as a session. The paused clock makes the 5s bound instant.
fn assert_stage_timeout<T>(result: std::io::Result<T>, stage: &str) {
    match result {
        Ok(_) => panic!("stalled {stage} must time out, got Ok"),
        Err(e) => {
            assert_eq!(e.kind(), ErrorKind::TimedOut, "{stage}: got {e}");
            assert_eq!(
                e.to_string(),
                format!("noise handshake {stage} timed out"),
                "the stalled stage must be named for the peer log"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn v2_responder_stalled_stages_time_out_by_name() {
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let host = std::sync::Arc::new(host);
    let tablet =
        PskV2Config::from_stored(V2_PASS, &host.salt_hex(), &fresh_secret_hex()).expect("tablet");

    // Salt announcement write stalls (peer never reads).
    let (_client, server) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(server, Some(0), None);
    assert_stage_timeout(
        noise_handshake_responder_v2(&mut stall, &host).await,
        "v2 salt write",
    );

    // Msg2 write stalls after a genuine msg1.
    let (mut client, server) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(server, Some(20), None);
    let host2 = std::sync::Arc::clone(&host);
    let responder =
        tokio::spawn(async move { noise_handshake_responder_v2(&mut stall, &host2).await });
    let _salt = read_frame(&mut client).await.expect("salt announcement");
    let mut hs = v2_initiator_state(&tablet).expect("initiator state");
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    assert_stage_timeout(responder.await.unwrap(), "v2 msg2 write");

    // Msg3 never arrives after a genuine msg1/msg2 exchange.
    let (mut client, server) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(server, None, Some(52));
    let host3 = std::sync::Arc::clone(&host);
    let responder =
        tokio::spawn(async move { noise_handshake_responder_v2(&mut stall, &host3).await });
    let _salt = read_frame(&mut client).await.expect("salt announcement");
    let mut hs = v2_initiator_state(&tablet).expect("initiator state");
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    let _msg2 = read_frame(&mut client).await.expect("msg2");
    assert_stage_timeout(responder.await.unwrap(), "v2 msg3 read");
}

#[tokio::test(start_paused = true)]
async fn v2_initiator_stalled_stages_time_out_by_name() {
    let (host, _) = PskV2Config::generate(V2_PASS).expect("host");
    let tablet =
        PskV2Config::from_stored(V2_PASS, &host.salt_hex(), &fresh_secret_hex()).expect("tablet");
    let tablet = std::sync::Arc::new(tablet);

    // Selector write stalls, both initiator shapes.
    let (_server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(0), None);
    assert_stage_timeout(
        noise_handshake_initiator_v2(&mut stall, &tablet).await,
        "v2 selector write",
    );
    let (_server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(0), None);
    assert_stage_timeout(
        noise_handshake_initiator_v2_passphrase(
            &mut stall,
            V2_PASS,
            &fresh_secret_hex(),
            &mut V2InitiatorCache::default(),
        )
        .await,
        "v2 selector write",
    );

    // Msg1 write stalls after the selector and salt announcement.
    let (mut server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(1), None);
    let tablet2 = std::sync::Arc::clone(&tablet);
    let initiator =
        tokio::spawn(async move { noise_handshake_initiator_v2(&mut stall, &tablet2).await });
    let mut sel = [0u8; 1];
    server.read_exact(&mut sel).await.unwrap();
    write_frame(&mut server, &host.material.salt).await.unwrap();
    assert_stage_timeout(initiator.await.unwrap(), "v2 msg1 write");

    // Msg2 never arrives after a genuine msg1.
    let (mut server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, None, Some(20));
    let tablet3 = std::sync::Arc::clone(&tablet);
    let initiator =
        tokio::spawn(async move { noise_handshake_initiator_v2(&mut stall, &tablet3).await });
    server.read_exact(&mut sel).await.unwrap();
    write_frame(&mut server, &host.material.salt).await.unwrap();
    let _msg1 = read_frame(&mut server).await.expect("msg1");
    assert_stage_timeout(initiator.await.unwrap(), "v2 msg2 read");

    // Msg3 write stalls after a genuine msg2.
    let (mut server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(53), None);
    let tablet4 = std::sync::Arc::clone(&tablet);
    let initiator =
        tokio::spawn(async move { noise_handshake_initiator_v2(&mut stall, &tablet4).await });
    server.read_exact(&mut sel).await.unwrap();
    write_frame(&mut server, &host.material.salt).await.unwrap();
    let msg1 = read_frame(&mut server).await.expect("msg1");
    let mut hs = v2_responder_state(&host).expect("responder state");
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    hs.read_message(&msg1, &mut buf).unwrap();
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut server, &buf[..n]).await.unwrap();
    assert_stage_timeout(initiator.await.unwrap(), "v2 msg3 write");
}

#[tokio::test(start_paused = true)]
async fn v1_handshake_stalled_stages_time_out_by_name() {
    // Responder: msg2 write stalls after a genuine msg1.
    let (mut client, server) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(server, Some(0), None);
    let responder = tokio::spawn(async move { noise_handshake_responder(&mut stall, PSK).await });
    let mut hs = snow_initiator(PSK);
    let mut buf = vec![0u8; NOISE_MAX_FRAME];
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    assert_stage_timeout(responder.await.unwrap(), "msg2 write");

    // Responder: msg3 never arrives after a genuine msg1/msg2.
    let (mut client, server) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(server, None, Some(52));
    let responder = tokio::spawn(async move { noise_handshake_responder(&mut stall, PSK).await });
    let mut hs = snow_initiator(PSK);
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut client, &buf[..n]).await.unwrap();
    let _msg2 = read_frame(&mut client).await.expect("msg2");
    assert_stage_timeout(responder.await.unwrap(), "msg3 read");

    // Initiator: selector write stalls.
    let (_server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(0), None);
    assert_stage_timeout(
        noise_handshake_initiator(&mut stall, PSK).await,
        "selector write",
    );

    // Initiator: msg1 write stalls after the selector.
    let (mut server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(1), None);
    let initiator = tokio::spawn(async move { noise_handshake_initiator(&mut stall, PSK).await });
    let mut sel = [0u8; 1];
    server.read_exact(&mut sel).await.unwrap();
    assert_stage_timeout(initiator.await.unwrap(), "msg1 write");

    // Initiator: msg2 never arrives after a genuine msg1.
    let (mut server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, None, Some(0));
    let initiator = tokio::spawn(async move { noise_handshake_initiator(&mut stall, PSK).await });
    server.read_exact(&mut sel).await.unwrap();
    let _msg1 = read_frame(&mut server).await.expect("msg1");
    assert_stage_timeout(initiator.await.unwrap(), "msg2 read");

    // Initiator: msg3 write stalls after a genuine msg2.
    let (mut server, client) = tokio::io::duplex(8192);
    let mut stall = StallStream::new(client, Some(53), None);
    let initiator = tokio::spawn(async move { noise_handshake_initiator(&mut stall, PSK).await });
    server.read_exact(&mut sel).await.unwrap();
    let msg1 = read_frame(&mut server).await.expect("msg1");
    let mut hs = snow_responder(PSK);
    hs.read_message(&msg1, &mut buf).unwrap();
    let n = hs.write_message(&[], &mut buf).unwrap();
    write_frame(&mut server, &buf[..n]).await.unwrap();
    assert_stage_timeout(initiator.await.unwrap(), "msg3 write");
}
