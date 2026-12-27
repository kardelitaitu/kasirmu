//! LAN peer pin enrolment command bodies — the operator doors over
//! the pending list the desktop's LAN accept path records.
//!
//! A device whose static key is not pinned is reported on first
//! sighting into `lan_server.noise_v2.pending_peers` (see
//! `kasirmu_lan::enrolment`). These doors let an operator with
//! `settings:edit` list those entries, approve one into
//! `lan_server.noise_v2.pinned_peers`, or reject it. Entries expire
//! 7 days after first sighting and are pruned on every read/write;
//! approving after expiry is refused.
//!
//! The settings live in the GLOBAL database: that is where the
//! desktop LAN setup reads the pin list at startup, so these doors
//! read/write the same rows or they would approve into a list nobody
//! loads. A newly approved pin takes effect on the next desktop
//! start — the running forwarder holds its pin list immutably — and
//! approving the FIRST pin closes enrolment for every other device
//! at that restart, which the UI must say out loud.
//!
//! Decisions are structured-logged with the acting user AND written
//! as catalogued `lan.peer.*` security events (Wave 7), so an
//! approval that installs a trusted terminal is on the same
//! tamper-evident trail as a staff creation.

use serde::{Deserialize, Serialize};

use kasirmu_lan::enrolment::{
    ApproveOutcome, EnrolmentError, PENDING_PEERS_SETTING, PendingLanPeer, approve_pending_peer,
    parse_pending_peers, prune_expired_pending, reject_pending_peer, serialize_pending_peers,
};

use kasirmu_core::db::Store;
use kasirmu_core::db::audit_security::{
    SECURITY_ACTION_LAN_PEER_APPROVED, SECURITY_ACTION_LAN_PEER_REJECTED, SecurityEvent,
};

use crate::auth::record_security_event;
use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// One pending LAN peer awaiting an operator decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct PendingLanPeerDto {
    /// Device static public key, lowercase hex.
    pub key: String,
    /// Unix seconds of the first sighting; expiry runs from here.
    pub first_seen: i64,
    /// Unix seconds of the most recent recorded sighting.
    pub last_seen: i64,
    /// Peer socket address at the most recent recorded sighting.
    pub addr: String,
}

impl From<PendingLanPeer> for PendingLanPeerDto {
    fn from(peer: PendingLanPeer) -> Self {
        Self {
            key: peer.key,
            first_seen: peer.first_seen,
            last_seen: peer.last_seen,
            addr: peer.addr,
        }
    }
}

/// Arguments for approve/reject: the pending device key.
#[derive(Debug, Deserialize, specta::Type)]
pub struct LanPeerKeyArgs {
    /// Device static public key, hex.
    pub key: String,
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Load (pending, pinned-hex) from the global settings. A malformed
/// value on either side refuses the door: approving against a list
/// we cannot parse could pin less (or more) than the operator sees,
/// and overwriting it would destroy the evidence.
fn load_state(
    db: &rusqlite::Connection,
) -> Result<(Vec<PendingLanPeer>, Vec<String>), BridgeError> {
    let pending_raw = kasirmu_core::Settings::get(db, PENDING_PEERS_SETTING)?;
    let pending = parse_pending_peers(pending_raw.as_deref()).map_err(|e| {
        BridgeError::Invalid(format!(
            "{e}; fix or clear {PENDING_PEERS_SETTING} before managing LAN peers"
        ))
    })?;
    let pinned_setting = kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING;
    let pinned_raw = kasirmu_core::Settings::get(db, pinned_setting)?;
    let pinned = kasirmu_lan::PskV2Config::parse_pinned_peers(pinned_raw.as_deref())
        .map_err(|e| {
            BridgeError::Invalid(format!(
                "{e}; fix or clear {pinned_setting} before managing LAN peers"
            ))
        })?
        .iter()
        .map(hex::encode)
        .collect();
    Ok((pending, pinned))
}

/// Serialise the pin list for its settings row, mapping a serialiser
/// fault to the one `Internal` shape the approve door returns.
fn serialize_pinned_peers(pinned: &[String]) -> Result<String, BridgeError> {
    serialize_pinned_peers_with(pinned, serde_json::to_string)
}

/// [`serialize_pinned_peers`] with the serialiser supplied, so the
/// fault arm is reachable from a test: serialising a list of hex
/// strings cannot fail in production, and an untested mapping is how
/// a fault quietly becomes a different wire error than the door
/// documents. The seam is private and takes no key material beyond
/// the already-validated pin list the door itself built.
fn serialize_pinned_peers_with<E: std::fmt::Display>(
    pinned: &[String],
    serialize: impl Fn(&[String]) -> Result<String, E>,
) -> Result<String, BridgeError> {
    serialize(pinned).map_err(|e| BridgeError::Internal(format!("serialising pin list: {e}")))
}

fn persist_pending(
    db: &rusqlite::Connection,
    pending: &[PendingLanPeer],
) -> Result<(), BridgeError> {
    kasirmu_core::Settings::set(db, PENDING_PEERS_SETTING, &serialize_pending_peers(pending))?;
    Ok(())
}

/// Remaining pending entries as DTOs, oldest first sighting first so
/// the entry closest to expiry is judged first.
fn to_dtos(mut pending: Vec<PendingLanPeer>) -> Vec<PendingLanPeerDto> {
    pending.sort_by_key(|peer| peer.first_seen);
    pending.into_iter().map(PendingLanPeerDto::from).collect()
}

fn enrolment_refusal(error: EnrolmentError) -> BridgeError {
    BridgeError::Invalid(error.to_string())
}

/// The spelling the audit trail and logs name a peer by. Enrolment
/// accepts a padded uppercase key and pins the canonical lowercase
/// form, so the recorded target must be that same canonical form or
/// an operator searching the trail by the pinned key misses the
/// decision that installed it.
fn canonical_peer_key(key: &str) -> String {
    key.trim().to_lowercase()
}

/// List LAN peers pending pin approval.
///
/// Prunes expired entries (and any row whose key is already pinned)
/// and persists the pruned list, so what the operator sees is what
/// is stored.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for a dead token,
/// [`BridgeError::PermissionDenied`] without `settings:edit`, and
/// [`BridgeError::Invalid`] for a malformed pending/pinned setting.
pub async fn list_pending_lan_peers_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<PendingLanPeerDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let db = ctx.lock_global().await;
    let (mut pending, pinned) = load_state(&db)?;
    let before = pending.len();
    prune_expired_pending(&mut pending, now_secs());
    pending.retain(|peer| !pinned.contains(&peer.key));
    if pending.len() != before {
        persist_pending(&db, &pending)?;
    }
    Ok(to_dtos(pending))
}

/// Approve one pending LAN peer into the pin list.
///
/// The move persists pending+ pinned in one batch. The pin takes
/// effect on the next desktop start (see the module doc).
///
/// # Errors
///
/// As [`list_pending_lan_peers_scoped`], plus
/// [`BridgeError::Invalid`] when the key is not pending or its
/// enrolment window has expired (the expired entry is pruned and
/// that pruning persisted before refusing).
pub async fn approve_lan_peer_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: LanPeerKeyArgs,
) -> Result<Vec<PendingLanPeerDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let db = ctx.lock_global().await;
    let (mut pending, mut pinned) = load_state(&db)?;
    match approve_pending_peer(&mut pending, &mut pinned, &args.key, now_secs()) {
        Ok(outcome) => {
            let pinned_json = serialize_pinned_peers(&pinned)?;
            kasirmu_core::Settings::set_batch(
                &db,
                &[
                    (
                        PENDING_PEERS_SETTING.to_string(),
                        serialize_pending_peers(&pending),
                    ),
                    (
                        kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING.to_string(),
                        pinned_json,
                    ),
                ],
            )?;
            if outcome != ApproveOutcome::AlreadyPinned {
                record_security_event(
                    &Store::new(&db),
                    &SecurityEvent::lan_peer(
                        &session.user_id,
                        SECURITY_ACTION_LAN_PEER_APPROVED,
                        "success",
                        canonical_peer_key(&args.key),
                        None::<String>,
                    ),
                    ctx.debug_upgrade,
                );
            }
            tracing::info!(
                actor = %session.user_id,
                peer_key = %canonical_peer_key(&args.key),
                already_pinned = outcome == ApproveOutcome::AlreadyPinned,
                "LAN peer pin approved; takes effect on next desktop start"
            );
            Ok(to_dtos(pending))
        }
        Err(error) => {
            // Prune expired rows before persisting: some refusals
            // (a full pin list, a malformed key) return before the
            // enrolment helper prunes, and the contract is that
            // expired entries are pruned on every read/write.
            prune_expired_pending(&mut pending, now_secs());
            let _ = persist_pending(&db, &pending);
            tracing::warn!(
                actor = %session.user_id,
                peer_key = %canonical_peer_key(&args.key),
                error = %error,
                "LAN peer pin approval refused"
            );
            Err(enrolment_refusal(error))
        }
    }
}

/// Reject one pending LAN peer: drop its entry. The device is not
/// blocked — if it reconnects it enrols again and is judged again —
/// but nothing it did before the rejection carries over.
///
/// # Errors
///
/// As [`list_pending_lan_peers_scoped`], plus
/// [`BridgeError::Invalid`] when the key is not pending.
pub async fn reject_lan_peer_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: LanPeerKeyArgs,
) -> Result<Vec<PendingLanPeerDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let db = ctx.lock_global().await;
    let (mut pending, _pinned) = load_state(&db)?;
    match reject_pending_peer(&mut pending, &args.key, now_secs()) {
        Ok(()) => {
            persist_pending(&db, &pending)?;
            record_security_event(
                &Store::new(&db),
                &SecurityEvent::lan_peer(
                    &session.user_id,
                    SECURITY_ACTION_LAN_PEER_REJECTED,
                    "success",
                    canonical_peer_key(&args.key),
                    None::<String>,
                ),
                ctx.debug_upgrade,
            );
            tracing::info!(
                actor = %session.user_id,
                peer_key = %canonical_peer_key(&args.key),
                "LAN peer enrolment rejected"
            );
            Ok(to_dtos(pending))
        }
        Err(error) => {
            // As on approve: a malformed key returns before the
            // enrolment helper prunes, so prune here or the expired
            // rows survive a write the contract says prunes them.
            prune_expired_pending(&mut pending, now_secs());
            let _ = persist_pending(&db, &pending);
            Err(enrolment_refusal(error))
        }
    }
}

#[cfg(test)]
#[path = "lan_peers_tests.rs"]
mod tests;
