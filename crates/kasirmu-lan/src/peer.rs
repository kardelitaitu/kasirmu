//! Per-peer connection handling for the LAN event transport.
//!
//! Extracted from `lib.rs` (SC-3) as a verbatim move: the crate root had
//! grown past the 1,000-line ceiling in `AGENTS.md` §6.2, and this section
//! is one self-contained unit. No behaviour changed.
//!
//! [`handle_peer`] owns one accepted connection end to end: transport
//! selection and PSK authentication (phase 0), the optional discovery
//! request/response (phase 1), offline-buffer replay (phase 2), and the
//! broadcast/heartbeat stream (phase 3). It is spawned from the accept loop in
//! [`crate::LanEventForwarder::run`] and driven directly by the volume tests
//! in `lib_tests.rs`.
//!
//! Invariants: all reads share one connection-level `BufReader`; every write
//! goes through `PeerTx`; a failed write re-buffers under the peer's replay
//! identity (device id, else address).

use super::*;

/// One process-wide warning for an open v2 enrolment, so a busy LAN cannot
/// flood the log with a line per accepted peer.
static UNPINNED_PEER_WARNING: std::sync::Once = std::sync::Once::new();

// ── Uplink identity binding (G2) ────────────────────────────────────

/// Top-level fields by which an uplink event claims a terminal identity.
///
/// `terminal_id` (table lock acquire/release), `requester_terminal_id`
/// (table claim), `origin_terminal_id` (CRDT delta broadcast),
/// `bumped_by` (KDS bump/ready — in-tree senders stamp their terminal
/// id there) and a bare `device_id`. CRDT batch items carry their own
/// `origin_terminal_id`, checked separately in [`uplink_identity_claims`].
const IDENTITY_CLAIM_FIELDS: [&str; 5] = [
    "terminal_id",
    "device_id",
    "requester_terminal_id",
    "origin_terminal_id",
    "bumped_by",
];

/// Collect the terminal identities one uplink line claims.
///
/// `Err(())` when the line is not a JSON object or a claim field holds
/// a non-string value — both are malformed uplinks, dropped rather
/// than handed to a handler that would parse them leniently. Absent,
/// `null` and empty-string claims claim nothing.
fn uplink_identity_claims(line: &str) -> Result<Vec<String>, ()> {
    fn push_claim(claims: &mut Vec<String>, value: Option<&serde_json::Value>) -> Result<(), ()> {
        match value {
            None | Some(serde_json::Value::Null) => Ok(()),
            Some(serde_json::Value::String(id)) if id.is_empty() => Ok(()),
            Some(serde_json::Value::String(id)) => {
                claims.push(id.clone());
                Ok(())
            }
            Some(_) => Err(()),
        }
    }
    let value: serde_json::Value = serde_json::from_str(line).map_err(|_| ())?;
    let obj = value.as_object().ok_or(())?;
    let mut claims = Vec::new();
    for field in IDENTITY_CLAIM_FIELDS {
        push_claim(&mut claims, obj.get(field))?;
    }
    // A CRDT envelope in the peer's own name must not smuggle batch
    // items originated by another terminal.
    if let Some(items) = obj.get("batch").and_then(serde_json::Value::as_array) {
        for item in items {
            if let Some(item) = item.as_object() {
                push_claim(&mut claims, item.get("origin_terminal_id"))?;
            }
        }
    }
    Ok(claims)
}

/// Dispatch one uplink line to the handler, bound to the peer's identity.
///
/// # Trusted-shop boundary (G2)
///
/// The shop PSK is a *trusted-shop* boundary, not per-terminal
/// authentication: every holder of the PSK is a shop terminal, and
/// the noise handshake proves only that membership. Inside that
/// boundary, the `device_id` a peer presents on its `discover` line
/// (in-tree clients send their terminal id there) is the identity
/// this connection is bound to, and an uplink may claim only that
/// identity — a peer cannot release another terminal's table lease,
/// claim a table as another terminal, or drive KDS/CRDT events under
/// another terminal's id. A peer that bound no identity may make no
/// identity claim at all (fail closed: omitting `device_id` must not
/// be a way around the binding). Identity-less events (KDS order
/// placed/ready without `bumped_by`, table status changes) still
/// flow: within the trusted shop they assert no one's identity.
/// This stops cross-terminal impersonation by a misconfigured or
/// compromised terminal; it does not make the PSK holder trustworthy
/// in any stronger sense.
fn dispatch_uplink(
    handler: &UplinkHandler,
    subscription: Option<&PeerSubscription>,
    line: &str,
    peer_addr: &str,
) {
    let bound = subscription
        .and_then(|sub| sub.device_id.as_deref())
        .filter(|id| !id.is_empty());
    match uplink_identity_claims(line) {
        Ok(claims) if claims.iter().all(|claim| Some(claim.as_str()) == bound) => {
            handler(line.to_string());
        }
        Ok(claims) => {
            tracing::warn!(
                peer = %peer_addr,
                bound = bound.unwrap_or("<none>"),
                claimed = ?claims,
                "LAN uplink rejected — claimed terminal identity does not match the device_id bound at discover"
            );
        }
        Err(()) => {
            tracing::warn!(
                peer = %peer_addr,
                "LAN uplink rejected — malformed uplink line"
            );
        }
    }
}

/// Burst of uplink lines one peer may dispatch at once. A reconnecting
/// terminal replaying queued KDS/table/CRDT mutations is bursty but human
/// scale; 120 lines is far past any legitimate burst.
const UPLINK_BURST: f64 = 120.0;
/// Sustained uplink lines per second per peer after the burst. Every
/// dispatched line costs a re-broadcast to all peers plus synchronous DB
/// work in the handler, so an unbounded flood from one authenticated (or
/// loopback) peer was a CPU/DB/amplification DoS against every terminal.
const UPLINK_REFILL_PER_SEC: f64 = 20.0;

/// Per-peer token bucket for incoming lines (phase 3).
struct UplinkRateLimiter {
    tokens: f64,
    last: std::time::Instant,
    dropped: u64,
}

impl UplinkRateLimiter {
    fn new(now: std::time::Instant) -> Self {
        Self {
            tokens: UPLINK_BURST,
            last: now,
            dropped: 0,
        }
    }
    /// Take one token if available at `now`.
    fn allow_at(&mut self, now: std::time::Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * UPLINK_REFILL_PER_SEC).min(UPLINK_BURST);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            self.dropped += 1;
            false
        }
    }
}

/// One peer write with the send deadline applied. Every phase uses this:
/// the uplink phase-3 loop had it, but replay (phase 2), the plain
/// discovery response (phase 1) and the no-uplink phase-3 loop wrote
/// unbounded, so a peer that stopped reading pinned its task and its
/// connection slot forever on those paths.
async fn send_line_timed(conn: &mut PeerTx, line: &str) -> std::io::Result<()> {
    match tokio::time::timeout(PEER_SEND_TIMEOUT, conn.send_line(line)).await {
        Ok(result) => result,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "LAN peer stopped reading",
        )),
    }
}

/// A peer request for KDS discovery information.
///
/// `want_queue` opts the response into a live `active_queue` snapshot
/// injection (see `kds_sync::build_discovery_response`); `station_ids`
/// scopes delivery and `device_id` binds the connection's terminal
/// identity (see [`dispatch_uplink`]). All are `#[serde(default)]` —
/// legacy `{"op":"discover"}` bytes parse as before.
#[derive(Debug, Deserialize)]
struct DiscoverMsg {
    op: String,
    #[serde(default)]
    want_queue: bool,
    #[serde(default)]
    want_tables: bool,
    #[serde(default)]
    station_ids: Vec<String>,
    #[serde(default)]
    device_id: Option<String>,
}

/// Fuzz seam for the private [`DiscoverMsg`] deserialization
/// (tools/fuzz `lan_parse`): parse one wire line exactly as phase 1
/// does — deserialize, require `op == "discover"`, normalise the
/// subscription — and report `(want_queue, want_tables, subscription)`.
/// `None` is every refusal phase 1 treats as "not a discover line".
/// Doc-hidden and side-effect free; production code must use the
/// peer handler, not this.
#[doc(hidden)]
pub fn fuzz_parse_discover_msg(
    text: &str,
) -> Option<(bool, bool, Option<crate::PeerSubscription>)> {
    let d = serde_json::from_str::<DiscoverMsg>(text).ok()?;
    if d.op != "discover" {
        return None;
    }
    let subscription = subscription_from_discover(d.station_ids, d.device_id);
    Some((d.want_queue, d.want_tables, subscription))
}

/// Build the subscription one `discover` line negotiates.
///
/// An empty `device_id` spells "no identity" here exactly as it does
/// in [`uplink_identity_claims`] (an empty claim claims nothing) and
/// in [`dispatch_uplink`] (an empty binding is unbound): it must not
/// manufacture a subscription, erase an identity bound earlier, or
/// key the offline-replay queue by a shared `Device("")` that every
/// empty-id peer would drain and fill. Padded/control spellings are
/// dropped the same way by `kds_sync::subscription_from_wire` (the
/// strict `foundation::identity` classification), as are malformed
/// station entries. Normalising at this single ingestion point keeps
/// the subscription, the identity binding and the replay key in
/// agreement.
/// Longest `device_id` that may bind an identity. Real ids are UUIDs or
/// short terminal names; the id is cloned into replay-queue keys (one
/// clone per buffered event in the eviction index) and written to logs,
/// so an unbounded id from a 64 KiB discover line multiplies across the
/// replay buffer.
pub(crate) const MAX_DEVICE_ID_LEN: usize = 128;
/// Most stations one subscription may name, and the longest station id.
/// A kitchen has a handful of stations; the list is retained for the
/// connection's life and compared against every KDS event.
pub(crate) const MAX_STATION_IDS: usize = 64;
pub(crate) const MAX_STATION_ID_LEN: usize = 128;

fn subscription_from_discover(
    station_ids: Vec<String>,
    device_id: Option<String>,
) -> Option<PeerSubscription> {
    // Oversized identity fields are refused, not truncated: truncation
    // could collide two distinct devices onto one replay queue / uplink
    // identity. An oversized device_id binds nothing (fail closed for
    // identity claims); oversized station entries are dropped.
    let device_id = device_id.filter(|id| !id.is_empty() && id.len() <= MAX_DEVICE_ID_LEN);
    let station_ids: Vec<String> = station_ids
        .into_iter()
        .filter(|id| !id.is_empty() && id.len() <= MAX_STATION_ID_LEN)
        .take(MAX_STATION_IDS)
        .collect();
    kds_sync::subscription_from_wire(station_ids, device_id)
}

// ── Peer handler ─────────────────────────────────────────────────────

/// Read events from the broadcast channel and forward them to one peer.
///
/// Phase 0 authenticates the noise-psk-v2 transport when a PSK is
/// configured — the legacy cleartext `{"op":"hello","psk":...}` hello
/// is refused (G2: the PSK must never cross the wire); loopback binds
/// without a PSK keep the original passive-connect behavior. Phase 1
/// answers an optional discovery request, whose `station_ids` /
/// `device_id` fields scope delivery and bind the peer's terminal
/// identity for uplink dispatch (see [`dispatch_uplink`]),
/// injecting a live `active_queue` snapshot when the peer opts in with
/// `want_queue` and a [`KdsQueueProvider`] is configured, and may refine
/// the subscription on loopback binds. Phase 2 flushes offline-buffered
/// events, phase 3 streams broadcast events with a 5-second heartbeat —
/// both gated by [`should_deliver`], so a station-scoped peer only ever
/// sees tickets routed to its stations (and all unscoped/legacy traffic;
/// Expo peers and unregistered peers see everything). All writes go
/// through [`PeerTx`], so a noise peer receives the same JSON events
/// inside encrypted frames. When a write fails, the undelivered message
/// is pushed to the offline replay buffer under the peer's replay
/// identity — its `device_id` when the hello/discover carried one, so
/// the queue survives a reconnect on a new ephemeral port, else
/// `peer_addr` (the pre-kds-sync contract). Phase 2 drains that
/// identity's queues — the device queue plus any queue parked at the
/// exact address — and replays them through the same station filter;
/// if a replay write itself fails, every still-undelivered line is
/// re-buffered under the queue it came from.
///
/// All reads share one connection-level [`BufReader`] created before
/// the first byte is read and moved into [`PeerTx`] at the end of the
/// handshake, so bytes a buffered read pulls past a frame boundary —
/// e.g. a `discover` frame pipelined into the same TCP segment as
/// handshake message 3 — survive into phase 1 instead of dying with a
/// transient reader (the Phase-0 over-read defect this replaced).
///
/// The handshake runs inside the spawned task so a slow/malicious peer
/// cannot block the accept loop (DoS protection).
#[allow(clippy::too_many_arguments)]
// the accept loop's wiring point: each provider is an
// independently-optional collaborator, and grouping them would add a struct whose
// only purpose is to satisfy this lint
/// Is this line one of the uplink namespaces a peer may push to the handler?
///
/// Phase 3 has always answered that with three `starts_with` checks; phase 1 now
/// needs the same answer, so both ask this one function. A peer whose FIRST line
/// is an uplink event used to be silently dropped there (`LAN-FIRST-UPLINK-LINE-
/// DISCARDED-01`): the line was read to look for `discover`, found not to be one,
/// and thrown away before phase 3 could dispatch it.
pub(crate) fn is_uplink_line(line: &str) -> bool {
    line.starts_with(crate::kds_sync::KDS_EVENT_TAG_PREFIX)
        || line.starts_with(crate::table_sync::TABLE_EVENT_TAG_PREFIX)
        || line.starts_with(crate::crdt_sync::CRDT_EVENT_TAG_PREFIX)
}

/// One accepted peer, from handshake through teardown (v1-only entry point).
///
/// Ten parameters, all of them values the accept loop already holds: bundling them
/// into a struct would move the same data behind a name nobody reuses, so the lint
/// is allowed here. The signature is load-bearing for the volume tests in
/// lib_tests.rs, so it stays and delegates to handle_peer_with_auth with no v2
/// material: a forwarder that was never given a PskV2Config behaves exactly as
/// before this change.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_peer(
    stream: TcpStream,
    peer_addr: String,
    rx: broadcast::Receiver<String>,
    offline_buffer: OfflineReplayBuffer,
    psk: Option<Arc<String>>,
    discovery_payload: Option<Arc<String>>,
    kds_queue: Option<KdsQueueProvider>,
    table_provider: Option<TableStateProvider>,
    lease_provider: Option<TableLeaseProvider>,
    uplink_handler: Option<UplinkHandler>,
) {
    handle_peer_with_auth(
        stream,
        peer_addr,
        rx,
        offline_buffer,
        psk,
        None,
        false,
        discovery_payload,
        kds_queue,
        table_provider,
        lease_provider,
        uplink_handler,
        None,
        None,
    )
    .await;
}

/// One accepted peer, from handshake through teardown, with optional v2 material.
///
/// Phase 0 negotiates the protocol version from the first selector
/// byte: only noise-psk-v2 is served (v1 was removed 2026-12-26), and
/// only when psk_v2 material is present. `require_psk` closes the
/// plain loopback door: when set, a peer is refused unless it
/// completes the v2 handshake — including when no material could be
/// provisioned, which fails closed instead of degrading to plain.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_peer_with_auth(
    stream: TcpStream,
    peer_addr: String,
    mut rx: broadcast::Receiver<String>,
    offline_buffer: OfflineReplayBuffer,
    psk: Option<Arc<String>>,
    psk_v2: Option<Arc<PskV2Config>>,
    require_psk: bool,
    discovery_payload: Option<Arc<String>>,
    kds_queue: Option<KdsQueueProvider>,
    table_provider: Option<TableStateProvider>,
    lease_provider: Option<TableLeaseProvider>,
    uplink_handler: Option<UplinkHandler>,
    handshake: Option<HandshakeSlot>,
    enrolment_observer: Option<Arc<LanPeerEnrolmentObserver>>,
) {
    let timeout_dur = std::time::Duration::from_secs(PSK_HANDSHAKE_TIMEOUT_SECS);
    // Per-peer kds-sync subscription; None = receive everything
    // (pre-kds-sync peers and Expo devices). Its `device_id`, when
    // present, is also the identity uplink dispatch binds to.
    let mut subscription: Option<PeerSubscription> = None;

    // One connection-level BufReader for the entire connection: created
    // before the first byte is read, used by the phase-0 selector read,
    // the noise handshake frames, and the phase-1 discovery read, then
    // moved into `PeerTx` so nothing ever reads the raw socket
    // underneath it. A BufReader fills its 8 KB buffer past the current
    // frame; if that reader were transient the over-read bytes would
    // die with it, and a client that pipelines its discover frame with
    // handshake message 3 in one TCP segment would lose it forever.
    // Two readers must never cover one stream at once.
    let mut reader = BufReader::new(stream);

    // Phase 0: authentication. Only noise-psk-v2 (0x02) is served:
    // v1 (0x01, SHA-256 PSK derivation) was removed 2026-12-26 and is
    // refused with an upgrade message, as is the legacy cleartext
    // hello ('{'). Plain sessions exist only when the caller did not
    // require a PSK; the desktop shell always requires one (it
    // auto-provisions loopback material), so a plain session there is
    // impossible even on 127.0.0.1.
    let mut conn: PeerTx = if psk.is_some() || psk_v2.is_some() || require_psk {
        if psk_v2.is_none() && require_psk {
            tracing::error!(
                peer = %peer_addr,
                "LAN peer refused — PSK required but no noise-psk-v2 material is provisioned; failing closed rather than serving plain"
            );
            return;
        }
        let mut sel = [0u8; 1];
        match tokio::time::timeout(timeout_dur, reader.read_exact(&mut sel)).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => {
                tracing::warn!(peer = %peer_addr, error = %e, "LAN handshake failed — read error");
                return;
            }
            Err(_elapsed) => {
                tracing::warn!(peer = %peer_addr, "LAN handshake timed out");
                return;
            }
        }
        match negotiate_version(sel[0], psk_v2.is_some()) {
            Some(PskVersion::V2) => {
                let Some(cfg) = psk_v2.as_ref() else {
                    // Unreachable: negotiate_version only returns V2 when
                    // v2 material is present. Keep the refusal explicit.
                    tracing::warn!(
                        peer = %peer_addr,
                        "LAN handshake rejected — noise-psk-v2 requested but no v2 material is configured"
                    );
                    return;
                };
                match tokio::time::timeout(
                    timeout_dur,
                    noise_handshake_responder_v2(&mut reader, cfg),
                )
                .await
                {
                    Ok(Ok((state, remote))) => {
                        // Pin enrolment: report a first-seen unpinned
                        // key BEFORE the pin refusal below, so a new
                        // terminal can be approved from the pending
                        // list without reopening enrolment. The
                        // handshake has proved the key; nothing else
                        // about the peer is trusted yet, and a refused
                        // peer still gets no frame.
                        if let (Some(observer), Some(key)) = (&enrolment_observer, &remote)
                            && !cfg.is_pinned(key)
                        {
                            observer.observe(key, &peer_addr);
                        }
                        // Accepted-peer pinning (M6 residual): the handshake
                        // proves the peer knows the passphrase and the salt; it
                        // does not prove WHICH device it is. With a pin list, a
                        // key that is not on it is refused here — before any
                        // frame is exchanged.
                        if !cfg.peer_key_allowed(remote.as_ref()) {
                            tracing::warn!(
                                peer = %peer_addr,
                                remote_static = %remote.map(hex::encode).unwrap_or_else(|| "missing".to_string()),
                                "LAN noise-psk-v2 peer static key is not pinned — refusing; add it to {}",
                                PskV2Config::PINNED_PEERS_SETTING
                            );
                            return;
                        }
                        match remote {
                            Some(key) if cfg.requires_pinning() => tracing::debug!(
                                peer = %peer_addr,
                                remote_static = %hex::encode(key),
                                "LAN noise-psk-v2 handshake accepted (pinned device key)"
                            ),
                            Some(key) => {
                                // Enrolment is still open: the key is logged so
                                // an operator can copy it into the pin list.
                                UNPINNED_PEER_WARNING.call_once(|| {
                                    tracing::warn!(
                                        "LAN noise-psk-v2 has NO pinned peers: any holder of the \
                                         passphrase AND the store salt can connect. Pin device keys in {} \
                                         (each handshake logs its key below)",
                                        PskV2Config::PINNED_PEERS_SETTING
                                    );
                                });
                                tracing::info!(
                                    peer = %peer_addr,
                                    remote_static = %hex::encode(key),
                                    "LAN noise-psk-v2 peer accepted while the pin list is empty — \
                                     recorded as pending pin enrolment"
                                );
                            }
                            None => tracing::debug!(
                                peer = %peer_addr,
                                "LAN noise-psk-v2 handshake accepted (no peer static key reported)"
                            ),
                        }
                        PeerTx::new_noise(reader, state)
                    }
                    Ok(Err(e)) => {
                        // Wrong passphrase, wrong salt, or a tampered
                        // frame: fail closed, no partial session.
                        tracing::warn!(peer = %peer_addr, error = %e, "LAN noise-psk-v2 handshake rejected");
                        return;
                    }
                    Err(_elapsed) => {
                        tracing::warn!(peer = %peer_addr, "LAN noise-psk-v2 handshake timed out");
                        return;
                    }
                }
            }
            None => {
                if sel[0] == NOISE_MAGIC_BYTE {
                    tracing::warn!(
                        peer = %peer_addr,
                        "LAN handshake rejected — noise-psk-v1 was removed (weak SHA-256 PSK derivation); update the peer to a build that speaks noise-psk-v2 and re-pair it"
                    );
                } else if sel[0] == b'{' {
                    tracing::warn!(
                        peer = %peer_addr,
                        "LAN handshake rejected — legacy cleartext PSK hello is no longer accepted; use noise-psk-v2"
                    );
                } else {
                    tracing::warn!(
                        peer = %peer_addr,
                        selector = sel[0],
                        "LAN handshake rejected — unknown or unavailable protocol selector"
                    );
                }
                return;
            }
        }
    } else {
        PeerTx::new_plain(reader)
    };

    // Authentication is done (or this is a plain loopback session, which
    // never handshakes): return the pre-auth permit so the handshake
    // budget only ever counts sockets that have not yet proved the PSK.
    // Every early return above drops it with the task instead.
    drop(handshake);

    // Phase 1: Handle discovery request (if enabled). KDS devices send
    // `{"op":"discover"}` after connecting to learn the Restaurant POS
    // identity and available devices. The wire shape follows the
    // negotiated transport: plain peers read/write JSON lines, noise
    // peers read/write encrypted frames.
    if let Some(ref payload) = discovery_payload {
        match &mut conn {
            PeerTx::Noise(stream, state, _, frame_state) => {
                // Frames are read through the same connection-level
                // reader that consumed the selector byte and the
                // handshake frames, so a discover frame the client
                // wrote back-to-back with message 3 (buffered during
                // the handshake) is read in exact order.
                // Resumable: if the deadline cancels a half-arrived
                // discover frame, its bytes stay in frame_state and
                // phase 3 resumes the same frame instead of desyncing.
                match tokio::time::timeout(
                    timeout_dur,
                    crate::noise::read_frame_resumable(stream, frame_state),
                )
                .await
                {
                    Ok(Ok(ct)) => {
                        let mut pt = vec![0u8; ct.len()];
                        let mut answered = false;
                        let mut discover_seen = false;
                        // A first frame that does not decrypt (garbage,
                        // empty, replayed from another session, or not
                        // UTF-8 once decrypted) is tampering or desync,
                        // not "no discovery request": drop the peer
                        // rather than streaming the broadcast and replay
                        // to a session whose first transport frame never
                        // authenticated — the same refusal phase 3 and
                        // the oversized-first-frame read error already
                        // make.
                        let decrypted = state
                            .read_message(&ct, &mut pt)
                            .ok()
                            .and_then(|n| std::str::from_utf8(&pt[..n]).ok())
                            .map(str::to_string);
                        let Some(text) = decrypted else {
                            tracing::warn!(
                                peer = %peer_addr,
                                "noise first frame did not decrypt — dropping the peer"
                            );
                            return;
                        };
                        {
                            let text = text.as_str();
                            if let Ok(d) = serde_json::from_str::<DiscoverMsg>(text)
                                && d.op == "discover"
                            {
                                discover_seen = true;
                                // kds-sync: the discover line can carry
                                // the subscription on noise binds (there
                                // is no hello frame to attach it to), and
                                // `want_queue` opts the response into a
                                // live active-queue snapshot.
                                if let Some(sub) =
                                    subscription_from_discover(d.station_ids, d.device_id)
                                {
                                    subscription = crate::kds_sync::merge_refined_subscription(
                                        subscription.take(),
                                        Some(sub),
                                    );
                                }
                                let response = kds_sync::build_discovery_response_scoped(
                                    payload,
                                    d.want_queue,
                                    kds_queue.as_ref(),
                                    d.want_tables,
                                    table_provider.as_ref(),
                                    lease_provider.as_ref(),
                                    subscription.as_ref(),
                                );
                                let mut out = vec![0u8; response.len() + 32];
                                if let Ok(en) = state.write_message(response.as_bytes(), &mut out) {
                                    let sent = tokio::time::timeout(
                                        timeout_dur,
                                        write_frame(stream.get_mut(), &out[..en]),
                                    )
                                    .await;
                                    if matches!(sent, Ok(Ok(()))) {
                                        tracing::debug!(
                                            peer = %peer_addr,
                                            "KDS discovery response sent (noise-psk-v2)"
                                        );
                                        answered = true;
                                    }
                                }
                            }
                        }
                        if discover_seen && !answered {
                            // The peer asked for discovery and the answer
                            // could not be sent — encryption/framing
                            // refused it (a snapshot past the Noise frame
                            // cap) or the write failed/timed out. That is
                            // not "no discovery request": falling through
                            // would stream replay and broadcasts to a
                            // client still waiting for its discovery
                            // response, with the subscription bound from
                            // the discover line already registered. Drop
                            // the peer, as the plain branch does on a
                            // failed discovery write.
                            tracing::warn!(
                                peer = %peer_addr,
                                "discovery response could not be sent — dropping the peer"
                            );
                            return;
                        }
                        if !answered {
                            // A first frame that is not a discovery request may still
                            // be an uplink event; dropping it loses the peer's first
                            // mutation (LAN-FIRST-UPLINK-LINE-DISCARDED-01).
                            let text = text.trim();
                            if let Some(handler) = &uplink_handler
                                && is_uplink_line(text)
                            {
                                dispatch_uplink(handler, subscription.as_ref(), text, &peer_addr);
                            } else {
                                tracing::debug!(
                                    peer = %peer_addr,
                                    "noise discovery request invalid — proceeding to event stream"
                                );
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        // A failed read here is not "no discovery request": the
                        // capped reader errors when the peer sends a line past the
                        // bound, and a peer that did that is dropped rather than
                        // streamed to (proceeding would keep a reader whose framing
                        // is now unknown).
                        tracing::debug!(
                            peer = %peer_addr,
                            error = %e,
                            "discovery read failed — dropping the peer"
                        );
                        return;
                    }
                    Err(_elapsed) => {
                        // No discovery request — proceed to normal event streaming.
                    }
                }
            }
            PeerTx::Plain(stream, partial) => {
                // Reads go through the phase-0 reader: a discover line
                // that arrived in the same TCP segment as the hello is
                // already sitting in its buffer. Writes bypass the
                // reader via `get_mut()` — it never buffers writes, so
                // the socket sees the response byte-identically.
                // The same cap the handshake and every later plain read use:
                // `read_line` grows until a newline, so an unbounded first line
                // here made the "no plain line grows without bound" claim false
                // for exactly the read that happens before streaming starts.
                // Resumable for the same reason as the noise arm: a
                // deadline-cancelled partial discover line is resumed
                // by phase 3, not truncated to its suffix.
                let read_result = tokio::time::timeout(
                    timeout_dur,
                    crate::noise::read_bounded_line_partial(stream, partial),
                )
                .await;
                match read_result {
                    Ok(Ok(Some(line))) => {
                        if let Ok(d) = serde_json::from_str::<DiscoverMsg>(line.trim())
                            && d.op == "discover"
                        {
                            // kds-sync: subscription refinement + opt-in
                            // snapshot injection (see the noise branch
                            // above for the same rules on PSK binds).
                            if let Some(sub) =
                                subscription_from_discover(d.station_ids, d.device_id)
                            {
                                subscription = crate::kds_sync::merge_refined_subscription(
                                    subscription.take(),
                                    Some(sub),
                                );
                            }
                            let response = kds_sync::build_discovery_response_scoped(
                                payload,
                                d.want_queue,
                                kds_queue.as_ref(),
                                d.want_tables,
                                table_provider.as_ref(),
                                lease_provider.as_ref(),
                                subscription.as_ref(),
                            );
                            let response = format!("{response}\n");
                            let sent = tokio::time::timeout(
                                timeout_dur,
                                stream.get_mut().write_all(response.as_bytes()),
                            )
                            .await;
                            if let Err(e) = sent.unwrap_or_else(|_| {
                                Err(std::io::Error::new(
                                    std::io::ErrorKind::TimedOut,
                                    "discovery response write timed out",
                                ))
                            }) {
                                tracing::debug!(
                                    peer = %peer_addr,
                                    error = %e,
                                    "failed to send discovery response"
                                );
                                return;
                            }
                            tracing::debug!(peer = %peer_addr, "KDS discovery response sent");
                        } else if let Some(handler) = &uplink_handler
                            && is_uplink_line(line.trim())
                        {
                            // The peer's first line was an uplink event, not a
                            // discovery request: hand it to the same handler phase 3
                            // uses instead of consuming it here. No discover
                            // preceded it, so no identity is bound and any
                            // identity claim is refused (see dispatch_uplink).
                            dispatch_uplink(
                                handler,
                                subscription.as_ref(),
                                line.trim(),
                                &peer_addr,
                            );
                        }
                    }
                    Ok(Err(e)) => {
                        // A failed read is not "no discovery request": the capped
                        // reader errors when the peer sends a line past the bound,
                        // and a peer that did that must be dropped rather than
                        // streamed to (its framing is no longer known).
                        tracing::debug!(
                            peer = %peer_addr,
                            error = %e,
                            "discovery read failed — dropping the peer"
                        );
                        return;
                    }
                    Ok(Ok(None)) => {
                        // Clean EOF before a discovery request: nothing to say.
                    }
                    Err(_elapsed) => {
                        // No discovery request — proceed to normal event streaming.
                    }
                }
            }
        }
    }

    // Phase 2: Replay buffered events, applying the peer's station
    // scope so replayed lines obey the same filter as live traffic (a
    // line outside this peer's scope is dropped here). The replay
    // identity is the peer's `device_id` when the handshake presented
    // one — the queue then survives a reconnect on a new ephemeral
    // port, which is the production case (a tablet's source port
    // changes every dial, so an address-keyed buffer was never found
    // again). The queue parked at this exact address is also always
    // claimed: that is the legacy contract for device-less peers, and
    // it keeps the pre-device behavior when an address genuinely
    // recurs (the old accept-loop drain keyed solely on `peer_addr`
    // and ran before any handshake). The two queues merge in global
    // insertion order (`drain_merged`), not address-first.
    let replay_key = ReplayKey::from_subscription(subscription.as_ref(), &peer_addr);
    let addr_key = ReplayKey::Addr(peer_addr.clone());
    // Both queues are claimed in one merged drain: they can hold
    // interleaved slices of one stream, so the replay order is the
    // buffer's global insertion order, never address-queue-first.
    let mut claim_keys = vec![addr_key];
    if matches!(replay_key, ReplayKey::Device(_)) {
        claim_keys.push(replay_key.clone());
    }
    // Newest session owns buffering for these keys for as long as it
    // lives: if this identity still has a zombie session in phase 3,
    // its failed live writes must not park copies of events this
    // session receives live (duplicate replay next reconnect). Held
    // until the connection ends; dropping it releases the claim.
    let session = offline_buffer.claim_session(&claim_keys);
    let merged = offline_buffer.drain_merged(&claim_keys).await;
    if let ReplayKey::Device(device_id) = &replay_key {
        let device_count = merged
            .events
            .iter()
            .filter(|(key, _)| key == &replay_key)
            .count();
        let source = merged
            .sources
            .iter()
            .find(|(key, _)| key == &replay_key)
            .and_then(|(_, source)| source.as_deref());
        if device_count > 0
            && let Some(source) = source
            && source != peer_addr
        {
            tracing::info!(
                device = %device_id,
                buffered_at = %source,
                reconnected_at = %peer_addr,
                count = device_count,
                "offline replay buffer handed off to a new peer address"
            );
        }
    }
    let mut pending: VecDeque<(ReplayKey, String)> = merged.events.into();
    if !pending.is_empty() {
        tracing::info!(
            peer = %peer_addr,
            count = pending.len(),
            "flushing buffered LAN events on reconnection"
        );
    }
    while let Some((key, event)) = pending.pop_front() {
        if !should_deliver(subscription.as_ref(), &event) {
            continue;
        }
        if !conn.can_carry(&event) {
            // Undeliverable forever (see PeerTx::can_carry):
            // re-buffering it would wedge every reconnect behind
            // this line, so it is dropped and the queue behind it
            // still flushes.
            tracing::warn!(
                peer = %peer_addr,
                bytes = event.len(),
                "dropping buffered LAN event past the transport cap — it can never be delivered to this peer"
            );
            continue;
        }
        if let Err(e) = send_line_timed(&mut conn, &event).await {
            tracing::debug!(
                peer = %peer_addr,
                error = %e,
                "failed to flush buffered events to reconnecting peer"
            );
            // Re-buffer the failed line plus every still-queued one,
            // each under the key it was drained from (caps enforced by
            // `push`). Deliberately not session-gated: this session
            // drained these lines exclusively, so a newer session
            // never saw them and dropping them would lose events.
            let mut undelivered: VecDeque<(ReplayKey, String)> =
                std::iter::once((key, event)).collect();
            undelivered.append(&mut pending);
            for (rk, ev) in undelivered {
                offline_buffer.push(&rk, &peer_addr, ev).await;
            }
            return;
        }
    }

    // Phase 3: Normal broadcast loop with heartbeat.
    let mut heartbeat =
        tokio::time::interval(std::time::Duration::from_secs(HEARTBEAT_INTERVAL_SECS));
    // Skip the immediate first tick so the heartbeat doesn't fire
    // before initial events are flushed.
    heartbeat.tick().await;

    if let Some(handler) = uplink_handler {
        let mut uplink_limiter = UplinkRateLimiter::new(std::time::Instant::now());
        loop {
            tokio::select! {
                biased;

                msg = rx.recv() => {
                    match msg {
                        Ok(msg) => {
                            if !should_deliver(subscription.as_ref(), &msg) {
                                continue;
                            }
                            if !conn.can_carry(&msg) {
                                tracing::warn!(
                                    peer = %peer_addr,
                                    bytes = msg.len(),
                                    "dropping LAN event past the transport cap — it can never be delivered to this peer"
                                );
                                continue;
                            }
                            // A peer that stops reading must not pin this task (and
                            // its events) forever: the send has a deadline, and a
                            // missed deadline is treated exactly like a write error.
                            match send_line_timed(&mut conn, &msg).await {
                                Ok(()) => {}
                                Err(e) if e.kind() != std::io::ErrorKind::TimedOut => {
                                    tracing::debug!(
                                        peer = %peer_addr,
                                        error = %e,
                                        "LAN peer disconnected, event buffered"
                                    );
                                    session.buffer_live(&replay_key, &peer_addr, msg).await;
                                    return;
                                }
                                Err(_) => {
                                    tracing::warn!(
                                        peer = %peer_addr,
                                        timeout_secs = PEER_SEND_TIMEOUT.as_secs(),
                                        "LAN peer stopped reading — disconnecting so it reconnects"
                                    );
                                    session.buffer_live(&replay_key, &peer_addr, msg).await;
                                    return;
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(count)) => {
                            // The ring has already overwritten the events this peer
                            // missed, so there is nothing to replay. Continuing would
                            // leave it silently out of date — KDS tickets and table
                            // transitions included — while it looks connected. Closing
                            // makes the peer reconnect, and the reconnect path pulls the
                            // queue/table snapshots (see `discover` handling above).
                            tracing::warn!(
                                peer = %peer_addr,
                                skipped = count,
                                "LAN peer lagged — closing so it reconnects and re-snapshots"
                            );
                            return;
                        }
                        Err(broadcast::error::RecvError::Closed) => {
                            tracing::debug!(peer = %peer_addr, "LAN forwarder shutting down");
                            return;
                        }
                    }
                }

                incoming_res = conn.read_line() => {
                    match incoming_res {
                        Ok(Some(line)) => {
                            // Rate-limit every incoming line, not only
                            // uplinks: decrypt/parse cost is paid either
                            // way, and excess is dropped (not a
                            // disconnect, which would force a reconnect
                            // snapshot and amplify the flood).
                            if !uplink_limiter.allow_at(std::time::Instant::now()) {
                                if uplink_limiter.dropped == 1
                                    || uplink_limiter.dropped.is_multiple_of(1000)
                                {
                                    tracing::warn!(
                                        peer = %peer_addr,
                                        dropped = uplink_limiter.dropped,
                                        "LAN peer uplink rate limit exceeded — dropping excess lines"
                                    );
                                }
                                continue;
                            }
                            let trimmed = line.trim();
                            if is_uplink_line(trimmed) {
                                dispatch_uplink(
                                    &handler,
                                    subscription.as_ref(),
                                    trimmed,
                                    &peer_addr,
                                );
                            }
                        }
                        Ok(None) => {
                            tracing::debug!(peer = %peer_addr, "LAN peer disconnected (EOF)");
                            return;
                        }
                        Err(e) => {
                            tracing::debug!(peer = %peer_addr, error = %e, "LAN peer read error");
                            return;
                        }
                    }
                }

                _ = heartbeat.tick() => {
                    // The heartbeat is a write like any other: a peer that stopped
                    // reading must not pin this task on an otherwise idle link.
                    match send_line_timed(&mut conn, "{\"type\":\"ping\"}").await {
                        Err(e) if e.kind() != std::io::ErrorKind::TimedOut => {
                            tracing::debug!(
                                peer = %peer_addr,
                                error = %e,
                                "LAN peer disconnected (heartbeat)"
                            );
                            return;
                        }
                        Err(_) => {
                            tracing::warn!(
                                peer = %peer_addr,
                                timeout_secs = PEER_SEND_TIMEOUT.as_secs(),
                                "LAN peer stopped reading (heartbeat) — disconnecting"
                            );
                            return;
                        }
                        Ok(()) => {}
                    }
                }
            }
        }
    } else {
        loop {
            tokio::select! {
                biased;

                msg = rx.recv() => {
                    match msg {
                        Ok(msg) => {
                            if !should_deliver(subscription.as_ref(), &msg) {
                                continue;
                            }
                            if !conn.can_carry(&msg) {
                                tracing::warn!(
                                    peer = %peer_addr,
                                    bytes = msg.len(),
                                    "dropping LAN event past the transport cap — it can never be delivered to this peer"
                                );
                                continue;
                            }
                            if let Err(e) = send_line_timed(&mut conn, &msg).await {
                                tracing::debug!(
                                    peer = %peer_addr,
                                    error = %e,
                                    "LAN peer disconnected, event buffered"
                                );
                                session.buffer_live(&replay_key, &peer_addr, msg).await;
                                return;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(count)) => {
                            // Same rule as the uplink loop above: a lagged receiver
                            // cannot be brought back in line, so close and re-snapshot.
                            tracing::warn!(
                                peer = %peer_addr,
                                skipped = count,
                                "LAN peer lagged — closing so it reconnects and re-snapshots"
                            );
                            return;
                        }
                        Err(broadcast::error::RecvError::Closed) => {
                            tracing::debug!(peer = %peer_addr, "LAN forwarder shutting down");
                            return;
                        }
                    }
                }

                _ = heartbeat.tick() => {
                    if let Err(e) = send_line_timed(&mut conn, "{\"type\":\"ping\"}").await {
                        tracing::debug!(
                            peer = %peer_addr,
                            error = %e,
                            "LAN peer disconnected (heartbeat)"
                        );
                        return;
                    }
                }
            }
        }
    }
}

/// How long one event write to a peer may take before that peer is treated as
/// gone. A peer that stops reading blocks `send_line` on its socket buffer
/// forever, pinning its task and starving the broadcast receiver behind it.
const PEER_SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

#[cfg(test)]
#[path = "peer_tests.rs"]
mod tests;
