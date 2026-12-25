//! Event-bus bridges from domain events to the LAN broadcast channel.
//!
//! Extracted from `lib.rs` (SC-3) as a verbatim move; no behaviour changed.
//!
//! Holds the `LanForwarderHandle` accessors that hand out
//! [`crate::SaleCompletedHandler`] / [`crate::CourseFiredHandler`], plus the
//! two `foundation::contracts::EventHandler` implementations that serialise a
//! domain event to JSON and broadcast it to every connected peer. The desktop
//! shell builds both at startup and registers them on its event bus.

use super::*;

// ── Event bus handlers ───────────────────────────────────────────────

/// Handlers that bridge domain events to the LAN broadcast channel.
impl LanForwarderHandle {
    /// Create an `EventHandler<SaleCompleted>` that serialises the
    /// event to JSON and broadcasts it to all connected LAN peers.
    pub fn sale_completed_handler(&self) -> SaleCompletedHandler {
        SaleCompletedHandler {
            tx: self.tx.clone(),
        }
    }

    /// Create an `EventHandler<CourseFired>` that serialises the
    /// event to JSON and broadcasts it to all connected LAN peers.
    pub fn course_fired_handler(&self) -> CourseFiredHandler {
        CourseFiredHandler {
            tx: self.tx.clone(),
        }
    }

    /// Create an `EventHandler<KdsSyncEvent>` that serialises the
    /// tagged multi-terminal KDS sync event to JSON and broadcasts it
    /// to connected LAN peers, subject to per-peer station filtering
    /// (see [`should_deliver`] and the `kds_sync` module docs).
    //
    // INTEGRATION(kasirmu-lan kds-sync): desktop-client registers this next
    // to the existing two in apps/desktop-tauri/src/lib.rs `setup`:
    //     bus.subscribe("kds.sync", Box::new(handle.kds_sync_handler()));
    // Commands in apps/desktop-tauri/src/commands/kds.rs then publish
    // the four `kds.*` transitions as `KdsSyncEvent` values (placed /
    // bumped / ready / recalled) on the kernel event bus. Not edited
    // here: apps/desktop-tauri/** is owned by the live
    // registration-gate session.
    pub fn kds_sync_handler(&self) -> KdsSyncHandler {
        KdsSyncHandler {
            tx: self.tx.clone(),
        }
    }

    /// Create an `EventHandler<TableSyncEvent>` that serialises the
    /// table state transition event to JSON and broadcasts it to connected
    /// LAN peers.
    pub fn table_sync_handler(&self) -> TableSyncHandler {
        TableSyncHandler {
            tx: self.tx.clone(),
        }
    }

    /// Create an `EventHandler<CrdtSyncEvent>` that serialises the
    /// CRDT mutation delta event to JSON and broadcasts it to connected
    /// LAN peers.
    pub fn crdt_sync_handler(&self) -> CrdtSyncHandler {
        CrdtSyncHandler {
            tx: self.tx.clone(),
        }
    }

    /// Broadcast a JSON line to all connected LAN peers.
    pub fn broadcast(&self, event_json: String) {
        let _ = self.tx.send(event_json);
    }
}

// ── SaleCompletedHandler ─────────────────────────────────────────────

/// Forwards `sale.completed` events to LAN peers as JSON.
pub struct SaleCompletedHandler {
    /// Broadcast channel to every connected peer (crate-internal: the
    /// split move into this module narrowed a field that was previously
    /// visible crate-wide from the root).
    pub(crate) tx: broadcast::Sender<String>,
}

impl EventHandler<SaleCompleted> for SaleCompletedHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::PluginBridge
    }

    fn handle(&self, event: &SaleCompleted) -> ModuleResult {
        let json = serde_json::to_string(event)
            .map_err(|e| anyhow::anyhow!("serialising SaleCompleted: {e}"))?;
        let _ = self.tx.send(json);
        Ok(())
    }
}

// ── CourseFiredHandler ───────────────────────────────────────────────

/// Forwards `order.course_fired` events to LAN peers as JSON.
pub struct CourseFiredHandler {
    /// Broadcast channel to every connected peer (crate-internal, as above).
    pub(crate) tx: broadcast::Sender<String>,
}

impl EventHandler<CourseFired> for CourseFiredHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::PluginBridge
    }

    fn handle(&self, event: &CourseFired) -> ModuleResult {
        let json = serde_json::to_string(event)
            .map_err(|e| anyhow::anyhow!("serialising CourseFired: {e}"))?;
        let _ = self.tx.send(json);
        Ok(())
    }
}

#[cfg(test)]
#[path = "handlers_tests.rs"]
mod tests;
