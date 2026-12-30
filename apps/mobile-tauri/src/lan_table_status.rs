//! Table-status announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a received table-status transition may be
//! announced to the UI lived where no test could reach it. It now lives here,
//! and the daemon in `setup_lan` reads it (same extraction as `lan_crdt`).
//!
//! The rule mirrors the CRDT and table-lease arms: only a transition this
//! store actually APPLIED is announced as `tables:status-changed` (with the
//! applied row as payload) plus `tabs:changed`. An unknown or stale table
//! (`Ok(None)` from `apply_remote_table_status`), a failed apply, and a
//! missing `AppState` all applied nothing; announcing them told the UI a
//! transition landed that never did — a null payload the floor-plan listener
//! ignores, paired with a `tabs:changed` that forced a pointless reload of
//! the floor plan and the open bills.

/// What happened to one received table-status transition.
pub(crate) enum TableStatusOutcome<T, E> {
    /// The transition was newer than the local row and applied; carries the
    /// row as stored, which is the announcement payload.
    Applied(T),
    /// Nothing to apply: the table is unknown here (creation travels with
    /// discovery) or the transition was stale/replayed.
    NotApplied,
    /// The apply was attempted and failed.
    ApplyFailed(E),
    /// No `AppState` was available, so nothing could be applied.
    NoAppState,
}

impl<T, E> TableStatusOutcome<T, E> {
    /// Classify the store's apply result. `Ok(None)` is "nothing to apply",
    /// never an applied transition.
    pub(crate) fn from_apply_result(result: Result<Option<T>, E>) -> Self {
        match result {
            Ok(Some(table)) => TableStatusOutcome::Applied(table),
            Ok(None) => TableStatusOutcome::NotApplied,
            Err(e) => TableStatusOutcome::ApplyFailed(e),
        }
    }

    /// Only an applied transition may be announced to the UI.
    pub(crate) fn should_announce(&self) -> bool {
        matches!(self, TableStatusOutcome::Applied(_))
    }

    /// The announcement payload: the applied row, and only that.
    pub(crate) fn into_announcement(self) -> Option<T> {
        match self {
            TableStatusOutcome::Applied(table) => Some(table),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "lan_table_status_tests.rs"]
mod tests;
