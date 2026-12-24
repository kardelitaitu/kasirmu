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

// ── Peer wire types + PSK compare (DC-1) ────────────────────────────

/// Constant-time equality for PSK comparison (DC-1 fix).
///
/// Both inputs are hashed with HMAC-SHA256 under a fixed local key and the
/// digests are compared with `verify_slice` (constant-time). String `==`
/// short-circuits on the first differing byte, leaking the matching-prefix
/// length of the secret through response timing. Length differences are
/// also absorbed because both sides collapse to equal-length digests.
///
/// # Threat-model note (DC-1)
///
/// The PSK still travels **in cleartext** inside the hello JSON, so a LAN
/// observer who sees the first connect learns the key — this handshake is
/// LAN discovery-filtering, not transport security. Upgrading to TLS (or a
/// noise-PSK handshake where the key never crosses the wire) is the real
/// fix and is tracked as future work.
fn psk_matches(provided: &str, expected: &str) -> bool {
    use hmac::{Hmac, Mac};
    type HmacSha256 = Hmac<sha2::Sha256>;
    let mut mac_provided = HmacSha256::new_from_slice(b"kasirmu-lan-psk-compare")
        // INVARIANT: HMAC accepts keys of any length (RFC 2104), so a fixed
        // literal domain-separation key cannot fail.
        .expect("fixed key length is valid");
    mac_provided.update(provided.as_bytes());
    let mut mac_expected = HmacSha256::new_from_slice(b"kasirmu-lan-psk-compare")
        // INVARIANT: HMAC accepts keys of any length (RFC 2104), so a fixed
        // literal domain-separation key cannot fail.
        .expect("fixed key length is valid");
    mac_expected.update(expected.as_bytes());
    mac_provided
        .verify_slice(&mac_expected.finalize().into_bytes())
        .is_ok()
}

/// First message a peer must send when PSK is configured.
///
/// `station_ids`/`device_id` are the kds-sync subscription fields; both
/// are `#[serde(default)]` so a pre-kds-sync hello line parses unchanged
/// and yields no subscription (see [`kds_sync`] for the wire-compat story).
#[derive(Debug, Deserialize)]
struct HelloMsg {
    op: String,
    psk: String,
    #[serde(default)]
    station_ids: Vec<String>,
    #[serde(default)]
    device_id: Option<String>,
}

/// A peer request for KDS discovery information.
///
/// `want_queue` opts the response into a live `active_queue` snapshot
/// injection (see `kds_sync::build_discovery_response`); `station_ids`
/// and `device_id` carry the same subscription semantics as on
/// [`HelloMsg`] for loopback binds without a PSK. All are
/// `#[serde(default)]` — legacy `{"op":"discover"}` bytes parse as before.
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

// ── Peer handler ─────────────────────────────────────────────────────

/// Read events from the broadcast channel and forward them to one peer.
///
/// Phase 0 selects and authenticates the transport (noise-psk-v1 or
/// legacy-psk-v1 hello) when a PSK is configured; loopback binds without
/// a PSK keep the original passive-connect behavior. A legacy hello may
/// additionally carry the kds-sync subscription fields (`station_ids`,
/// `device_id`) — absent on pre-kds-sync clients, which then receive
/// every event as before. Phase 1 answers an optional discovery request,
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
/// handshake, so bytes a buffered read pulls past a newline — e.g. a
/// `discover` line pipelined into the same TCP segment as the legacy
/// `hello` — survive into phase 1 instead of dying with a transient
/// reader (the Phase-0 over-read defect this replaced).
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

/// One accepted peer, from handshake through teardown.
///
/// Ten parameters, all of them values the accept loop already holds: bundling them into a
/// struct would move the same data behind a name nobody reuses, so the lint is allowed here.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_peer(
    stream: TcpStream,
    peer_addr: String,
    mut rx: broadcast::Receiver<String>,
    offline_buffer: OfflineReplayBuffer,
    psk: Option<Arc<String>>,
    discovery_payload: Option<Arc<String>>,
    kds_queue: Option<KdsQueueProvider>,
    table_provider: Option<TableStateProvider>,
    lease_provider: Option<TableLeaseProvider>,
    uplink_handler: Option<UplinkHandler>,
) {
    let timeout_dur = std::time::Duration::from_secs(PSK_HANDSHAKE_TIMEOUT_SECS);
    // Per-peer kds-sync subscription; None = receive everything
    // (pre-kds-sync peers and Expo devices keep the legacy behavior).
    let mut subscription: Option<PeerSubscription> = None;

    // One connection-level BufReader for the entire connection: created
    // before the first byte is read, used by the phase-0 selector read,
    // the legacy hello, the noise handshake frames, and the phase-1
    // discovery read, then moved into `PeerTx` so nothing ever reads the
    // raw socket underneath it. A BufReader fills its 8 KB buffer past
    // the current newline; if that reader were transient (as the
    // phase-0 hello reader used to be) the over-read bytes die with it,
    // and a client that pipelines `hello\n{"op":"discover",...}\n` in
    // one TCP segment loses the discover line forever. Two readers must
    // never cover one stream at once.
    let mut reader = BufReader::new(stream);

    // Phase 0: authentication + transport selection (only when a PSK is
    // configured — the external-bind mode). The first stream byte picks
    // the protocol: 0x01 = noise-psk-v1 (encrypted, key never crosses
    // the wire), '{' = legacy-psk-v1 cleartext JSON hello.
    let mut conn: PeerTx = if let Some(expected_psk) = &psk {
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
        match sel[0] {
            NOISE_MAGIC_BYTE => {
                // The reader already owns this borrow of the stream: the
                // selector read may have buffered message 1 (or more)
                // into it, so the handshake must consume through the
                // same reader to keep the frame sequence in wire order.
                match tokio::time::timeout(
                    timeout_dur,
                    noise_handshake_responder(&mut reader, expected_psk),
                )
                .await
                {
                    Ok(Ok(state)) => {
                        tracing::debug!(peer = %peer_addr, "LAN noise-psk-v1 handshake accepted");
                        PeerTx::new_noise(reader, state)
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(peer = %peer_addr, error = %e, "LAN noise-psk-v1 handshake rejected");
                        return;
                    }
                    Err(_elapsed) => {
                        tracing::warn!(peer = %peer_addr, "LAN noise-psk-v1 handshake timed out");
                        return;
                    }
                }
            }
            b'{' => {
                // Legacy-psk-v1: the selector byte was the opening brace,
                // so rebuild the line and parse the rest of the hello.
                // The shared reader keeps any bytes that arrived after
                // the hello newline alive for phase 1.
                let read_result = tokio::time::timeout(timeout_dur, async {
                    match crate::noise::read_bounded_line(&mut reader).await? {
                        // The selector byte was consumed as the `{` we seeded.
                        Some(rest) => Ok::<_, std::io::Error>(format!("{{{rest}")),
                        None => Ok(String::new()),
                    }
                })
                .await;
                match read_result {
                    Ok(Ok(line)) if !line.is_empty() => {
                        match serde_json::from_str::<HelloMsg>(line.trim()) {
                            // DC-1 fix: constant-time comparison (see
                            // `psk_matches`) instead of plain string equality.
                            Ok(msg) if msg.op == "hello" && psk_matches(&msg.psk, expected_psk) => {
                                // kds-sync: honor optional subscription
                                // fields; a legacy hello yields None and the
                                // peer keeps receiving everything.
                                subscription = kds_sync::subscription_from_wire(
                                    msg.station_ids,
                                    msg.device_id,
                                );
                                tracing::debug!(peer = %peer_addr, "LAN legacy-psk-v1 handshake accepted");
                                PeerTx::Plain(reader)
                            }
                            _ => {
                                tracing::warn!(peer = %peer_addr, "LAN PSK handshake rejected — bad credentials");
                                return;
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(peer = %peer_addr, error = %e, "LAN PSK handshake failed — read error");
                        return;
                    }
                    Ok(Ok(_)) => {
                        tracing::warn!(peer = %peer_addr, "LAN PSK handshake closed before a hello arrived");
                        return;
                    }
                    Err(_elapsed) => {
                        tracing::warn!(peer = %peer_addr, "LAN PSK handshake timed out");
                        return;
                    }
                }
            }
            other => {
                tracing::warn!(
                    peer = %peer_addr,
                    selector = other,
                    "LAN handshake rejected — unknown protocol selector"
                );
                return;
            }
        }
    } else {
        PeerTx::Plain(reader)
    };

    // Phase 1: Handle discovery request (if enabled). KDS devices send
    // `{"op":"discover"}` after connecting to learn the Restaurant POS
    // identity and available devices. The wire shape follows the
    // negotiated transport: plain peers read/write JSON lines, noise
    // peers read/write encrypted frames.
    if let Some(ref payload) = discovery_payload {
        match &mut conn {
            PeerTx::Noise(stream, state, _) => {
                // Frames are read through the same connection-level
                // reader that consumed the selector byte and the
                // handshake frames, so a discover frame the client
                // wrote back-to-back with message 3 (buffered during
                // the handshake) is read in exact order.
                match tokio::time::timeout(timeout_dur, read_frame(stream)).await {
                    Ok(Ok(ct)) => {
                        let mut pt = vec![0u8; ct.len()];
                        let mut answered = false;
                        if let Ok(n) = state.read_message(&ct, &mut pt) {
                            let text = std::str::from_utf8(&pt[..n]).unwrap_or("");
                            if let Ok(d) = serde_json::from_str::<DiscoverMsg>(text)
                                && d.op == "discover"
                            {
                                // kds-sync: the discover line can carry
                                // the subscription on noise binds (there
                                // is no hello frame to attach it to), and
                                // `want_queue` opts the response into a
                                // live active-queue snapshot.
                                if let Some(sub) =
                                    kds_sync::subscription_from_wire(d.station_ids, d.device_id)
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
                                            "KDS discovery response sent (noise-psk-v1)"
                                        );
                                        answered = true;
                                    }
                                }
                            }
                        }
                        if !answered {
                            // A first frame that is not a discovery request may still
                            // be an uplink event; dropping it loses the peer's first
                            // mutation (LAN-FIRST-UPLINK-LINE-DISCARDED-01).
                            let text = std::str::from_utf8(
                                &pt[..pt.iter().position(|&b| b == 0).unwrap_or(pt.len())],
                            )
                            .unwrap_or("")
                            .trim();
                            if let Some(handler) = &uplink_handler
                                && is_uplink_line(text)
                            {
                                handler(text.to_string());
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
            PeerTx::Plain(stream) => {
                // Reads go through the phase-0 reader: a discover line
                // that arrived in the same TCP segment as the hello is
                // already sitting in its buffer. Writes bypass the
                // reader via `get_mut()` — it never buffers writes, so
                // the socket sees the response byte-identically.
                // The same cap the handshake and every later plain read use:
                // `read_line` grows until a newline, so an unbounded first line
                // here made the "no plain line grows without bound" claim false
                // for exactly the read that happens before streaming starts.
                let read_result =
                    tokio::time::timeout(timeout_dur, crate::noise::read_bounded_line(stream))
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
                                kds_sync::subscription_from_wire(d.station_ids, d.device_id)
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
                            if let Err(e) = stream.get_mut().write_all(response.as_bytes()).await {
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
                            // uses instead of consuming it here.
                            handler(line.trim().to_string());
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
    // claimed first: that is the legacy contract for device-less
    // peers, and it keeps the pre-device behavior byte-for-byte when
    // an address genuinely recurs (the old accept-loop drain keyed
    // solely on `peer_addr` and ran before any handshake).
    let replay_key = ReplayKey::from_subscription(subscription.as_ref(), &peer_addr);
    let addr_key = ReplayKey::Addr(peer_addr.clone());
    let mut pending: VecDeque<(ReplayKey, String)> = VecDeque::new();
    pending.extend(
        offline_buffer
            .drain(&addr_key)
            .await
            .events
            .into_iter()
            .map(|event| (addr_key.clone(), event)),
    );
    if let ReplayKey::Device(device_id) = &replay_key {
        let device_drain = offline_buffer.drain(&replay_key).await;
        if !device_drain.events.is_empty() {
            if let Some(source) = device_drain.source_addr.as_deref()
                && source != peer_addr
            {
                tracing::info!(
                    device = %device_id,
                    buffered_at = %source,
                    reconnected_at = %peer_addr,
                    count = device_drain.events.len(),
                    "offline replay buffer handed off to a new peer address"
                );
            }
            pending.extend(
                device_drain
                    .events
                    .into_iter()
                    .map(|event| (replay_key.clone(), event)),
            );
        }
    }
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
        if let Err(e) = conn.send_line(&event).await {
            tracing::debug!(
                peer = %peer_addr,
                error = %e,
                "failed to flush buffered events to reconnecting peer"
            );
            // Re-buffer the failed line plus every still-queued one,
            // each under the key it was drained from (caps enforced by
            // `push`).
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
        loop {
            tokio::select! {
                biased;

                msg = rx.recv() => {
                    match msg {
                        Ok(msg) => {
                            if !should_deliver(subscription.as_ref(), &msg) {
                                continue;
                            }
                            // A peer that stops reading must not pin this task (and
                            // its events) forever: the send has a deadline, and a
                            // missed deadline is treated exactly like a write error.
                            match tokio::time::timeout(
                                PEER_SEND_TIMEOUT,
                                conn.send_line(&msg),
                            )
                            .await
                            {
                                Ok(Ok(())) => {}
                                Ok(Err(e)) => {
                                    tracing::debug!(
                                        peer = %peer_addr,
                                        error = %e,
                                        "LAN peer disconnected, event buffered"
                                    );
                                    offline_buffer.push(&replay_key, &peer_addr, msg).await;
                                    return;
                                }
                                Err(_) => {
                                    tracing::warn!(
                                        peer = %peer_addr,
                                        timeout_secs = PEER_SEND_TIMEOUT.as_secs(),
                                        "LAN peer stopped reading — disconnecting so it reconnects"
                                    );
                                    offline_buffer.push(&replay_key, &peer_addr, msg).await;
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
                            let trimmed = line.trim();
                            if is_uplink_line(trimmed) {
                                handler(trimmed.to_string());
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
                    match tokio::time::timeout(
                        PEER_SEND_TIMEOUT,
                        conn.send_line("{\"type\":\"ping\"}"),
                    )
                    .await
                    {
                        Ok(Err(e)) => {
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
                        Ok(Ok(())) => {}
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
                            if let Err(e) = conn.send_line(&msg).await {
                                tracing::debug!(
                                    peer = %peer_addr,
                                    error = %e,
                                    "LAN peer disconnected, event buffered"
                                );
                                offline_buffer.push(&replay_key, &peer_addr, msg).await;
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
                    if let Err(e) = conn.send_line("{\"type\":\"ping\"}").await {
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
