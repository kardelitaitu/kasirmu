//! LAN peer pin enrolment: the pending list between first sighting and
//! an operator's approve/reject decision.
//!
//! The pin list (`PskV2Config::PINNED_PEERS_SETTING`) decides which
//! device static keys may connect once enrolment is closed. Before
//! this module the only enrolment record was a log line an operator
//! copied by hand. Now the accept path reports every first-seen
//! unpinned key through [`LanPeerEnrolmentObserver`], the shell
//! persists it in the pending setting ([`crate::enrolment::PENDING_PEERS_SETTING`]),
//! and the bridge doors list/approve/reject entries: approve moves
//! the key into the pin setting, reject drops it.
//!
//! Invariants:
//! - A pending entry expires [`crate::enrolment::PENDING_LAN_PEER_TTL_SECS`] after its
//!   FIRST sighting, however often it reconnects. The window is the
//!   operator's decision deadline, not a liveness signal; approving
//!   after it is refused and the entry pruned, so a key captured long
//!   ago cannot be waved through on stale evidence. An entry dated
//!   in the future is outside the window the same way. The device
//!   can always re-enrol by reconnecting.
//! - Both the in-memory first-seen set and the persisted pending list
//!   are capped at 256. The set evicts oldest-first (a re-report is
//!   deduped by persistence); the list refuses new keys when full
//!   rather than evicting entries an operator is about to judge, so a
//!   flood of junk keys cannot push a legitimate terminal out.
//! - Already-pinned keys are never pending: recording one drops any
//!   stale pending row for it.
//! - A malformed pending setting refuses whole, never silently
//!   empties: the list is evidence of who asked to join.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// Settings key holding the pending enrolment list: a JSON array of
/// [`PendingLanPeer`]. Public material like the pin list, so it lives
/// outside the sealed v2 blob where an operator can inspect it.
pub const PENDING_PEERS_SETTING: &str = "lan_server.noise_v2.pending_peers";

/// Most entries the persisted pending list may hold.
pub const MAX_PENDING_LAN_PEERS: usize = 256;

/// Most device keys the in-memory first-seen set remembers.
pub const MAX_SEEN_LAN_PEER_KEYS: usize = 256;

/// Enrolment window: a pending entry expires this many seconds
/// (7 days) after its first sighting.
pub const PENDING_LAN_PEER_TTL_SECS: i64 = 7 * 24 * 60 * 60;

/// Longest peer address retained in a pending entry. Real values are
/// socket addresses; the cap keeps a malformed setting row bounded.
const MAX_PENDING_ADDR_LEN: usize = 256;

/// One device key awaiting an operator decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingLanPeer {
    /// Device static public key, lowercase hex (32 bytes).
    pub key: String,
    /// Unix seconds of the first sighting; anchors the expiry window.
    pub first_seen: i64,
    /// Unix seconds of the most recent recorded sighting.
    pub last_seen: i64,
    /// Peer socket address at the most recent recorded sighting.
    pub addr: String,
}

/// Why an enrolment operation refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EnrolmentError {
    /// The persisted pending list is not the documented JSON shape.
    #[error("lan_server.noise_v2.pending_peers must be a JSON array of pending peer entries")]
    MalformedPendingList,
    /// A key that is not 32 bytes of hex.
    #[error("LAN peer key must be 32 bytes of hex")]
    InvalidKey,
    /// Approve/reject named a key with no pending entry.
    #[error("LAN peer key is not pending enrolment")]
    NotPending,
    /// The enrolment window closed before approval.
    #[error("LAN peer enrolment window has expired; reconnect the device to re-enrol")]
    Expired,
    /// The pin list is at its cap.
    #[error("LAN peer pin list is full")]
    PinnedFull,
}

/// What recording one sighting did to the pending list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingRecordOutcome {
    /// A new pending entry was added.
    Added,
    /// An existing entry's `last_seen`/`addr` were refreshed.
    Updated,
    /// The key is already pinned; nothing is pending for it.
    SkippedPinned,
    /// The list is at its cap; the key was not recorded.
    Full,
}

/// What approving one pending entry did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApproveOutcome {
    /// The key moved from pending into the pin list.
    Approved,
    /// The key was already pinned; any pending row was dropped.
    AlreadyPinned,
}

/// Normalise a device key to lowercase hex, refusing anything that is
/// not exactly 32 bytes of hex.
fn normalise_key(key_hex: &str) -> Result<String, EnrolmentError> {
    let bytes = hex::decode(key_hex.trim()).map_err(|_| EnrolmentError::InvalidKey)?;
    if bytes.len() != 32 {
        return Err(EnrolmentError::InvalidKey);
    }
    Ok(hex::encode(bytes))
}

/// Whether `peer` is outside its enrolment window at `now` (unix
/// secs): the window is `[first_seen, first_seen + TTL)`, so an
/// entry dated in the future (the clock stepped back after the
/// sighting, or a hand-edited setting) is outside it too. Reading
/// a future `first_seen` as fresh would keep the entry approvable
/// until TTL after that future date, defeating the window.
fn is_expired(peer: &PendingLanPeer, now: i64) -> bool {
    !foundation::time_verdict::freshness_verdict(now, peer.first_seen, PENDING_LAN_PEER_TTL_SECS)
        .is_fresh()
}

/// Truncate a peer addr to the persisted cap, in bytes on a char
/// boundary — the same unit [`parse_pending_peers`] refuses past, so
/// a list this module recorded always parses back. Truncating by
/// chars instead let a multibyte addr record at twice the byte cap
/// and then refuse whole on the next read.
fn truncate_addr(addr: &str) -> String {
    if addr.len() <= MAX_PENDING_ADDR_LEN {
        return addr.to_string();
    }
    let mut end = MAX_PENDING_ADDR_LEN;
    while !addr.is_char_boundary(end) {
        end -= 1;
    }
    addr[..end].to_string()
}

/// Drop every expired entry; returns how many were removed. Called on
/// every read/write path so expiry needs no background sweep.
pub fn prune_expired_pending(peers: &mut Vec<PendingLanPeer>, now: i64) -> usize {
    let before = peers.len();
    peers.retain(|peer| !is_expired(peer, now));
    before - peers.len()
}

/// Parse the value of [`PENDING_PEERS_SETTING`].
///
/// A missing or blank value is an empty list. Anything else must be
/// the documented JSON array with 32-byte hex keys; a malformed entry
/// refuses the whole list rather than silently dropping evidence.
/// Keys are normalised to lowercase and duplicate rows folded (the
/// earliest `first_seen` wins, so a hand-edited duplicate cannot
/// extend the window).
///
/// # Errors
///
/// [`EnrolmentError::MalformedPendingList`] for any other shape.
pub fn parse_pending_peers(raw: Option<&str>) -> Result<Vec<PendingLanPeer>, EnrolmentError> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let entries: Vec<PendingLanPeer> =
        serde_json::from_str(raw).map_err(|_| EnrolmentError::MalformedPendingList)?;
    let mut peers: Vec<PendingLanPeer> = Vec::new();
    for mut entry in entries {
        entry.key = normalise_key(&entry.key).map_err(|_| EnrolmentError::MalformedPendingList)?;
        if entry.addr.len() > MAX_PENDING_ADDR_LEN {
            return Err(EnrolmentError::MalformedPendingList);
        }
        match peers.iter_mut().find(|peer| peer.key == entry.key) {
            Some(existing) => {
                existing.first_seen = existing.first_seen.min(entry.first_seen);
                if entry.last_seen >= existing.last_seen {
                    existing.last_seen = entry.last_seen;
                    existing.addr = entry.addr;
                }
            }
            None => peers.push(entry),
        }
    }
    if peers.len() > MAX_PENDING_LAN_PEERS {
        return Err(EnrolmentError::MalformedPendingList);
    }
    Ok(peers)
}

/// Serialise the pending list for [`PENDING_PEERS_SETTING`].
#[must_use]
pub fn serialize_pending_peers(peers: &[PendingLanPeer]) -> String {
    serde_json::to_string(peers).unwrap_or_else(|_| "[]".to_string())
}

/// Record one sighting of an unpinned device key.
///
/// Expired entries are pruned first, so a device returning after its
/// window starts a fresh entry. `pinned_hex` is the current pin list
/// (lowercase hex); a pinned key records nothing and drops any stale
/// pending row. A full list refuses the new key instead of evicting.
///
/// # Errors
///
/// [`EnrolmentError::InvalidKey`] for a non-32-byte hex key.
pub fn record_pending_peer(
    peers: &mut Vec<PendingLanPeer>,
    pinned_hex: &[String],
    key_hex: &str,
    addr: &str,
    now: i64,
) -> Result<PendingRecordOutcome, EnrolmentError> {
    let key = normalise_key(key_hex)?;
    prune_expired_pending(peers, now);
    if pinned_hex.iter().any(|pinned| pinned == &key) {
        peers.retain(|peer| peer.key != key);
        return Ok(PendingRecordOutcome::SkippedPinned);
    }
    if let Some(existing) = peers.iter_mut().find(|peer| peer.key == key) {
        existing.last_seen = existing.last_seen.max(now);
        existing.addr = truncate_addr(addr);
        return Ok(PendingRecordOutcome::Updated);
    }
    if peers.len() >= MAX_PENDING_LAN_PEERS {
        return Ok(PendingRecordOutcome::Full);
    }
    peers.push(PendingLanPeer {
        key,
        first_seen: now,
        last_seen: now,
        addr: truncate_addr(addr),
    });
    Ok(PendingRecordOutcome::Added)
}

/// Approve one pending key into the pin list.
///
/// Approving an already-pinned key is idempotent. Approving after
/// the enrolment window is refused with [`EnrolmentError::Expired`]
/// and the entry pruned; the caller persists the pruned list either
/// way. The pin list shares the pending cap.
///
/// # Errors
///
/// [`EnrolmentError::InvalidKey`], [`EnrolmentError::NotPending`],
/// [`EnrolmentError::Expired`], or [`EnrolmentError::PinnedFull`].
pub fn approve_pending_peer(
    peers: &mut Vec<PendingLanPeer>,
    pinned_hex: &mut Vec<String>,
    key_hex: &str,
    now: i64,
) -> Result<ApproveOutcome, EnrolmentError> {
    let key = normalise_key(key_hex)?;
    if pinned_hex.iter().any(|pinned| pinned == &key) {
        peers.retain(|peer| peer.key != key);
        prune_expired_pending(peers, now);
        return Ok(ApproveOutcome::AlreadyPinned);
    }
    let Some(position) = peers.iter().position(|peer| peer.key == key) else {
        prune_expired_pending(peers, now);
        return Err(EnrolmentError::NotPending);
    };
    if is_expired(&peers[position], now) {
        prune_expired_pending(peers, now);
        return Err(EnrolmentError::Expired);
    }
    if pinned_hex.len() >= MAX_PENDING_LAN_PEERS {
        return Err(EnrolmentError::PinnedFull);
    }
    peers.remove(position);
    prune_expired_pending(peers, now);
    pinned_hex.push(key);
    Ok(ApproveOutcome::Approved)
}

/// Reject one pending key: drop its entry so it must re-enrol (and
/// be re-judged) if it ever returns. Rejecting an expired entry is
/// still a successful removal; rejecting an absent key refuses, so a
/// mistyped key cannot read as a decision.
///
/// # Errors
///
/// [`EnrolmentError::InvalidKey`] or [`EnrolmentError::NotPending`].
pub fn reject_pending_peer(
    peers: &mut Vec<PendingLanPeer>,
    key_hex: &str,
    now: i64,
) -> Result<(), EnrolmentError> {
    let key = normalise_key(key_hex)?;
    let Some(position) = peers.iter().position(|peer| peer.key == key) else {
        prune_expired_pending(peers, now);
        return Err(EnrolmentError::NotPending);
    };
    peers.remove(position);
    prune_expired_pending(peers, now);
    Ok(())
}

/// Bounded set of device keys already reported this process run.
///
/// FIFO eviction at the cap: a key evicted by newer sightings reads
/// as unseen if it returns, and persistence dedups the re-report.
pub struct FirstSeenPeerKeys {
    cap: usize,
    order: VecDeque<[u8; 32]>,
    keys: HashSet<[u8; 32]>,
}

impl FirstSeenPeerKeys {
    /// A set remembering at most `cap` keys (at least one).
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            order: VecDeque::new(),
            keys: HashSet::new(),
        }
    }

    /// Record `key`; `true` when it was not already remembered.
    pub fn observe(&mut self, key: [u8; 32]) -> bool {
        if self.keys.contains(&key) {
            return false;
        }
        while self.keys.len() >= self.cap {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.keys.remove(&oldest);
        }
        self.keys.insert(key);
        self.order.push_back(key);
        true
    }

    /// How many keys are currently remembered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether no key is remembered yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Sink for first-seen unpinned device keys: `(key_hex, peer_addr)`.
/// Invoked from the per-peer accept task after the handshake proves
/// the key; keep it cheap and non-blocking (spawn persistence).
pub type FirstSeenLanPeerCallback = Arc<dyn Fn(String, String) + Send + Sync>;

/// The accept path's enrolment seam: deduplicates sightings through
/// a capped [`FirstSeenPeerKeys`] and invokes the callback once per
/// unseen key. A panicking callback is caught — a broken enrolment
/// sink must not take the peer connection down with it.
pub struct LanPeerEnrolmentObserver {
    callback: FirstSeenLanPeerCallback,
    seen: Mutex<FirstSeenPeerKeys>,
}

impl LanPeerEnrolmentObserver {
    /// An observer reporting through `callback`, remembering
    /// [`MAX_SEEN_LAN_PEER_KEYS`] keys.
    #[must_use]
    pub fn new(callback: FirstSeenLanPeerCallback) -> Self {
        Self {
            callback,
            seen: Mutex::new(FirstSeenPeerKeys::new(MAX_SEEN_LAN_PEER_KEYS)),
        }
    }

    /// Report one handshake-proven device key. Returns `true` when
    /// the callback was invoked (first sighting this run, within the
    /// remembered window).
    pub fn observe(&self, key: &[u8; 32], peer_addr: &str) -> bool {
        let first_seen = match self.seen.lock() {
            Ok(mut seen) => seen.observe(*key),
            // A poisoned lock means an earlier observer panicked while
            // holding it; reporting again is harmless (persistence
            // dedups), losing the report is not.
            Err(_) => true,
        };
        if !first_seen {
            return false;
        }
        let callback = Arc::clone(&self.callback);
        let key_hex = hex::encode(key);
        let addr = peer_addr.to_string();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            callback(key_hex, addr);
        }))
        .is_err()
        {
            tracing::error!("LAN peer enrolment callback panicked; sighting may not be persisted");
        }
        true
    }
}

#[cfg(test)]
#[path = "enrolment_tests.rs"]
mod tests;
