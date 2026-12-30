//! Discovery-snapshot announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a discovery snapshot may be announced to the UI
//! lived where no test could reach it. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_table_status`).
//!
//! The rule mirrors the CRDT, table-lease, and table-status arms: only a
//! snapshot this store actually applied (or, for the KDS queue, at least
//! attempted to ingest) is announced. The discovery arm used to emit
//! unconditionally whenever a snapshot field was present, so a missing
//! `AppState`, a failed table apply, a table snapshot that applied zero
//! rows (empty, or every row stale/unstamped), and an empty KDS queue all
//! announced a change that never landed — a `kds:orders-changed` refetch
//! of an unchanged board, and a null `tables:status-changed` payload the
//! floor-plan listener ignores.
//!
//! The lease sub-arm needs no decision here: `reconcile_discovered_leases`
//! already returns only the snapshot leases the replica accepted, and the
//! daemon announces exactly those.

/// What happened to one discovered KDS queue snapshot.
///
/// `apply_discovered_queue` reports no count: per-ticket refusals
/// (duplicated ids, impossible quantities, ingest failures) are judged
/// and logged inside `kds_ticket`. So the strongest verdict available
/// here is that ingest was attempted on a non-empty snapshot; a snapshot
/// whose tickets were all refused still announces one board refetch,
/// which reloads DB truth and is wasteful rather than wrong. Tightening
/// that needs a count out of `kds_ticket`.
pub(crate) enum DiscoveredQueueOutcome {
    /// A non-empty snapshot was handed to ingest.
    Attempted,
    /// The snapshot carried no tickets, so nothing could be ingested.
    /// Ingest never clears the local board, so an empty snapshot is not
    /// a queue-cleared signal either.
    EmptySnapshot,
    /// No `AppState` was available, so nothing could be ingested.
    NoAppState,
}

impl DiscoveredQueueOutcome {
    /// Classify one received queue snapshot before ingest.
    pub(crate) fn from_snapshot(has_app_state: bool, ticket_count: usize) -> Self {
        if !has_app_state {
            return DiscoveredQueueOutcome::NoAppState;
        }
        if ticket_count == 0 {
            return DiscoveredQueueOutcome::EmptySnapshot;
        }
        DiscoveredQueueOutcome::Attempted
    }

    /// Only an attempted ingest may be announced to the UI.
    pub(crate) fn should_announce(&self) -> bool {
        matches!(self, DiscoveredQueueOutcome::Attempted)
    }
}

/// What happened to one discovered table snapshot.
pub(crate) enum DiscoveredTablesOutcome<E> {
    /// The snapshot created or updated at least one row.
    Applied,
    /// The snapshot applied cleanly but changed nothing: it was empty,
    /// or every row was stale or unstamped against the local rows.
    NothingApplied,
    /// The apply was attempted and failed; validation rejects the whole
    /// batch before any write, so nothing was applied.
    ApplyFailed(E),
    /// No `AppState` was available, so nothing could be applied.
    NoAppState,
}

impl<E> DiscoveredTablesOutcome<E> {
    /// Classify the store's apply result. `Ok(0)` is "nothing changed",
    /// never an applied snapshot.
    pub(crate) fn from_apply_result(result: Result<usize, E>) -> Self {
        match result {
            Ok(0) => DiscoveredTablesOutcome::NothingApplied,
            Ok(_) => DiscoveredTablesOutcome::Applied,
            Err(e) => DiscoveredTablesOutcome::ApplyFailed(e),
        }
    }

    /// Only a snapshot that changed rows may be announced to the UI.
    pub(crate) fn should_announce(&self) -> bool {
        matches!(self, DiscoveredTablesOutcome::Applied)
    }
}

#[cfg(test)]
#[path = "lan_discovery_tests.rs"]
mod tests;
