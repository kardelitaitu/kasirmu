//! Offline queue domain type — queued transactions for later sync.
//!
//! The canonical queue vocabulary ([`OfflineQueueItem`], [`SyncPriority`],
//! [`order_for_push`], …) lives in [`crate::sync_wire`] (ADR-80 extraction);
//! this module re-exports it so `foundation::offline::…` — and, through
//! core's re-export of this module, `kasirmu_core::offline::…` — name the
//! ONE definition, never a twin type. Both branches extracted the queue
//! from `kasirmu-core` to this tier under different module names
//! (`sync_wire` / `offline`); the merge keeps `sync_wire` canonical
//! because it also carries the push/pull/auth/memo wire vocabulary, and
//! keeps this path as the compatibility surface `offline_dto` and core
//! already import through.
//!
//! [`RemoteSyncFailure`], added on the `offline` side of that extraction,
//! is defined here: it is a retained-failure record, not push/pull wire
//! vocabulary, and `foundation::offline::RemoteSyncFailure` is the path
//! its callers (core `db::offline`, `offline_dto`) already use.
//!
//! Tests for the queue vocabulary live once, in `sync_wire_tests.rs`
//! beside the canonical definition.

use serde::{Deserialize, Serialize};

pub use crate::sync_wire::{
    DEFAULT_MAX_OUTBOX_BATCH_ITEMS, OfflineQueueItem, OfflineQueueStatus, SYNC_ENVELOPE_VERSION,
    SyncPriority, compare_for_push, order_for_push,
};

/// A retained failure from applying a remote sync item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSyncFailure {
    /// Remote item identifier.
    pub item_id: String,
    /// Remote action name.
    pub action: String,
    /// Original payload retained for operator inspection.
    pub payload: String,
    /// Number of failed application attempts.
    pub attempts: i64,
    /// Most recent application error.
    pub last_error: String,
    /// Whether retry is exhausted and the item is quarantined.
    pub dead_lettered: bool,
}
