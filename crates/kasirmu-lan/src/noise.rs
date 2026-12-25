//! noise-psk-v1 transport: the encrypted LAN wire extracted from
//! `lib.rs` so the forwarder file stays within the house size limit.
//!
//! Owns the protocol selector byte, the `Noise_XXpsk3_25519_ChaChaPoly_SHA256`
//! responder handshake, the 4-byte length-prefixed frame codec, and the
//! [`PeerTx`] write surface (plain newline-delimited JSON vs encrypted
//! frames). Behaviour is byte-for-byte the original; `lib_tests.rs`
//! exercises it through `handle_peer`.

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use sha2::{Digest, Sha256};

/// Noise-PSK-v1 protocol selector byte. A peer whose first stream byte
/// is this value negotiates the encrypted transport; any other byte —
/// including the '{' that opened the removed legacy cleartext hello —
/// is refused.
pub(crate) const NOISE_MAGIC_BYTE: u8 = 0x01;

/// Noise handshake pattern for the `noise-psk-v1` LAN transport.
///
/// `XXpsk3` = mutual ephemeral key exchange with the pre-shared key
/// mixed into message 3: the PSK never crosses the wire, and a peer
/// without it cannot complete the handshake. This is the only PSK
/// transport (G2 removed the legacy cleartext hello).
pub(crate) const NOISE_PATTERN: &str = "Noise_XXpsk3_25519_ChaChaPoly_SHA256";

/// Maximum frame (ciphertext) size — the Noise protocol hard cap
/// (65535 bytes, enforced by snow's `write_message`/`read_message`).
pub(crate) const NOISE_MAX_FRAME: usize = 65535;

/// Largest newline-delimited line the PLAIN (cleartext) transport will accept.
///
/// The Noise path has always been capped by [`NOISE_MAX_FRAME`]; the plain path
/// used `BufReader::read_line`, which grows a `String` until it meets a newline.
/// Before the PSK handshake completes — and in every plain session after it —
/// a peer could therefore make this process allocate without bound.
pub(crate) const PLAIN_MAX_LINE: usize = 65535;

/// Read one newline-terminated line from a plain TCP peer, refusing to buffer
/// more than [`PLAIN_MAX_LINE`] bytes.
///
/// Returns `Ok(None)` on a clean EOF before any byte, `Err(InvalidData)` once
/// the cap is crossed (the peer is dropped), and `Ok(Some(line))` otherwise —
/// the trailing newline is kept, matching what `read_line` used to return.
pub(crate) async fn read_bounded_line(
    reader: &mut BufReader<TcpStream>,
) -> std::io::Result<Option<String>> {
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        let available = match reader.fill_buf().await {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Ok(Some(String::from_utf8_lossy(bytes.as_slice()).into_owned()))
            };
        }
        let (done, used) = match available.iter().position(|&b| b == b'\n') {
            Some(i) => (true, i + 1),
            None => (false, available.len()),
        };
        if bytes.len() + used > PLAIN_MAX_LINE {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("plain line exceeds {PLAIN_MAX_LINE} bytes"),
            ));
        }
        bytes.extend_from_slice(&available[..used]);
        reader.consume(used);
        if done {
            return Ok(Some(String::from_utf8_lossy(bytes.as_slice()).into_owned()));
        }
    }
}

/// Derive the 32-byte Noise PSK from the configured passphrase.
///
/// snow requires exactly 32 bytes; SHA-256 expands the human-chosen
/// `lan_server.psk` setting deterministically so both ends derive the
/// same key from the shared secret without ever transmitting it.
pub(crate) fn noise_psk_bytes(psk: &str) -> [u8; 32] {
    Sha256::digest(psk.as_bytes()).into()
}

/// Derive the responder's Noise static private key from the PSK.
///
/// `XXpsk3` requires a responder static key (message 2 carries `s`).
/// Deriving it deterministically from the PSK — domain-separated from
/// [`noise_psk_bytes`] so the two 32-byte keys can never collide —
/// avoids persisting a key file for a LAN-only transport while still
/// binding each peer's advertised identity to the shared secret.
pub(crate) fn noise_static_secret(psk: &str) -> [u8; 32] {
    Sha256::digest(format!("oz-pos-lan-static|{psk}").as_bytes()).into()
}

/// Read one length-prefixed frame (4-byte big-endian length + payload).
///
/// Generic over any readable stream so the server side can pass the
/// connection-level `BufReader` (bytes already buffered past a previous
/// frame must stay visible in exact wire order); the reference client in
/// `lib_tests.rs` passes the raw socket.
///
/// EOF kinds are load-bearing: `UnexpectedEof` means a clean EOF before
/// the first header byte — the peer closed exactly at a frame boundary,
/// which `PeerTx::read_line` maps to `Ok(None)`. EOF anywhere inside a
/// frame (partial header, truncated payload) is `InvalidData`, as is a
/// length past [`NOISE_MAX_FRAME`], so a peer that vanishes mid-frame
/// can never masquerade as a clean disconnect.
pub(crate) async fn read_frame<R>(stream: &mut R) -> std::io::Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    let mut len_buf = [0u8; 4];
    let mut filled = 0;
    while filled < len_buf.len() {
        match stream.read(&mut len_buf[filled..]).await {
            Ok(0) if filled == 0 => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "clean EOF at frame boundary",
                ));
            }
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("truncated frame header: {filled} of 4 length bytes"),
                ));
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > NOISE_MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("frame too large: {len} > {NOISE_MAX_FRAME}"),
        ));
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("truncated frame payload: expected {len} bytes"),
            )
        } else {
            e
        }
    })?;
    Ok(buf)
}

/// Write one length-prefixed frame (4-byte big-endian length + payload).
///
/// Generic like [`read_frame`]; writes pass straight through to the
/// socket (a `BufReader` delegates writes to its inner stream), so frame
/// bytes never sit in a read buffer. Refuses payloads past
/// [`NOISE_MAX_FRAME`] rather than emitting a frame [`read_frame`]
/// would reject; every caller already propagates the io error.
pub(crate) async fn write_frame<W>(stream: &mut W, data: &[u8]) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    if data.len() > NOISE_MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "frame too large to write: {} > {NOISE_MAX_FRAME}",
                data.len()
            ),
        ));
    }
    stream.write_all(&(data.len() as u32).to_be_bytes()).await?;
    stream.write_all(data).await
}

/// Handshake step timed out.
fn handshake_timeout(step: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        format!("noise handshake {step} timed out"),
    )
}

/// Handshake step failed cryptographically or on the wire.
fn handshake_failed(step: &str, reason: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("noise handshake {step} failed: {reason}"),
    )
}

/// Perform the server (responder) side of the noise-psk-v1 handshake.
///
/// Reads initiator message 1 (`-> e`), responds with message 2
/// (`<- e ee s es`), then authenticates message 3 (`-> s es psk3`),
/// where the PSK is mixed: a peer without the correct pre-shared key
/// fails here and is dropped, and the PSK itself never crosses the
/// wire. Every step is bounded by `PSK_HANDSHAKE_TIMEOUT_SECS`.
///
/// Takes the transport generically because the server side runs it on
/// the connection-level `BufReader` owned by `handle_peer`: the selector
/// byte read that precedes the handshake can already have buffered
/// message 1 (and everything after it) into that reader, so bypassing it
/// with raw socket reads would reorder the stream. The initiator in
/// `lib_tests.rs` passes the raw socket instead.
pub(crate) async fn noise_handshake_responder<S>(
    stream: &mut S,
    psk: &str,
) -> std::io::Result<snow::TransportState>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    let params: snow::params::NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e| handshake_failed("pattern", e))?;
    // Bound before the builder chain: `Builder<'builder>` keeps the key
    // references alive for its whole lifetime, so temporaries won't do.
    let static_secret = noise_static_secret(psk);
    let psk_bytes = noise_psk_bytes(psk);
    let mut hs = snow::Builder::new(params)
        .local_private_key(&static_secret)
        .map_err(|e| handshake_failed("static key", e))?
        .psk(3, &psk_bytes)
        .map_err(|e| handshake_failed("psk", e))?
        .build_responder()
        .map_err(|e| handshake_failed("responder init", e))?;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];

    // Message 1: -> e
    let msg1 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg1 read")),
    };
    if let Err(e) = hs.read_message(&msg1, &mut buf) {
        return Err(handshake_failed("msg1", e));
    }

    // Message 2: <- e ee s es
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("msg2", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg2 write")),
    }

    // Message 3: -> s es psk3 — the PSK authenticates the initiator
    // here; a wrong PSK fails the MAC check and the peer is dropped.
    let msg3 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg3 read")),
    };
    if let Err(e) = hs.read_message(&msg3, &mut buf) {
        return Err(handshake_failed("msg3 (bad PSK or tampering)", e));
    }

    hs.into_transport_mode()
        .map_err(|e| handshake_failed("transport switch", e))
}

/// Perform the client (initiator) side of the noise-psk-v1 handshake.
///
/// Sends the selector byte `0x01`, then message 1 (`-> e`), reads message 2
/// (`<- e ee s es`), then sends message 3 (`-> s es psk3`) where the PSK
/// authenticates the initiator. Every step is bounded by `PSK_HANDSHAKE_TIMEOUT_SECS`.
pub(crate) async fn noise_handshake_initiator<S>(
    stream: &mut S,
    psk: &str,
) -> std::io::Result<snow::TransportState>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    tokio::io::AsyncWriteExt::write_all(stream, &[NOISE_MAGIC_BYTE]).await?;

    let params: snow::params::NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e| handshake_failed("pattern", e))?;
    let static_secret = noise_static_secret(psk);
    let psk_bytes = noise_psk_bytes(psk);
    let mut hs = snow::Builder::new(params)
        .local_private_key(&static_secret)
        .map_err(|e| handshake_failed("static key", e))?
        .psk(3, &psk_bytes)
        .map_err(|e| handshake_failed("psk", e))?
        .build_initiator()
        .map_err(|e| handshake_failed("initiator init", e))?;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];

    // Message 1: -> e
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("msg1 write", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg1 write")),
    }

    // Message 2: <- e ee s es
    let msg2 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg2 read")),
    };
    let mut pt = vec![0u8; msg2.len()];
    if let Err(e) = hs.read_message(&msg2, &mut pt) {
        return Err(handshake_failed("msg2 read", e));
    }

    // Message 3: -> s es psk3
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("msg3 write", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg3 write")),
    }

    hs.into_transport_mode()
        .map_err(|e| handshake_failed("transport switch", e))
}

/// Write surface for one authenticated peer session.
///
/// `Plain` preserves the original wire format (newline-delimited JSON).
/// `Noise` wraps each event in one encrypted frame — the frame boundary
/// replaces the newline, so the JSON payload inside a frame carries no
/// trailing `\n`. Events larger than [`NOISE_MAX_FRAME`] cannot be
/// encrypted as a single Noise message; the resulting write error is
/// treated like any delivery failure (the event goes to the offline
/// replay buffer, itself capped at
/// `replay::MAX_OFFLINE_BUFFER_PER_PEER`).
///
/// Both variants own the connection-level `BufReader` rather than the
/// raw socket: the reader is created once in `handle_peer` before the
/// first byte is read and serves every read on the connection (phase-0
/// selector, phase-1 discovery), so bytes buffered past a newline
/// survive the phase handoff instead of being dropped with a transient
/// reader. Writes go straight to the inner socket via `get_mut()` (tokio
/// `BufReader` does not buffer writes; `get_mut()` just makes the
/// bypass explicit).
pub(crate) enum PeerTx {
    Plain(BufReader<TcpStream>),
    Noise(BufReader<TcpStream>, snow::TransportState, Vec<u8>),
}

impl PeerTx {
    /// Create a new `Noise` peer transmitter with a pre-allocated reusable buffer (O-L19).
    pub(crate) fn new_noise(stream: BufReader<TcpStream>, state: snow::TransportState) -> Self {
        PeerTx::Noise(stream, state, Vec::with_capacity(1024))
    }

    /// Write one event or heartbeat: a JSON line for plain peers, one
    /// encrypted frame for noise peers.
    pub(crate) async fn send_line(&mut self, line: &str) -> std::io::Result<()> {
        match self {
            PeerTx::Plain(stream) => {
                let sock = stream.get_mut();
                sock.write_all(line.as_bytes()).await?;
                sock.write_all(b"\n").await
            }
            PeerTx::Noise(stream, state, write_buf) => {
                let needed = line.len() + 32;
                if write_buf.len() < needed {
                    write_buf.resize(needed, 0);
                }
                let n = state
                    .write_message(line.as_bytes(), &mut write_buf[..needed])
                    .map_err(|e| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("noise encrypt failed: {e}"),
                        )
                    })?;
                write_frame(stream.get_mut(), &write_buf[..n]).await
            }
        }
    }

    /// Read one incoming message from the peer: a newline-delimited JSON line
    /// for plain peers, or one decrypted frame for noise peers. Returns `None` on EOF.
    pub(crate) async fn read_line(&mut self) -> std::io::Result<Option<String>> {
        match self {
            PeerTx::Plain(reader) => read_bounded_line(reader).await,
            PeerTx::Noise(reader, state, _) => {
                let frame = match read_frame(reader).await {
                    Ok(f) => f,
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                    Err(e) => return Err(e),
                };
                if frame.is_empty() {
                    // A real transport message carries at least the
                    // 16-byte ChaChaPoly tag; a zero-length frame is
                    // protocol garbage, not a clean disconnect.
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "empty noise frame",
                    ));
                }
                let mut out = vec![0u8; frame.len() + 16];
                let n = state.read_message(&frame, &mut out).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("noise decrypt failed: {e}"),
                    )
                })?;
                let text = std::str::from_utf8(&out[..n])
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?
                    .to_string();
                Ok(Some(text))
            }
        }
    }
}

#[cfg(test)]
#[path = "noise_tests.rs"]
mod tests;
