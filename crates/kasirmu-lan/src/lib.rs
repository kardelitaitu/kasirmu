/*
last audited 25-07-26 by RSA-Agent (desktop-client slice A: lan_server deep read; DC-1 FIXED 25-07-26; DC-1 FULL FIX 30-08-26)
crate: kasirmu-lan | status: SAFE | lint: CLEAN
findings: DC-1 FIXED (mitigation) — the PSK handshake compare is now constant-time (psk_matches hashes both inputs with HMAC-SHA256 and compares digests via verify_slice; string == short-circuited on the first differing byte). Threat-model note added to the helper doc: the PSK still travels in cleartext in the hello JSON, so this handshake remains LAN discovery-filtering, not transport security. DC-1 FULL FIX 30-08-26 — noise-psk-v1 transport implemented: Noise_XXpsk3_25519_ChaChaPoly_SHA256 via `snow`, PSK mixed into message 3 so it never crosses the wire; first-byte transport selection (0x01 noise / '{' legacy) keeps old KDS clients working; static key derived deterministically from the PSK (domain-separated SHA-256). 5 new tests: handshake+encrypted-event roundtrip, wrong-PSK drop, unknown-selector drop, legacy hello accept, legacy hello reject. DC-2 FIXED — per-peer offline buffer pushes now route through buffer_event_for_peer with a drop-oldest cap of 1,024 events/peer (2 new tests: cap + per-peer isolation; 27 lan_server tests pass). DEVICE-KEYED REPLAY 13-09-26 (agent 5) — the offline buffer moved into the `replay` module and is now keyed by the hello/discover `device_id` when the peer presents one: a reconnecting tablet dials from a NEW ephemeral port, so address keying could never find its queue in production (stamped by agent 4's live validation); device-less peers keep `peer_addr` keying. The drain moved from the accept loop into `handle_peer` phase 2 (the device_id is only known after the handshake), replay still obeys the station filter, and retention is bounded twice (1,024/queue + 8,192 total, drop-oldest, tracing::warn!). Wire format untouched. Otherwise solid: handshake inside the spawned task (accept-loop DoS-safe), bounded broadcast with lagged-peer handling, safe 127.0.0.1 default with PSK required for external bind, heartbeat/replay design documented
G2 LAN HARDENING 25-12-26 — legacy-psk-v1 cleartext hello REMOVED (in-tree client speaks noise-psk-v1; '{' selector refused even with correct PSK, psk_matches/HelloMsg/hmac dep deleted) and uplink identity binding added: dispatch_uplink in peer.rs binds claimed terminal_id/device_id/requester_terminal_id/origin_terminal_id/bumped_by (+ CRDT batch-item origins) to the device_id bound at discover, fail-closed for unbound peers; trusted-shop PSK boundary declared in peer.rs/lib.rs docs. Desktop discovery payload still advertises legacy-psk-v1 (apps/desktop-tauri setup_lan.rs) — follow-up outside this slice. | perf: N/A
*/
//! Headless LAN event transport for kasir.mu, extracted from
//! `apps/desktop-tauri/src/lan_server.rs` (Agent 1, Phase 1.1).
//!
//! Owns the TCP listener, the per-peer offline buffers and the PSK
//! transport; it has no dependency on Tauri, windowing or any GUI
//! crate, so a headless binary can drive it directly.
//!
//! # Wiring status: implemented and wired — the desktop serves it, the tablet dials it
//!
//! **Who starts it.** The desktop shell starts it on **every launch**,
//! unconditionally from its LAN setup phase: that phase constructs
//! [`LanEventForwarder`], calls
//! `platform_startup::spawn_daemon("LAN event forwarder", forwarder.run())`, and
//! subscribes three event-bus handlers (`sale.completed`, `order.course_fired`,
//! `kds.sync`). The bind address comes from `lan_server.bind` and defaults to
//! loopback; `0.0.0.0` is refused unless a non-empty `lan_server.psk` is also
//! set. So the listener is live on every install, confined to `127.0.0.1`
//! unless an operator configures otherwise.
//!
//! **Who consumes it.** The tablet does, since `7fe413920` ("add LanClient and
//! realtime table status sync across terminals"): `apps/mobile-tauri/Cargo.toml`
//! depends on this crate, and its LAN setup phase builds a
//! [`LanClientConfig`] from the resolved server address and calls
//! [`start_lan_client`], parking the returned [`LanClientHandle`] in
//! `LAN_CLIENT_HANDLE`. The desktop's own in-app KDS board is still fed
//! over ordinary IPC from the local database, not over LAN, and
//! `apps/desktop-tauri/src/commands/kds_lan_live_tests.rs` remains the harness
//! peer. **Correction 2026-12-08 (docs-auditor):** this paragraph previously
//! read "Nothing shipped. No client in either shell dials this server:
//! `apps/mobile-tauri` carries no `kasirmu-lan` dependency" — true when written
//! (the reading `docs/plans/_done/done-manager-codebase-review-checklist.md:477`
//! reconciled with decision D6), false since `7fe413920` landed. A retire
//! review read off the old text would have concluded the transport had no
//! consumer.
//!
//! **Why it is kept anyway.** Ruled 2026-09-30 (decision **D6**, reversing its
//! original "retire" recommendation): this crate was then
//! *unwired-but-implemented*, not redundant-and-inert, so it fell on the KEEP
//! side of the project's own class rule. The ruling stands, and its premise has
//! since strengthened: the tablet now dials it in production. Retiring it would
//! destroy a hardened, audited transport (Noise_XXpsk3, constant-time PSK
//! compare, bounded device-keyed replay) to remove a loopback socket.
//! decision** if LAN KDS is dropped as a direction — but that is a product
//! call, not a cleanup one, and it is a multi-site removal rather than the
//! one-line workspace `exclude` D6 originally proposed (this manifest inherits
//! `workspace = true`, so an `exclude` fails).
//!
//! Entry points: [`LanEventForwarder`] (construct with a bind address +
//! optional PSK, then `handle()` for a cloneable [`LanForwarderHandle`]
//! and `run()` to spawn the accept loop). Event-bus bridges are
//! [`SaleCompletedHandler`] / [`CourseFiredHandler`] / [`KdsSyncHandler`];
//! KDS discovery payloads are [`KdsDiscoverResponse`]; multi-terminal KDS
//! state sync (typed events, station-scoped delivery, reconnect
//! snapshots) lives in the `kds_sync` module (re-exported here).
//!
//! LAN event forwarder — a lightweight TCP server that broadcasts domain
//! events to KDS tablet peers on the local network.
//!
//! # Features
//!
//! - Broadcasts `sale.completed` and `order.course_fired` events to all
//!   connected LAN peers via newline-delimited JSON over TCP.
//! - Broadcasts tagged [`kds_sync::KdsSyncEvent`] lines (`kds.order_placed`,
//!   `kds.line_item_bumped`, `kds.order_ready`, `kds.order_recalled`) with
//!   station-scoped delivery: peers subscribe via `station_ids` on their
//!   discover line; peers with no or empty `station_ids` (Expo and
//!   all legacy clients) keep receiving everything.
//! - Sends a `{"type":"ping"}` heartbeat every 5 seconds to detect
//!   silent disconnections.
//! - When a TCP write fails, buffers the undelivered event in an
//!   in-memory queue keyed by replay identity: the peer's `device_id`
//!   when its discover presented one (a reconnecting tablet dials
//!   from a new ephemeral port, so device keying is what makes replay
//!   reachable in production), else its TCP address (legacy peers).
//! - When a peer reconnects, automatically flushes the queues its
//!   identity owns — the device queue plus any queue parked at its
//!   exact address — before entering the normal broadcast loop.
//! - A booting KDS peer can request an active-queue snapshot with
//!   `{"op":"discover","want_queue":true}`; the discovery response then
//!   carries a live `active_queue` [`KdsQueueSnapshot`]
//!   (see [`LanEventForwarder::with_kds_queue`]).
//!
//! # Wire format
//!
//! Each forwarded event is a single line of JSON terminated by `\n`:
//!
//! - `sale.completed`: `{"sale_id":"...","line_items":[...],...}`
//! - `order.course_fired`: `{"sale_id":"...","course_id":"...",...}`
//! - `kds.*`: `{"type":"kds.order_placed","kds_order_id":"...","stations":[...],...}`
//!   — the `"type"` tag is always the first key.
//! - Heartbeat: `{"type":"ping"}`
//!
//! # Transports
//!
//! The first stream byte must be `0x02` — **noise-psk-v2**: a
//! `Noise_XXpsk3_25519_ChaChaPoly_SHA256` handshake whose PSK is
//! Argon2id over the passphrase with a per-store salt (announced by
//! the responder before message 1; the salt is public, the passphrase
//! never crosses the wire). noise-psk-v1 (`0x01`, SHA-256 derivation)
//! serving was removed 2026-12-26 and is refused with an upgrade
//! message, as is the legacy cleartext hello (`'{'`). Every message —
//! handshake and transport — is framed as a 4-byte big-endian length
//! followed by the payload; in transport mode each frame carries
//! exactly one JSON event (the frame boundary replaces the newline),
//! including discovery requests/responses and heartbeats.
//!
//! Plain newline-delimited JSON exists only when the caller leaves
//! `require_psk` off (library tests). The desktop shell always
//! requires v2, auto-provisioning a sealed random loopback passphrase
//! when no operator PSK is set, so loopback is not a plain door.
//!
//! # Trusted-shop boundary
//!
//! The PSK is a *trusted-shop* boundary, not per-terminal
//! authentication: holding it proves shop membership, nothing more.
//! Within that boundary, the `device_id` a peer presents on its
//! `discover` line binds the connection's terminal identity, and
//! uplink events may claim only that identity (`terminal_id`,
//! `requester_terminal_id`, `origin_terminal_id`, `bumped_by`, CRDT
//! batch-item origins) — one terminal cannot release another's table
//! lease or drive KDS/CRDT events as another terminal. A peer that
//! bound no identity may make no identity claim. See
//! `peer::dispatch_uplink` for the exact rule.
//!
//! The reference client sequence lives in `lib_tests.rs`.
//!
//! # Example
//!
//! ```no_run
//! use kasirmu_lan::LanEventForwarder;
//!
//! let forwarder = LanEventForwarder::default();
//! ```

#![deny(unsafe_code)]
// `rustdoc::private_intra_doc_links` is allowed crate-wide here, and ONLY
// that lint. Several public items in this crate document their behaviour by
// naming the private helper that enforces it — which is more useful to a
// reader than a prose restatement, and is the reason rustdoc has a lint for
// it rather than an error. `rustdoc::broken_intra_doc_links` is deliberately
// NOT allowed, so a link to an item that does not exist still fails the
// build. Precedent: `kasirmu-crypto/src/lib.rs`, `platform/core/src/lib.rs`.
#![allow(rustdoc::private_intra_doc_links)]

use std::collections::VecDeque;
use std::sync::Arc;

use foundation::contracts::{EventHandler, HandlerType, ModuleResult};
use kasirmu_core::events::{CourseFired, SaleCompleted};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

pub mod client;
pub mod crdt_sync;
/// LAN peer pin enrolment: pending list, expiry, first-seen observer.
pub mod enrolment;
mod handlers;
mod kds_sync;
mod noise;
mod peer;
mod replay;
pub mod table_sync;

use replay::{OfflineReplayBuffer, ReplayKey};

pub(crate) use noise::{
    NOISE_MAGIC_BYTE, PeerTx, PskVersion, negotiate_version, noise_handshake_responder_v2,
    read_frame, write_frame,
};
// Re-exported only for the reference noise initiator sequence in
// `lib_tests.rs` (the module doc points at it).
#[cfg(test)]
pub(crate) use noise::{
    NOISE_MAX_FRAME, NOISE_V2_MAGIC_BYTE, noise_handshake_initiator_v2_passphrase,
    v2_initiator_state,
};

// Re-exported for the accept loop in `run()` and for the reference peer
// sequences in `lib_tests.rs`, which reach it through `use super::*`.
#[cfg(test)]
pub(crate) use peer::handle_peer;
pub(crate) use peer::handle_peer_with_auth;

pub use client::{LanClientConfig, LanClientHandle, LanEvent, start_lan_client};
// noise-psk-v2 material: the Argon2id PSK for this store plus this device's
// own static key. Public so the desktop shell can load/persist it.
pub use crdt_sync::{
    CRDT_EVENT_TAG_PREFIX, CrdtDeltaBroadcast, CrdtSyncEvent, CrdtSyncHandler,
    EVENT_CRDT_DELTA_BROADCAST,
};
pub use enrolment::{FirstSeenLanPeerCallback, LanPeerEnrolmentObserver, PendingLanPeer};
pub use handlers::{CourseFiredHandler, SaleCompletedHandler};
pub use kds_sync::{
    EVENT_LINE_ITEM_BUMPED, EVENT_ORDER_PLACED, EVENT_ORDER_READY, EVENT_ORDER_RECALLED,
    KDS_EVENT_TAG_PREFIX, KdsLineItemBumped, KdsOrderPlaced, KdsOrderReady, KdsOrderRecalled,
    KdsQueueProvider, KdsQueueSnapshot, KdsQueueTicket, KdsSyncEvent, KdsSyncHandler,
    PeerSubscription, TableLeaseProvider, TableStateProvider, event_station_scope, should_deliver,
};
pub use noise::{
    LAN_PASSPHRASE_MIN_CHARS, LAN_PASSPHRASE_MIN_ENTROPY_BITS, LanPassphraseError, PskV2Config,
    PskV2Error, estimate_lan_passphrase_entropy_bits, validate_lan_passphrase,
};
#[doc(hidden)]
pub use peer::fuzz_parse_discover_msg;
pub use table_sync::{
    EVENT_TABLE_CLAIM_REQUESTED, EVENT_TABLE_LOCK_ACQUIRED, EVENT_TABLE_LOCK_RELEASED,
    EVENT_TABLE_STATUS_CHANGED, TABLE_EVENT_TAG_PREFIX, TableClaimRequested, TableLease,
    TableLeaseTracker, TableLockAcquired, TableLockReleased, TableStatusChanged, TableSyncEvent,
    TableSyncHandler,
};

/// Whether a bind address is loopback-only (LAN-A).
///
/// Accepts the host forms the app can produce: `127.0.0.1`, `localhost`,
/// `::1`, and an empty host (which `TcpListener::bind` treats as
/// "all interfaces", so it is NOT loopback and must be rejected). A host that
/// cannot be parsed as an IP is treated as non-loopback unless it is literally
/// `localhost`, so an unknown hostname fails closed.
fn bind_addr_is_loopback(addr: &str) -> bool {
    // Split host from an optional port. IPv6 literals are bracketed: [::1]:9180.
    // A port, when present, must be non-empty digits — the only form
    // `TcpListener::bind` accepts. Anything else ("[::1]garbage",
    // "localhost:garbage") is malformed and must not earn the loopback
    // exemption on the strength of its host prefix.
    fn port_is_well_formed(port: &str) -> bool {
        !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
    }
    let host = if let Some(rest) = addr.strip_prefix('[') {
        // Bracketed IPv6: [::1] or [::1]:9180, nothing after the bracket
        // except an optional well-formed port.
        match rest.split_once(']') {
            Some((h, "")) => h,
            Some((h, suffix)) if suffix.strip_prefix(':').is_some_and(port_is_well_formed) => h,
            _ => return false,
        }
    } else if addr.matches(':').count() > 1 {
        // An UNBRACKETED IPv6 literal (e.g. "::1", "::"). It carries no port,
        // so splitting on ':' would mangle it — take it whole. This is the case
        // that made "::1" fail the loopback check.
        addr
    } else {
        // IPv4 or hostname, optionally with a port.
        match addr.rsplit_once(':') {
            Some((h, port)) if port_is_well_formed(port) => h,
            Some(_) => return false,
            None => addr,
        }
    };
    if host.is_empty() {
        // "…:9180" with no host means all interfaces.
        return false;
    }
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        // An unparseable hostname is not proven loopback; fail closed.
        Err(_) => false,
    }
}

/// Whether `run()` must refuse to serve this bind configuration (LAN-A).
///
/// A non-loopback bind is served only behind a usable PSK: present and
/// non-blank. `Some("")` or a whitespace-only PSK is not a secret — the
/// noise keys are derived deterministically from the PSK string, so a
/// blank PSK is a publicly known key anyone on the LAN can reproduce.
/// Blankness mirrors `Settings::lan_psk_state` in the desktop caller:
/// `trim().is_empty()` counts as unset, and a set value is used
/// untrimmed, so surrounding whitespace in a real PSK still derives the
/// same key as the peer's. Loopback binds are never refused here: with
/// no PSK they serve plain JSON confined to this host, and with a blank
/// PSK the peer handshake still runs exactly as before.
fn bind_must_be_refused(bind_addr: &str, psk: Option<&str>) -> bool {
    let usable_psk = psk.is_some_and(|psk| !psk.trim().is_empty());
    !usable_psk && !bind_addr_is_loopback(bind_addr)
}

/// Maximum number of pending broadcast messages before old ones are
/// dropped (avoids unbounded memory growth for slow peers).
const CHANNEL_CAPACITY: usize = 256;

/// Interval between heartbeat pings sent to each peer (seconds).
const HEARTBEAT_INTERVAL_SECS: u64 = 5;

/// Timeout for the PSK handshake (seconds).
const PSK_HANDSHAKE_TIMEOUT_SECS: u64 = 5;

// ── LanEventForwarder ────────────────────────────────────────────────

/// How many peer connections one LAN server will hold open at once.
///
/// Without a bound the accept loop spawned a task per connection, so any host on
/// the LAN could pin the POS process's memory and task table by opening sockets
/// and never writing a hello. The cap is generous next to a restaurant's terminal
/// count and small enough that the worst case is survivable.
pub(crate) const MAX_CONCURRENT_PEERS: usize = 64;

/// How many of those slots one source address may hold at once.
///
/// The global cap alone let a single LAN host fill every slot with
/// half-open handshakes (each held for the selector/handshake/discovery
/// timeouts) and deny every legitimate terminal a new connection.
/// Sixteen is far past the terminals one address legitimately presents
/// (each tablet has its own LAN address) and leaves three quarters of
/// the table for everyone else.
pub(crate) const MAX_PEERS_PER_ADDRESS: usize = 16;

/// How many of the peer slots may be in the pre-auth handshake at once.
///
/// The global and per-address caps alone still let a distributed
/// slowloris fill the table: four hosts at 16 silent handshakes each
/// take all 64 slots, each held for the selector plus handshake
/// timeouts, and no legitimate terminal can join. Capping handshakes
/// separately at a quarter of the table reserves the other three
/// quarters for established (authenticated) peers: pre-auth sockets
/// can never starve terminals that already proved the PSK, and the
/// worst-case pre-auth task count drops from 64 to 16. A sustained
/// flood can still saturate these 16 and delay *new* joins until a
/// handshake times out — pre-auth, a legitimate terminal is
/// indistinguishable from an attacker — but it cannot displace or
/// block established peers.
pub(crate) const MAX_CONCURRENT_HANDSHAKES: usize = 16;

/// How many handshakes one source address may run at once.
///
/// Far below the established per-address cap: one terminal needs one
/// handshake (a retry overlapping a dying attempt makes two), so four
/// is generous, and saturating the global handshake budget now takes
/// at least four distinct addresses instead of one host's 16 sockets
/// counting four times over. Established peers keep the 16 cap above.
pub(crate) const MAX_HANDSHAKES_PER_ADDRESS: usize = 4;

/// Per-address slot accounting: every live peer, and the subset still
/// in the pre-auth handshake.
#[derive(Default)]
struct AddressCounts {
    total: usize,
    handshaking: usize,
}

/// The connection slots a LAN server hands out, one per live peer.
///
/// A slot is released when the peer task ends (the guard is owned by that
/// task), so a crashed or disconnected peer never leaks capacity. Each
/// slot starts life holding a handshake permit (see
/// [`MAX_CONCURRENT_HANDSHAKES`]); the peer task returns that permit
/// once authentication completes, via [`PeerSlot::take_handshake`].
pub(crate) struct PeerSlots {
    semaphore: std::sync::Arc<tokio::sync::Semaphore>,
    handshake_semaphore: std::sync::Arc<tokio::sync::Semaphore>,
    per_address: std::sync::Mutex<std::collections::HashMap<std::net::IpAddr, AddressCounts>>,
}

/// One held peer slot; dropping it frees the global and per-address counts.
pub(crate) struct PeerSlot {
    _permit: tokio::sync::OwnedSemaphorePermit,
    slots: std::sync::Arc<PeerSlots>,
    address: std::net::IpAddr,
    handshake: Option<HandshakeSlot>,
}

/// The pre-auth half of a peer slot; dropping it frees one global and
/// per-address handshake permit. Handed to the peer task separately so
/// it can be dropped the moment authentication completes, while the
/// peer slot itself lives for the whole connection.
pub(crate) struct HandshakeSlot {
    _permit: tokio::sync::OwnedSemaphorePermit,
    slots: std::sync::Arc<PeerSlots>,
    address: std::net::IpAddr,
}

impl PeerSlot {
    /// Detach the handshake permit so the peer task can release it
    /// after authentication; `None` if already taken.
    pub(crate) fn take_handshake(&mut self) -> Option<HandshakeSlot> {
        self.handshake.take()
    }

    /// Release the handshake permit in place (authentication done).
    #[cfg(test)]
    pub(crate) fn finish_handshake(&mut self) {
        self.handshake = None;
    }
}

impl Drop for HandshakeSlot {
    fn drop(&mut self) {
        if let Ok(mut counts) = self.slots.per_address.lock()
            && let Some(count) = counts.get_mut(&self.address)
        {
            count.handshaking = count.handshaking.saturating_sub(1);
            // When the peer slot dropped first (task ended mid-handshake)
            // this is the last count standing; remove the entry so the
            // map cannot grow with every distinct source address seen.
            if count.total == 0 && count.handshaking == 0 {
                counts.remove(&self.address);
            }
        }
    }
}

impl Drop for PeerSlot {
    fn drop(&mut self) {
        // `handshake` drops after this, freeing its own count.
        if let Ok(mut counts) = self.slots.per_address.lock()
            && let Some(count) = counts.get_mut(&self.address)
        {
            count.total = count.total.saturating_sub(1);
            if count.total == 0 && count.handshaking == 0 {
                counts.remove(&self.address);
            }
        }
    }
}

impl PeerSlots {
    /// Create `max` slots behind a shared handle. The handshake budget
    /// scales down with a smaller table so it never exceeds it.
    pub(crate) fn new(max: usize) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            semaphore: std::sync::Arc::new(tokio::sync::Semaphore::new(max)),
            handshake_semaphore: std::sync::Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_HANDSHAKES.min(max),
            )),
            per_address: std::sync::Mutex::new(std::collections::HashMap::new()),
        })
    }

    /// Take one slot for `address` without waiting; `None` means the
    /// server is at its global cap, this address is at its own, or the
    /// pre-auth handshake budget (global or per-address) is spent.
    pub(crate) fn try_hold(
        self: &std::sync::Arc<Self>,
        address: std::net::IpAddr,
    ) -> Option<PeerSlot> {
        {
            let mut counts = self.per_address.lock().ok()?;
            let count = counts.entry(address).or_default();
            if count.total >= MAX_PEERS_PER_ADDRESS
                || count.handshaking >= MAX_HANDSHAKES_PER_ADDRESS
            {
                return None;
            }
            count.total += 1;
            count.handshaking += 1;
        }
        let permits = self
            .semaphore
            .clone()
            .try_acquire_owned()
            .and_then(|permit| {
                self.handshake_semaphore
                    .clone()
                    .try_acquire_owned()
                    .map(|handshake| (permit, handshake))
            });
        match permits {
            Ok((permit, handshake_permit)) => Some(PeerSlot {
                _permit: permit,
                slots: std::sync::Arc::clone(self),
                address,
                handshake: Some(HandshakeSlot {
                    _permit: handshake_permit,
                    slots: std::sync::Arc::clone(self),
                    address,
                }),
            }),
            Err(_) => {
                // Roll the per-address counts back: no slot was handed out.
                if let Ok(mut counts) = self.per_address.lock()
                    && let Some(count) = counts.get_mut(&address)
                {
                    count.total = count.total.saturating_sub(1);
                    count.handshaking = count.handshaking.saturating_sub(1);
                    if count.total == 0 && count.handshaking == 0 {
                        counts.remove(&address);
                    }
                }
                None
            }
        }
    }
}

/// A lightweight TCP event forwarder that broadcasts domain events to
/// LAN peers (KDS tablets, secondary displays, etc.).
///
/// Clone the handle for passing into `tokio::spawn` or event handlers.
#[derive(Clone)]
pub struct LanEventForwarder {
    tx: broadcast::Sender<String>,
    /// Undelivered events awaiting replay, keyed by replay identity:
    /// `device_id` when the peer presented one, else the peer address
    /// (see the `replay` module).
    offline_buffer: OfflineReplayBuffer,
    /// TCP bind address (e.g. `"127.0.0.1:9180"` or `"0.0.0.0:9180"`).
    bind_addr: String,
    /// Optional pre-shared key for external bind mode.
    /// A blank (`""`/whitespace) PSK is not usable: `run()` refuses a
    /// non-loopback bind behind one (see `bind_must_be_refused`).
    /// Operator passphrase, retained for bind policy. Peers authenticate
    /// via noise-psk-v2 only (v1 removed 2026-12-26); the passphrase
    /// itself never crosses the wire.
    psk: Option<Arc<String>>,
    /// noise-psk-v2 material: the Argon2id key (derived once from the
    /// passphrase and the store's persisted salt) plus this device's own
    /// static key. Required to serve any peer when `require_psk` is set.
    psk_v2: Option<Arc<PskV2Config>>,
    /// Refuse plain sessions: every peer must complete noise-psk-v2,
    /// on loopback too, and missing material fails closed. The desktop
    /// shell always sets this (auto-provisioning loopback material);
    /// library tests may leave it off for plain-transport coverage.
    require_psk: bool,
    /// Discovery payload returned when a peer sends `{"op":"discover"}`.
    /// Set at construction time; `None` disables discovery responses.
    discovery_payload: Option<Arc<String>>,
    /// Live active-queue snapshot source for reconnecting KDS peers
    /// (`{"op":"discover","want_queue":true}`). `None` disables snapshot
    /// injection — legacy discovery responses are then byte-identical.
    kds_queue: Option<KdsQueueProvider>,
    /// Live floor table snapshot source for reconnecting peers
    /// (`{"op":"discover","want_tables":true}`).
    table_provider: Option<TableStateProvider>,
    /// Live active table leases snapshot source for reconnecting peers
    /// (`{"op":"discover","want_tables":true}`).
    lease_provider: Option<TableLeaseProvider>,
    /// Optional handler for processing uplink messages from connected peers.
    uplink_handler: Option<UplinkHandler>,
    /// Pin-enrolment seam: reports each first-seen unpinned device
    /// key once (see [`LanPeerEnrolmentObserver`]). `None` keeps the
    /// log-only enrolment record.
    enrolment_observer: Option<Arc<LanPeerEnrolmentObserver>>,
}

/// Callback for processing uplink lines received from connected LAN peers.
pub type UplinkHandler = Arc<dyn Fn(String) + Send + Sync>;

/// Handle for registering event bus handlers.
///
/// Obtained via [`LanEventForwarder::handle()`].
#[derive(Clone)]
pub struct LanForwarderHandle {
    tx: broadcast::Sender<String>,
}

impl LanEventForwarder {
    /// Create a new forwarder with an empty offline buffer.
    pub fn new(bind_addr: String, psk: Option<String>) -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        Self {
            tx,
            offline_buffer: OfflineReplayBuffer::new(),
            bind_addr,
            psk: psk.map(Arc::new),
            psk_v2: None,
            require_psk: false,
            discovery_payload: None,
            kds_queue: None,
            table_provider: None,
            lease_provider: None,
            uplink_handler: None,
            enrolment_observer: None,
        }
    }

    /// Set the discovery payload for KDS device enrollment.
    ///
    /// When set, a peer can send `{"op":"discover"}` after the
    /// PSK handshake (if any) and receive this JSON payload as a
    /// response. The payload should contain the restaurant POS
    /// identity, active devices, and version information.
    pub fn with_discovery(mut self, payload: String) -> Self {
        self.discovery_payload = Some(Arc::new(payload));
        self
    }

    /// Attach a handler for uplink messages sent by connected LAN peers.
    pub fn with_uplink_handler(mut self, handler: UplinkHandler) -> Self {
        self.uplink_handler = Some(handler);
        self
    }

    /// Attach a live active-queue snapshot provider for KDS reconnect
    /// reconciliation.
    ///
    /// When set **and** a peer's discovery request carries
    /// `want_queue: true`, the discovery response gains an `active_queue`
    /// key holding a [`KdsQueueSnapshot`] captured at response time
    /// (injection logic: [`kds_sync::build_discovery_response`]). Peers
    /// that do not opt in — every pre-kds-sync client — receive the
    /// payload byte-identically, so this is wire-compatible by
    /// construction. Requires [`Self::with_discovery`] as the response
    /// envelope.
    ///
    /// The provider runs synchronously inside the per-peer accept task:
    /// keep it cheap (serve from an in-memory cache; never block on a
    /// long SQLite read from inside the tokio task).
    //
    // INTEGRATION(kasirmu-lan kds-sync): desktop-client owns the provider
    // wiring — build the KdsQueueProvider at startup in lib.rs next to
    // `LanEventForwarder::new(...)` (chain `.with_kds_queue(...)` after
    // `.with_discovery(...)`), sourcing tickets from the kds_orders /
    // kds_line_items rows and stations from `kasirmu_core::kds::
    // resolve_kds_targets`. Not edited here: apps/desktop-tauri/** is
    // owned by the live registration-gate session.
    pub fn with_kds_queue(mut self, provider: KdsQueueProvider) -> Self {
        self.kds_queue = Some(provider);
        self
    }

    /// Attach a live floor table snapshot provider for reconnect reconciliation.
    pub fn with_table_provider(mut self, provider: TableStateProvider) -> Self {
        self.table_provider = Some(provider);
        self
    }

    /// Attach a live active table lease provider for reconnect reconciliation.
    pub fn with_table_leases(mut self, provider: TableLeaseProvider) -> Self {
        self.lease_provider = Some(provider);
        self
    }

    /// Attach noise-psk-v2 material (Argon2id PSK from the store's salt plus
    /// this device's own static key) — the only transport served.
    pub fn with_psk_v2(mut self, config: PskV2Config) -> Self {
        self.psk_v2 = Some(Arc::new(config));
        self
    }

    /// Require noise-psk-v2 from every peer, loopback included; plain
    /// sessions are refused and missing material fails closed.
    pub fn with_require_psk(mut self, require: bool) -> Self {
        self.require_psk = require;
        self
    }

    /// Attach the pin-enrolment callback: invoked once per first-seen
    /// unpinned device key with `(key_hex, peer_addr)`, after the
    /// handshake proves the key and before any pin refusal, so a new
    /// terminal can be approved from the pending list without
    /// reopening enrolment. The seen set is capped
    /// ([`enrolment::MAX_SEEN_LAN_PEER_KEYS`]); the callback runs in
    /// the peer task and must not block.
    pub fn with_first_seen_peer_callback(mut self, callback: FirstSeenLanPeerCallback) -> Self {
        self.enrolment_observer = Some(Arc::new(LanPeerEnrolmentObserver::new(callback)));
        self
    }

    /// Return a handle for registering event bus subscribers.
    pub fn handle(&self) -> LanForwarderHandle {
        LanForwarderHandle {
            tx: self.tx.clone(),
        }
    }

    /// Bind the TCP listener and start accepting connections.
    ///
    /// Spawns a tokio task for each accepted connection that:
    /// 1. Optionally performs a PSK handshake (for external bind)
    /// 2. Negotiates the peer's subscription and replays the buffered
    ///    events its replay identity owns — the `device_id` queue (when
    ///    the discover carried one) plus any queue parked at the
    ///    exact peer address — before streaming goes live
    /// 3. Subscribes to the broadcast channel
    /// 4. Sends heartbeat pings every 5s
    /// 5. Buffers events on write failure and exits
    pub async fn run(self) {
        // LAN-A: refuse to serve a non-loopback bind without a usable
        // (present, non-blank) PSK — see `bind_must_be_refused`. The
        // caller used to be trusted to pair "external address" with "a PSK" —
        // the desktop app did so with an exact-string check for `"0.0.0.0"`,
        // which any other external spelling (`"::"`, a LAN IP, `"0.0.0.0:9180"`)
        // would slip past, exposing every event as cleartext. The check belongs
        // here, where the actual bind address is known and cannot be compared
        // wrongly by a caller.
        if bind_must_be_refused(&self.bind_addr, self.psk.as_ref().map(|psk| psk.as_str())) {
            tracing::error!(
                address = %self.bind_addr,
                "refusing to serve the LAN forwarder without a usable (non-blank) PSK on a \
                 non-loopback address — events would be readable by anyone on the network; \
                 bind 127.0.0.1 or configure a PSK"
            );
            return;
        }

        let listener = match TcpListener::bind(&self.bind_addr).await {
            Ok(l) => {
                tracing::info!(address = %self.bind_addr, "LAN event forwarder started");
                l
            }
            Err(e) => {
                tracing::error!(address = %self.bind_addr, error = %e, "failed to bind LAN forwarder");
                return;
            }
        };

        let psk = self.psk.clone();
        let psk_v2 = self.psk_v2.clone();
        let require_psk = self.require_psk;
        let kds_queue = self.kds_queue.clone();
        let table_provider = self.table_provider.clone();
        let lease_provider = self.lease_provider.clone();
        let uplink = self.uplink_handler.clone();
        let enrolment_observer = self.enrolment_observer.clone();

        let slots = PeerSlots::new(MAX_CONCURRENT_PEERS);
        loop {
            match listener.accept().await {
                Ok((stream, peer_addr)) => {
                    let addr = peer_addr.to_string();
                    tracing::debug!(peer = %addr, "LAN peer connected");

                    // A host that keeps sockets open without speaking must not be
                    // able to grow the task table without bound.
                    let Some(mut slot) = slots.try_hold(peer_addr.ip()) else {
                        tracing::warn!(
                            peer = %addr,
                            limit = MAX_CONCURRENT_PEERS,
                            "LAN peer refused — connection limit reached"
                        );
                        continue;
                    };

                    // Replay-buffer draining happens inside `handle_peer`
                    // once the discover line has revealed the
                    // peer's `device_id` (the accept loop knows only the
                    // ephemeral address, which a reconnecting tablet
                    // never presents twice).
                    let rx = self.tx.subscribe();
                    let buffer = self.offline_buffer.clone();
                    let psk_clone = psk.clone();
                    let psk_v2_clone = psk_v2.clone();
                    let discovery = self.discovery_payload.clone();
                    let kds_queue_clone = kds_queue.clone();
                    let table_provider_clone = table_provider.clone();
                    let lease_provider_clone = lease_provider.clone();
                    let uplink_clone = uplink.clone();
                    let enrolment_clone = enrolment_observer.clone();
                    // The handshake permit travels with the task and is
                    // dropped there once authentication completes; the
                    // peer slot itself is held for the whole connection.
                    let handshake = slot.take_handshake();
                    tokio::spawn(async move {
                        // Released when the peer task ends.
                        let _slot = slot;
                        handle_peer_with_auth(
                            stream,
                            addr,
                            rx,
                            buffer,
                            psk_clone,
                            psk_v2_clone,
                            require_psk,
                            discovery,
                            kds_queue_clone,
                            table_provider_clone,
                            lease_provider_clone,
                            uplink_clone,
                            handshake,
                            enrolment_clone,
                        )
                        .await;
                    });
                }
                Err(e) => {
                    tracing::warn!(error = %e, "LAN accept failed");
                    // Back off instead of spinning: a persistent accept
                    // error (fd exhaustion under a connection flood) would
                    // otherwise busy-loop a core for as long as it lasts.
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }

    /// Send an event JSON string to all connected peers.
    ///
    /// Multi-terminal: events broadcast to ALL connected terminals in the
    /// same store. Terminal-specific events (e.g., KDS ack) should be
    /// filtered by the receiver using terminal_id from the event payload.
    ///
    /// Exception (kds-sync): lines tagged `{"type":"kds.*", ...}` are
    /// filtered **server-side** per peer by their station subscription
    /// ([`should_deliver`]) before delivery, so a station terminal never
    /// receives another station's tickets; Expo/legacy peers still get
    /// every line.
    ///
    /// This is non-blocking — broadcast messages are queued in the
    /// channel and delivered asynchronously.
    pub fn broadcast(&self, event_json: String) {
        let _ = self.tx.send(event_json);
    }

    /// Return the number of buffered events across all disconnected peers.
    pub async fn buffered_count(&self) -> usize {
        self.offline_buffer.event_count().await
    }

    /// Return the number of distinct replay identities (a `device_id`, or
    /// a legacy peer address) with buffered events.
    pub async fn buffered_peer_count(&self) -> usize {
        self.offline_buffer.queue_count().await
    }
}

impl Default for LanEventForwarder {
    fn default() -> Self {
        Self::new("127.0.0.1:9180".to_string(), None)
    }
}

/// Discovery endpoint response for KDS device enrollment.
///
/// Deserializes too (kds-sync): a reconnecting KDS peer parses the
/// response — including the optional [`KdsQueueSnapshot`] injected under
/// `active_queue` — with this same type. Pre-kds-sync payloads omit the
/// field and still deserialize thanks to `#[serde(default)]`.
///
/// Fields are owned `String`s: `&'static str` fields make the serde
/// derive emit `Deserialize<'static>` only, which is not
/// `DeserializeOwned`, so a peer could never parse a wire response held
/// in an owned buffer. The JSON bytes are unchanged by the field types.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct KdsDiscoverResponse {
    /// The Restaurant POS terminal ID.
    pub restaurant_pos_id: String,
    /// Active KDS devices registered under this POS.
    pub devices: Vec<kasirmu_core::kds::KdsDevice>,
    /// Application version.
    pub version: String,
    /// LAN transports this POS accepts, in preference order: only
    /// `"noise-psk-v2"` (v1 and the cleartext hello are refused).
    pub transports: Vec<String>,
    /// Reconnect reconciliation (kds-sync): the live active-queue
    /// snapshot, present only when the peer's discovery request opted
    /// in with `want_queue: true` **and** a provider is configured via
    /// [`LanEventForwarder::with_kds_queue`]. `skip_serializing_if`
    /// keeps non-opting traffic byte-identical to the pre-kds-sync
    /// response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_queue: Option<KdsQueueSnapshot>,
    /// Reconnect reconciliation (multi-terminal floor tables): the current table
    /// status snapshot, present only when the peer's discovery request opted
    /// in with `want_tables: true` **and** a provider is configured via
    /// [`LanEventForwarder::with_table_provider`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_states: Option<Vec<kasirmu_core::Table>>,
    /// Reconnect reconciliation (multi-terminal active table leases):
    /// the current active table leases snapshot, present only when the peer's
    /// discovery request opted in with `want_tables: true` **and** a provider
    /// is configured via [`LanEventForwarder::with_table_leases`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_leases: Option<Vec<table_sync::TableLease>>,
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
