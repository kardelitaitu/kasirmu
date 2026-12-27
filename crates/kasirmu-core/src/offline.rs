//! Offline queue domain type — queued transactions for later sync.
//!
//! The vocabulary lives in `foundation::sync_wire` (ADR-80 extraction);
//! re-exported here so `kasirmu_core::offline::…` call sites are unchanged.

pub use foundation::sync_wire::{
    DEFAULT_MAX_OUTBOX_BATCH_ITEMS, OfflineQueueItem, OfflineQueueStatus, SYNC_ENVELOPE_VERSION,
    SyncPriority, compare_for_push, order_for_push,
};
