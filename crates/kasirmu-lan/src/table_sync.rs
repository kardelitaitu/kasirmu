//! Multi-terminal table and floor plan state sync.
//!
//! Broadcasts table status transitions (occupied, reserved, cleaning, available)
//! across LAN peer terminals so floor-plan screens update in real time.

use foundation::contracts::{DomainEvent, EventHandler, HandlerType, ModuleResult};
use foundation::time_verdict::{Boundary, deadline_verdict};
use kasirmu_core::Table;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use std::collections::HashMap;

/// Fast-path prefix identifying a table sync event line.
pub const TABLE_EVENT_TAG_PREFIX: &str = r#"{"type":"table."#;

/// Tag value for [`TableSyncEvent::StatusChanged`] on the wire.
pub const EVENT_TABLE_STATUS_CHANGED: &str = "table.status_changed";

/// Tag value for [`TableSyncEvent::LockAcquired`] on the wire.
pub const EVENT_TABLE_LOCK_ACQUIRED: &str = "table.lock_acquired";

/// Tag value for [`TableSyncEvent::LockReleased`] on the wire.
pub const EVENT_TABLE_LOCK_RELEASED: &str = "table.lock_released";

/// Tag value for [`TableSyncEvent::ClaimRequested`] on the wire.
pub const EVENT_TABLE_CLAIM_REQUESTED: &str = "table.claim_requested";

/// Default lease TTL for table locking (5 minutes in ms).
pub const DEFAULT_TABLE_LEASE_TTL_MS: u64 = 300_000;

/// Ceiling on a lease TTL carried by a LAN peer (10 minutes in ms).
///
/// `lease_ttl_ms` is WIRE-supplied and was used as-is, so a peer could send
/// `u64::MAX`: `now.saturating_add(u64::MAX)` is `u64::MAX`, `prune_expired` never
/// removes it, and `try_acquire` then refuses every other terminal on that table
/// forever — a permanent phantom lock, re-broadcast to every terminal and served in
/// discovery. A real lease is HEARTBEAT-renewed, so nothing legitimate needs to exceed
/// twice the default duration; a peer asking for longer is describing a lock it cannot
/// keep alive, and clamping keeps the table reclaimable.
pub const MAX_REMOTE_LEASE_TTL_MS: u64 = 600_000;

/// Payload for a table status transition event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableStatusChanged {
    /// The affected table with full position and occupancy state.
    pub table: Table,
    /// ISO-8601 timestamp of the transition.
    pub occurred_at: String,
}

/// Payload when a terminal acquires an optimistic lock/lease on a table or held cart.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableLockAcquired {
    /// ID of the table being locked.
    pub table_id: String,
    /// Terminal holding the lease.
    pub terminal_id: String,
    /// Human-readable terminal name/label (e.g. "Tablet Waiter 1").
    #[serde(default)]
    pub terminal_label: Option<String>,
    /// Optional held cart / active bill ID associated with this lease.
    #[serde(default)]
    pub held_cart_id: Option<String>,
    /// Lease duration in milliseconds (default: 300_000 = 5 minutes).
    #[serde(default = "default_lease_ttl")]
    pub lease_ttl_ms: u64,
    /// ISO-8601 acquisition timestamp.
    pub acquired_at: String,
}

fn default_lease_ttl() -> u64 {
    DEFAULT_TABLE_LEASE_TTL_MS
}

/// Payload when a terminal explicitly releases its lease on a table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableLockReleased {
    /// ID of the table being unlocked.
    pub table_id: String,
    /// Terminal releasing the lease.
    pub terminal_id: String,
    /// ISO-8601 release timestamp.
    pub released_at: String,
}

/// Payload when another terminal requests handover/claim of a locked table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableClaimRequested {
    /// ID of the table requested.
    pub table_id: String,
    /// Terminal requesting the lease handover.
    pub requester_terminal_id: String,
    /// ISO-8601 timestamp.
    pub requested_at: String,
}

/// Represents an active distributed lease on a table with expiration tracking.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableLease {
    /// Target table identifier.
    pub table_id: String,
    /// Terminal holding the lease.
    pub terminal_id: String,
    /// Optional human-readable terminal label for UI display.
    #[serde(default)]
    pub terminal_label: Option<String>,
    /// Optional held cart identifier locked to this table.
    #[serde(default)]
    pub held_cart_id: Option<String>,
    /// Duration of lease in milliseconds.
    pub lease_ttl_ms: u64,
    /// ISO-8601 acquisition timestamp.
    pub acquired_at: String,
    /// Epoch timestamp in milliseconds when this lease expires.
    pub expires_at_epoch_ms: u64,
}

/// Thread-safe in-memory tracker for active distributed table leases.
#[derive(Debug, Default, Clone)]
pub struct TableLeaseTracker {
    leases: HashMap<String, TableLease>,
}

/// True when both stamps parse as RFC 3339 and `earlier` names the
/// strictly earlier instant. Stamps are ordered as instants, never as
/// text: an offset spelling (`09:30+07:00` = 02:30Z) sorts after a
/// later UTC stamp lexically. An unparseable stamp on either side
/// proves no ordering, so it answers false and the caller keeps its
/// pre-existing behaviour rather than wedging a lease behind a stamp
/// no producer in this system mints.
fn stamp_is_before(earlier: &str, later: &str) -> bool {
    match (
        foundation::timestamp::parse_stamp(earlier),
        foundation::timestamp::parse_stamp(later),
    ) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

/// Clock-skew tolerance applied to a RELEASE stamp.
///
/// A release names the instant the operator let go; the lease it clears
/// names the instant it was taken. Release stamps are emitted at
/// millisecond precision (SecondsFormat::Millis) while acquisition
/// stamps keep nanoseconds, so a release that happens in the same
/// millisecond as its acquisition parses as *earlier* by up to 999 us
/// and used to be refused as a replayed stale release -- leaving a
/// phantom conflict on the table until the TTL expired. Measured
/// 2026-12-30: 8 failures in 30 runs of the desktop case
/// both_lease_doors_recover_a_poisoned_tracker_lock, always on the
/// "release must clear the tracker" assertion.
///
/// Two seconds absorbs truncation and modest clock jitter while staying
/// far below the seconds-to-minutes gap a replayed release carries, so
/// the replay guard keeps its teeth.
const RELEASE_STAMP_SKEW_MS: i64 = 2_000;

/// True when a release stamp predates the lease it would clear by more
/// than RELEASE_STAMP_SKEW_MS. Unparseable stamps answer false, the same
/// fail-open ordering rule stamp_is_before follows.
fn release_predates_lease(released_at: &str, acquired_at: &str) -> bool {
    match (
        foundation::timestamp::parse_stamp(released_at),
        foundation::timestamp::parse_stamp(acquired_at),
    ) {
        (Some(released), Some(acquired)) => {
            released.timestamp_millis() + RELEASE_STAMP_SKEW_MS < acquired.timestamp_millis()
        }
        _ => false,
    }
}

impl TableLeaseTracker {
    /// Create a new empty tracker.
    #[must_use]
    pub fn new() -> Self {
        Self {
            leases: HashMap::new(),
        }
    }

    /// Try to acquire or renew a lease on a table.
    ///
    /// If table is not locked or its lease has expired, or if locked by the
    /// same terminal, the lease is granted/renewed and returns `Ok(lease)`.
    /// If locked by another terminal and lease is still valid, returns `Err(current_lease)`.
    /// A blank/padded/control table or terminal identity is refused the
    /// same way and stores nothing: an empty `terminal_id` is the
    /// no-claim spelling on the uplink gate, so granting it would mint
    /// a shared holder any empty-claim peer could renew or release
    /// while every real terminal is refused. Interior whitespace stays
    /// legitimate (leases key by human table name, e.g. "Table 1"), so
    /// both fields use the exact-identity classification the claim
    /// doors already apply. When no live lease conflicts, the refusal
    /// `Err` carries an already-expired lease naming the request, so
    /// it can never be mistaken for an active hold.
    ///
    /// A claim from the holder stamped strictly before the live
    /// lease's `acquired_at` is a stale replay from a prior epoch
    /// (the client uplink queue survives reconnects, so a queued
    /// frame can land after the terminal re-claimed the table) and
    /// is refused with the live lease, leaving cart and expiry
    /// untouched. Both stamps come from the same terminal's clock,
    /// so ordering them needs no cross-terminal clock agreement.
    /// An equal stamp is the heartbeat-resend shape and still
    /// renews; a newer stamp replaces the lease wholesale.
    #[allow(clippy::result_large_err)] // see the comment inside
    pub fn try_acquire(
        &mut self,
        lock: TableLockAcquired,
        now_epoch_ms: u64,
    ) -> Result<TableLease, TableLease> {
        // The Err variant deliberately carries the CONFLICTING lease, so a refused
        // caller can report which terminal holds the table without a second lookup.
        // Boxing it would save 136 bytes on a path that runs once per acquisition
        // attempt and complicate every caller for no measured benefit.
        self.prune_expired(now_epoch_ms);
        if foundation::identity::validate_identity_exact("table_id", &lock.table_id).is_err()
            || foundation::identity::validate_identity_exact("terminal_id", &lock.terminal_id)
                .is_err()
        {
            tracing::warn!(
                table_id = %lock.table_id,
                terminal_id = %lock.terminal_id,
                "refusing a table lease with a blank or padded identity"
            );
            // `prune_expired` above already removed every lapsed
            // lease, so any entry still present is the live holder.
            if let Some(existing) = self.leases.get(&lock.table_id) {
                return Err(existing.clone());
            }
            return Err(TableLease {
                table_id: lock.table_id,
                terminal_id: lock.terminal_id,
                terminal_label: lock.terminal_label,
                held_cart_id: lock.held_cart_id,
                lease_ttl_ms: 0,
                acquired_at: lock.acquired_at,
                expires_at_epoch_ms: now_epoch_ms,
            });
        }
        if let Some(existing) = self.leases.get(&lock.table_id)
            && existing.terminal_id != lock.terminal_id
            && deadline_verdict(
                now_epoch_ms,
                existing.expires_at_epoch_ms,
                Boundary::Exclusive,
            )
            .is_live()
        {
            return Err(existing.clone());
        }
        if let Some(existing) = self.leases.get(&lock.table_id)
            && existing.terminal_id == lock.terminal_id
            && stamp_is_before(&lock.acquired_at, &existing.acquired_at)
        {
            tracing::warn!(
                table_id = %lock.table_id,
                terminal_id = %lock.terminal_id,
                acquired_at = %lock.acquired_at,
                current_acquired_at = %existing.acquired_at,
                "refusing a stale table lease claim replayed from a prior epoch"
            );
            return Err(existing.clone());
        }
        // LANTBL-LEASE-TTL-UNBOUNDED-01: the TTL arrives from the wire (see
        // `MAX_REMOTE_LEASE_TTL_MS`) and is clamped before it becomes an expiry. The
        // clamped value is what the lease reports, so a caller comparing
        // `lease_ttl_ms` against `expires_at - now` still agrees.
        // A zero TTL states no duration at all — the same omission a missing
        // field spells, which serde already defaults. Granting it as-is
        // returned Ok for a lease expired at the grant instant
        // (expires_at == now; readers judge Exclusive, so at the expiry
        // instant the lease is already dead), so the
        // holder believed it owned the table while peers saw it free.
        let requested_ttl_ms = if lock.lease_ttl_ms == 0 {
            DEFAULT_TABLE_LEASE_TTL_MS
        } else {
            lock.lease_ttl_ms
        };
        let lease_ttl_ms = requested_ttl_ms.min(MAX_REMOTE_LEASE_TTL_MS);
        if lease_ttl_ms != lock.lease_ttl_ms {
            tracing::warn!(
                table_id = %lock.table_id,
                requested_ms = lock.lease_ttl_ms,
                clamped_ms = lease_ttl_ms,
                "normalised a lease TTL from a LAN peer (zero defaults, over-long clamps)"
            );
        }
        let lease = TableLease {
            table_id: lock.table_id.clone(),
            terminal_id: lock.terminal_id,
            terminal_label: lock.terminal_label,
            held_cart_id: lock.held_cart_id,
            lease_ttl_ms,
            acquired_at: lock.acquired_at,
            expires_at_epoch_ms: now_epoch_ms.saturating_add(lease_ttl_ms),
        };
        self.leases.insert(lock.table_id, lease.clone());
        Ok(lease)
    }

    /// Release a lease if held by the given terminal.
    ///
    /// A release stamped strictly before the live lease's
    /// `acquired_at` belongs to a prior epoch: redelivered after
    /// the holder re-claimed the table (the client uplink queue
    /// survives reconnects), it must not evict the newer lease and
    /// free the table mid-edit. Same-terminal stamps, so ordering
    /// them needs no cross-terminal clock agreement; an equal or
    /// later stamp releases as before.
    pub fn release(&mut self, release: &TableLockReleased) -> bool {
        if let Some(existing) = self.leases.get(&release.table_id)
            && existing.terminal_id == release.terminal_id
        {
            if release_predates_lease(&release.released_at, &existing.acquired_at) {
                tracing::warn!(
                    table_id = %release.table_id,
                    terminal_id = %release.terminal_id,
                    released_at = %release.released_at,
                    current_acquired_at = %existing.acquired_at,
                    "refusing a stale table lease release replayed from a prior epoch"
                );
                return false;
            }
            self.leases.remove(&release.table_id);
            return true;
        }
        false
    }

    /// Force-release a lease regardless of holder (e.g. manager override or bill settlement).
    pub fn force_release(&mut self, table_id: &str) -> Option<TableLease> {
        self.leases.remove(table_id)
    }

    /// Look up the active lease on a table if valid.
    #[must_use]
    pub fn get_lease(&self, table_id: &str, now_epoch_ms: u64) -> Option<&TableLease> {
        self.leases.get(table_id).filter(|l| {
            deadline_verdict(now_epoch_ms, l.expires_at_epoch_ms, Boundary::Exclusive).is_live()
        })
    }

    /// List all currently active (unexpired) leases.
    #[must_use]
    pub fn active_leases(&self, now_epoch_ms: u64) -> Vec<TableLease> {
        self.leases
            .values()
            .filter(|l| {
                deadline_verdict(now_epoch_ms, l.expires_at_epoch_ms, Boundary::Exclusive).is_live()
            })
            .cloned()
            .collect()
    }

    /// Prune expired leases.
    pub fn prune_expired(&mut self, now_epoch_ms: u64) {
        self.leases.retain(|_, lease| {
            deadline_verdict(now_epoch_ms, lease.expires_at_epoch_ms, Boundary::Exclusive).is_live()
        });
    }
}

/// The typed table sync event broadcast on the LAN channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum TableSyncEvent {
    /// Table status changed (occupied, cleaning, available, reserved).
    #[serde(rename = "table.status_changed")]
    StatusChanged(TableStatusChanged),
    /// Terminal acquired exclusive lease on a table/cart.
    #[serde(rename = "table.lock_acquired")]
    LockAcquired(TableLockAcquired),
    /// Terminal released lease on a table.
    #[serde(rename = "table.lock_released")]
    LockReleased(TableLockReleased),
    /// Another terminal requests handover of a locked table/cart.
    #[serde(rename = "table.claim_requested")]
    ClaimRequested(TableClaimRequested),
}

impl TableSyncEvent {
    /// Wire tag of this event.
    #[must_use]
    pub fn tag(&self) -> &'static str {
        match self {
            Self::StatusChanged(_) => EVENT_TABLE_STATUS_CHANGED,
            Self::LockAcquired(_) => EVENT_TABLE_LOCK_ACQUIRED,
            Self::LockReleased(_) => EVENT_TABLE_LOCK_RELEASED,
            Self::ClaimRequested(_) => EVENT_TABLE_CLAIM_REQUESTED,
        }
    }
}

impl DomainEvent for TableSyncEvent {
    fn event_name(&self) -> &'static str {
        "table.sync"
    }
}

/// Forwards [`TableSyncEvent`]s to LAN peers as tagged JSON lines/frames.
pub struct TableSyncHandler {
    pub(crate) tx: broadcast::Sender<String>,
}

impl EventHandler<TableSyncEvent> for TableSyncHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::PluginBridge
    }

    fn handle(&self, event: &TableSyncEvent) -> ModuleResult {
        let json = serde_json::to_string(event)
            .map_err(|e| anyhow::anyhow!("serialising TableSyncEvent: {e}"))?;
        let _ = self.tx.send(json);
        Ok(())
    }
}

#[cfg(test)]
#[path = "table_sync_tests.rs"]
mod tests;
