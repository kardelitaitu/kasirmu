//! Headless LAN client for connecting to a kasir.mu primary POS / LAN forwarder.
//!
//! Connects via `Noise_XXpsk3` (when PSK configured) or plain cleartext, sends
//! discovery requests, auto-reconnects on disconnection with exponential backoff,
//! and yields incoming domain events ([`crate::TableSyncEvent`], [`crate::KdsSyncEvent`],
//! [`crate::KdsDiscoverResponse`], or raw JSON).

use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, watch};

use crate::KdsDiscoverResponse;
use crate::crdt_sync::{CRDT_EVENT_TAG_PREFIX, CrdtSyncEvent};
use crate::kds_sync::{KDS_EVENT_TAG_PREFIX, KdsSyncEvent};
use crate::noise::{
    FrameReadState, NOISE_MAX_FRAME, PLAIN_MAX_LINE, PskV2Config, V2InitiatorCache,
    noise_handshake_initiator_v2_passphrase, read_bounded_line, read_bounded_line_partial,
    read_frame, read_frame_resumable, write_frame,
};
use crate::table_sync::{TABLE_EVENT_TAG_PREFIX, TableSyncEvent};

/// Bound on dialling the forwarder. Without it a firewalled or
/// black-holed address pinned the client in `connect` for the OS TCP
/// timeout (minutes) and shutdown could not interrupt it.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Bound on the discovery request/response exchange. A fake or wedged
/// server that accepts and goes silent must not pin the client forever;
/// the connection is dropped and the reconnect loop redials.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Bound on one uplink write; a server that stops reading must not pin
/// the client loop (and its shutdown signal) on a full socket buffer.
const UPLINK_WRITE_TIMEOUT: Duration = Duration::from_secs(8);

/// Run `fut` under `limit`, mapping expiry to a `TimedOut` io error.
async fn timed<T>(
    limit: Duration,
    what: &str,
    fut: impl std::future::Future<Output = std::io::Result<T>>,
) -> std::io::Result<T> {
    match tokio::time::timeout(limit, fut).await {
        Ok(result) => result,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("LAN client {what} timed out"),
        )),
    }
}

/// Configuration for a LAN peer client connection.
#[derive(Clone)]
pub struct LanClientConfig {
    /// Server address to dial (e.g. `"192.168.1.50:9180"` or `"127.0.0.1:9180"`).
    pub server_addr: String,
    /// Passphrase for the noise-psk-v2 transport. `None` connects
    /// cleartext (only usable against a forwarder that does not
    /// require a PSK; the desktop shell always requires one).
    pub psk: Option<String>,
    /// This device's Noise static secret (hex), persisted sealed by
    /// the shell so its identity is stable enough to pin. `None`
    /// generates an ephemeral identity per client start.
    pub noise_static_secret_hex: Option<String>,
    /// Unique identifier of this tablet/terminal for device-keyed replay on reconnect.
    pub device_id: Option<String>,
    /// Kitchen stations this terminal is interested in (empty = receive all).
    pub station_ids: Vec<String>,
    /// Whether to request an active KDS queue snapshot in the discovery request.
    pub want_queue: bool,
    /// Whether to request table states snapshot in the discovery request.
    pub want_tables: bool,
}

impl std::fmt::Debug for LanClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanClientConfig")
            .field("server_addr", &self.server_addr)
            .field("psk", &self.psk.as_ref().map(|_| "[redacted]"))
            .field(
                "noise_static_secret_hex",
                &self.noise_static_secret_hex.as_ref().map(|_| "[redacted]"),
            )
            .field("device_id", &self.device_id)
            .field("station_ids", &self.station_ids)
            .field("want_queue", &self.want_queue)
            .field("want_tables", &self.want_tables)
            .finish()
    }
}

/// An incoming event received from the LAN server.
#[derive(Debug, Clone)]
pub enum LanEvent {
    /// Table occupancy / status transition event.
    Table(TableSyncEvent),
    /// Kitchen display system order / bump / recall event.
    Kds(KdsSyncEvent),
    /// CRDT offline mutation delta replication event.
    Crdt(CrdtSyncEvent),
    /// Discovery response received upon connecting.
    Discovery(KdsDiscoverResponse),
    /// Raw unparsed JSON line (e.g. `sale.completed`, `order.course_fired`).
    RawJson(String),
}

impl LanEvent {
    /// Parse an incoming wire line or decrypted text into a typed [`LanEvent`].
    pub fn parse(text: &str) -> Self {
        let trimmed = text.trim();
        if trimmed.starts_with(TABLE_EVENT_TAG_PREFIX) {
            if let Ok(ev) = serde_json::from_str::<TableSyncEvent>(trimmed) {
                return Self::Table(ev);
            }
        } else if trimmed.starts_with(KDS_EVENT_TAG_PREFIX) {
            if let Ok(ev) = serde_json::from_str::<KdsSyncEvent>(trimmed) {
                return Self::Kds(ev);
            }
        } else if trimmed.starts_with(CRDT_EVENT_TAG_PREFIX)
            && let Ok(ev) = serde_json::from_str::<CrdtSyncEvent>(trimmed)
        {
            return Self::Crdt(ev);
        }
        Self::RawJson(trimmed.to_string())
    }
}

/// Classify the first frame/line read while awaiting the discovery
/// response, for both transports.
///
/// Usually it is the discovery response. But nothing guarantees that:
/// a forwarder with no discovery payload configured never answers the
/// discover (phase 1 is skipped), so the first frame back is a replayed
/// or live broadcast event, and a heartbeat ping can also win the race.
/// The cleartext arm always forwarded a non-discovery first line as an
/// event; the noise arm consumed it as the unparseable discovery
/// response and dropped it, losing exactly one event per (re)connect.
/// One shared classifier keeps the twins from drifting apart again:
/// discovery parses as [`LanEvent::Discovery`], empty/ping frames are
/// noise (`None`), anything else is delivered as the event it is.
fn discovery_reply_event(text: &str) -> Option<LanEvent> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == r#"{"type":"ping"}"# {
        return None;
    }
    if let Ok(resp) = serde_json::from_str::<KdsDiscoverResponse>(trimmed) {
        return Some(LanEvent::Discovery(resp));
    }
    Some(LanEvent::parse(trimmed))
}

/// Control handle for a running LAN client background task.
#[derive(Clone)]
pub struct LanClientHandle {
    shutdown_tx: Arc<watch::Sender<bool>>,
    uplink_tx: mpsc::Sender<String>,
}

impl LanClientHandle {
    /// Signal the client task to disconnect and stop reconnecting.
    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// Queue a message to send upstream to the primary LAN server.
    pub fn send(&self, msg: String) -> Result<(), mpsc::error::TrySendError<String>> {
        self.uplink_tx.try_send(msg)
    }

    /// Asynchronously send a message upstream to the primary LAN server.
    pub async fn send_async(&self, msg: String) -> Result<(), mpsc::error::SendError<String>> {
        self.uplink_tx.send(msg).await
    }
}

/// Spawn the auto-reconnecting LAN client daemon.
///
/// Returns a control handle and a broadcast receiver for incoming [`LanEvent`]s.
pub fn start_lan_client(
    config: LanClientConfig,
) -> (LanClientHandle, broadcast::Receiver<LanEvent>) {
    let (event_tx, event_rx) = broadcast::channel(256);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (uplink_tx, uplink_rx) = mpsc::channel(256);
    let handle = LanClientHandle {
        shutdown_tx: Arc::new(shutdown_tx),
        uplink_tx,
    };

    tokio::spawn(run_client_loop(config, event_tx, shutdown_rx, uplink_rx));

    (handle, event_rx)
}

async fn run_client_loop(
    config: LanClientConfig,
    event_tx: broadcast::Sender<LanEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
    mut uplink_rx: mpsc::Receiver<String>,
) {
    let mut backoff = Duration::from_millis(200);
    const MAX_BACKOFF: Duration = Duration::from_secs(5);

    // Derived v2 material cached across reconnects, plus this
    // device's static secret: Argon2id runs once per store salt, and
    // once a salt is proven a fake server announcing fresh salts
    // cannot force re-derivation (see V2InitiatorCache).
    let mut v2_cache = V2InitiatorCache::default();
    let static_secret_hex = match &config.noise_static_secret_hex {
        Some(hex) => hex.clone(),
        None => match PskV2Config::fresh_static_secret_hex() {
            Ok(hex) => hex,
            Err(e) => {
                tracing::error!(error = %e, "LAN client could not generate a noise static key; not dialing");
                return;
            }
        },
    };
    while !*shutdown_rx.borrow() {
        tracing::debug!(server = %config.server_addr, "dialing LAN forwarder");

        match timed(
            CONNECT_TIMEOUT,
            "connect",
            TcpStream::connect(&config.server_addr),
        )
        .await
        {
            Ok(stream) => {
                tracing::info!(server = %config.server_addr, "connected to LAN forwarder");

                // Only a connection that proved itself (discovery answered)
                // earns a backoff reset; a bare TCP connect that then fails
                // the handshake must keep backing off.
                let mut established = false;
                let run_result = handle_connection(
                    &config,
                    stream,
                    &event_tx,
                    &mut shutdown_rx,
                    &mut uplink_rx,
                    &mut established,
                    NoiseIdentity {
                        static_secret_hex: &static_secret_hex,
                        v2_cache: &mut v2_cache,
                    },
                )
                .await;
                if established {
                    backoff = Duration::from_millis(200);
                }
                if *shutdown_rx.borrow() {
                    tracing::info!(server = %config.server_addr, "LAN client stopped by shutdown signal");
                    break;
                }
                if let Err(e) = run_result {
                    tracing::warn!(server = %config.server_addr, error = %e, "LAN connection dropped");
                }
            }
            Err(e) => {
                tracing::debug!(server = %config.server_addr, error = %e, "LAN connection failed");
            }
        }

        if *shutdown_rx.borrow() {
            break;
        }

        // Exponential backoff sleep before reconnecting
        tokio::select! {
            _ = tokio::time::sleep(backoff) => {
                backoff = std::cmp::min(backoff * 2, MAX_BACKOFF);
            }
            changed = shutdown_rx.changed() => {
                // `Err` means every handle clone was dropped without
                // `stop()`: that is a shutdown too, and `changed()`
                // would answer `Err` immediately forever, so falling
                // through would redial with no backoff at all.
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

/// Noise identity carried across reconnects: this device's static
/// secret plus the derived v2 material cached by announced salt, so
/// Argon2id runs once rather than per reconnect.
struct NoiseIdentity<'a> {
    static_secret_hex: &'a str,
    v2_cache: &'a mut V2InitiatorCache,
}

/// Build the discover message exactly as the peer can bind it.
///
/// The peer binds at most a 128-byte `device_id` and the first 64
/// station ids of at most 128 bytes each
/// (`peer::subscription_from_discover`); anything past those caps is
/// silently unbound there. Sending config verbatim was worse than
/// silent: a discover past the transport caps (Noise frame / plain
/// line, both 64 KiB) could never be delivered at all, so every
/// reconnect replayed the same undeliverable discover and the
/// terminal never established a session. Normalise here instead —
/// oversized identity dropped, not truncated (truncation could
/// collide two devices onto one replay queue), oversized or empty
/// station entries dropped before the 64-entry cap — so the wire
/// carries only what will actually bind, and always fits a frame.
fn build_discover_str(config: &LanClientConfig) -> String {
    let device_id = config.device_id.as_deref().filter(|id| {
        let keep = !id.is_empty() && id.len() <= crate::peer::MAX_DEVICE_ID_LEN;
        if !keep && !id.is_empty() {
            tracing::warn!(
                bytes = id.len(),
                "dropping LAN discover device_id past the peer identity cap — it can never bind"
            );
        }
        keep
    });
    let station_ids: Vec<&str> = config
        .station_ids
        .iter()
        .map(String::as_str)
        .filter(|id| !id.is_empty() && id.len() <= crate::peer::MAX_STATION_ID_LEN)
        .take(crate::peer::MAX_STATION_IDS)
        .collect();
    if station_ids.len() != config.station_ids.len() {
        tracing::warn!(
            configured = config.station_ids.len(),
            sent = station_ids.len(),
            "LAN discover station_ids normalised to what the peer binds"
        );
    }
    serde_json::json!({
        "op": "discover",
        "device_id": device_id,
        "station_ids": station_ids,
        "want_queue": config.want_queue,
        "want_tables": config.want_tables,
    })
    .to_string()
}

async fn handle_connection(
    config: &LanClientConfig,
    stream: TcpStream,
    event_tx: &broadcast::Sender<LanEvent>,
    shutdown_rx: &mut watch::Receiver<bool>,
    uplink_rx: &mut mpsc::Receiver<String>,
    established: &mut bool,
    identity: NoiseIdentity<'_>,
) -> std::io::Result<()> {
    let NoiseIdentity {
        static_secret_hex,
        v2_cache,
    } = identity;
    let mut reader = BufReader::new(stream);

    let discover_str = build_discover_str(config);

    if let Some(psk) = &config.psk {
        // ── Noise transport (v2 only; v1 serving was removed) ──
        let (mut transport, _remote) =
            noise_handshake_initiator_v2_passphrase(&mut reader, psk, static_secret_hex, v2_cache)
                .await?;

        // Send discovery request frame
        let mut out = vec![0u8; discover_str.len() + 32];
        let n = transport
            .write_message(discover_str.as_bytes(), &mut out)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        timed(
            DISCOVERY_TIMEOUT,
            "discovery write",
            write_frame(reader.get_mut(), &out[..n]),
        )
        .await?;

        // Read discovery response frame
        let resp_frame =
            timed(DISCOVERY_TIMEOUT, "discovery read", read_frame(&mut reader)).await?;
        let mut pt = vec![0u8; resp_frame.len()];
        let n = transport
            .read_message(&resp_frame, &mut pt)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        // A decrypted discovery response proves the responder holds
        // the PSK derived from its announced salt (handshake message
        // 2 alone does not), so the salt may now be pinned against
        // fresh-salt churn on later reconnects.
        v2_cache.mark_proven();
        *established = true;
        // The first frame is not necessarily the discovery response
        // (see `discovery_reply_event`): deliver whatever it actually
        // is instead of eating a real event.
        if let Ok(text) = std::str::from_utf8(&pt[..n])
            && let Some(event) = discovery_reply_event(text)
        {
            let _ = event_tx.send(event);
        }

        // Continuous read and uplink loop. The partial-frame state
        // outlives each select! iteration: an uplink or shutdown
        // winning over a half-arrived frame cancels the read, and the
        // next iteration must resume that frame, not desync.
        let mut frame_state = FrameReadState::default();
        loop {
            tokio::select! {
                biased;

                changed = shutdown_rx.changed() => {
                    // `Err` = last handle dropped without `stop()`.
                    // It is always-ready, so ignoring it spins this
                    // biased select and starves the read arm below.
                    if changed.is_err() || *shutdown_rx.borrow() {
                        return Ok(());
                    }
                }

                Some(outgoing) = uplink_rx.recv() => {
                    if outgoing.len() > NOISE_MAX_FRAME - 16 {
                        // Undeliverable forever: one Noise frame caps
                        // plaintext at NOISE_MAX_FRAME minus the tag.
                        // Dropping just this line (the peer-side
                        // PeerTx::can_carry contract) keeps the
                        // session and the lines queued behind it;
                        // failing the write would disconnect the
                        // terminal and silently lose the message.
                        tracing::warn!(
                            bytes = outgoing.len(),
                            "dropping LAN uplink past the Noise frame cap — it can never be delivered"
                        );
                        continue;
                    }
                    let mut out = vec![0u8; outgoing.len() + 32];
                    let n = transport
                        .write_message(outgoing.as_bytes(), &mut out)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                    timed(
                        UPLINK_WRITE_TIMEOUT,
                        "uplink write",
                        write_frame(reader.get_mut(), &out[..n]),
                    )
                    .await?;
                }

                frame_res = read_frame_resumable(&mut reader, &mut frame_state) => {
                    let frame = frame_res?;
                    let mut pt = vec![0u8; frame.len()];
                    let n = transport
                        .read_message(&frame, &mut pt)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                    let text = std::str::from_utf8(&pt[..n])
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                    *established = true;
                    let trimmed = text.trim();
                    if trimmed.is_empty() || trimmed == r#"{"type":"ping"}"# {
                        continue;
                    }
                    let _ = event_tx.send(LanEvent::parse(trimmed));
                }
            }
        }
    } else {
        // ── Cleartext JSON transport ──
        let discover_line = format!("{discover_str}\n");
        timed(
            DISCOVERY_TIMEOUT,
            "discovery write",
            reader.get_mut().write_all(discover_line.as_bytes()),
        )
        .await?;

        // Read discovery response line (bounded: a peer that never sends
        // a newline must not grow this buffer without limit).
        let resp_line = timed(
            DISCOVERY_TIMEOUT,
            "discovery read",
            read_bounded_line(&mut reader),
        )
        .await?
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "server closed connection",
            )
        })?;
        let trimmed = resp_line.trim();
        *established = !trimmed.is_empty();
        if let Some(event) = discovery_reply_event(trimmed) {
            let _ = event_tx.send(event);
        }

        // Same cancellation rule as the noise arm: retain the
        // partial line across select! iterations.
        let mut partial_line: Vec<u8> = Vec::new();
        loop {
            tokio::select! {
                biased;

                changed = shutdown_rx.changed() => {
                    // `Err` = last handle dropped without `stop()`.
                    // It is always-ready, so ignoring it spins this
                    // biased select and starves the read arm below.
                    if changed.is_err() || *shutdown_rx.borrow() {
                        return Ok(());
                    }
                }

                Some(outgoing) = uplink_rx.recv() => {
                    let trimmed = outgoing.trim();
                    if trimmed.len() >= PLAIN_MAX_LINE {
                        // Undeliverable forever: the appended newline
                        // counts against the server bounded reader's
                        // cap, which drops the connection on a longer
                        // line. Drop just this line and keep the
                        // session (see the Noise arm above).
                        tracing::warn!(
                            bytes = trimmed.len(),
                            "dropping LAN uplink past the plain line cap — it can never be delivered"
                        );
                        continue;
                    }
                    let line = format!("{trimmed}\n");
                    timed(
                        UPLINK_WRITE_TIMEOUT,
                        "uplink write",
                        reader.get_mut().write_all(line.as_bytes()),
                    )
                    .await?;
                }

                line_res = async {
                    read_bounded_line_partial(&mut reader, &mut partial_line)
                        .await?
                        .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "server closed connection",
                        )
                    })
                } => {
                    let line = line_res?;
                    *established = true;
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed == r#"{"type":"ping"}"# {
                        continue;
                    }
                    let _ = event_tx.send(LanEvent::parse(trimmed));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
