//! Multi-terminal CRDT and offline mutation delta sync over LAN.
//!
//! Broadcasts batches of offline queue items (`OfflineQueueItem`) across
//! LAN peer terminals so multi-terminal POS setups can replicate stock
//! adjustments, sale operations, and product updates peer-to-peer without
//! waiting for a cloud sync cycle.

use foundation::contracts::{DomainEvent, EventHandler, HandlerType, ModuleResult};
use kasirmu_core::offline::OfflineQueueItem;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

/// Fast-path prefix identifying a CRDT sync event line.
pub const CRDT_EVENT_TAG_PREFIX: &str = r#"{"type":"crdt."#;

/// Tag value for [`CrdtSyncEvent::DeltaBroadcast`] on the wire.
pub const EVENT_CRDT_DELTA_BROADCAST: &str = "crdt.delta_broadcast";

/// Payload for a batch of offline mutation deltas.
/// Whether a replicated delta batch belongs to a store.
///
/// The LAN apply path used to write every batch into every open store, taking the
/// batch's `tenant_id` from the wire verbatim. That is harmless on a single-store
/// install and wrong on a multi-store one: a delta for store A was applied to
/// store B, and its attacker-chosen tenant then reached B's outbox and the cloud.
///
/// Both sides are optional because neither is always known: a batch queued before
/// tenant stamping has no tenant, and a store whose settings predate the licence
/// row has none either. In those cases the batch is applied (the legacy
/// behaviour), because refusing would silently stop replication for every install
/// that has not been stamped yet. When both are known they must match.
pub fn delta_belongs_to_store(store_tenant: Option<&str>, batch_tenant: Option<&str>) -> bool {
    // An empty string is an unstamped tenant, not a tenant named "" — both
    // callers filter empties to None today, and the legacy rule must not
    // depend on every future caller remembering to.
    fn stamped<'a>(tenant: Option<&'a str>) -> Option<&'a str> {
        tenant.filter(|t| !t.is_empty())
    }
    match (stamped(store_tenant), stamped(batch_tenant)) {
        (Some(store), Some(batch)) => store == batch,
        _ => true,
    }
}

/// A batch of queued CRDT mutations broadcast to every peer on the LAN.
///
/// The receiving terminal replays `batch` through its own queue; `origin_terminal_id` and
/// `occurred_at` exist so a peer can recognise a broadcast it authored and order
/// concurrent batches, not for storage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrdtDeltaBroadcast {
    /// The batch of queued mutations to replicate across peers.
    pub batch: Vec<OfflineQueueItem>,
    /// Originating terminal identifier.
    pub origin_terminal_id: String,
    /// ISO-8601 timestamp of when the batch was created/broadcast.
    pub occurred_at: String,
}

/// The typed CRDT sync event broadcast on the LAN channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum CrdtSyncEvent {
    /// Batch of offline mutations broadcast to peer terminals.
    #[serde(rename = "crdt.delta_broadcast")]
    DeltaBroadcast(CrdtDeltaBroadcast),
}

impl CrdtSyncEvent {
    /// Wire tag of this event.
    #[must_use]
    pub fn tag(&self) -> &'static str {
        match self {
            Self::DeltaBroadcast(_) => EVENT_CRDT_DELTA_BROADCAST,
        }
    }
}

impl DomainEvent for CrdtSyncEvent {
    fn event_name(&self) -> &'static str {
        "crdt.sync"
    }
}

/// Forwards [`CrdtSyncEvent`]s to LAN peers as tagged JSON lines/frames.
pub struct CrdtSyncHandler {
    pub(crate) tx: broadcast::Sender<String>,
}

impl EventHandler<CrdtSyncEvent> for CrdtSyncHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::PluginBridge
    }

    fn handle(&self, event: &CrdtSyncEvent) -> ModuleResult {
        let json = serde_json::to_string(event)
            .map_err(|e| anyhow::anyhow!("serialising CrdtSyncEvent: {e}"))?;
        let _ = self.tx.send(json);
        Ok(())
    }
}

#[cfg(test)]
#[path = "crdt_sync_tests.rs"]
mod tests;
