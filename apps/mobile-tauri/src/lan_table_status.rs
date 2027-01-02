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
//! (`Ok(None)` from `apply_remote_table_status`) and a failed apply both
//! applied nothing; announcing them told the UI a
//! transition landed that never did — a null payload the floor-plan listener
//! ignores, paired with a `tabs:changed` that forced a pointless reload of
//! the floor plan and the open bills.

/// Whether a received transition's stamp may reach the store at all.
///
/// The stamp must parse: core's freshness rule falls back to text
/// order for an unparseable stamp, so one that sorts after the
/// stored stamp ("zzzz..." beats every RFC-3339 year) applied,
/// stored itself as `updated_at`, and beat every later legitimate
/// transition the same way, wedging the tablet floor plan on the
/// garbled frame's status (the desktop uplink arm refuses the same
/// frame). Blank and padded spellings refuse with it: no producer
/// mints a non-RFC-3339 stamp, and a stamp is never trimmed into a
/// different instant. A parseable stamp keeps core's rule whole,
/// including its stale refusal and five-minute future clamp, so
/// only parseability gates here.
pub(crate) fn table_status_stamp_may_apply(occurred_at: &str) -> bool {
    foundation::timestamp::parse_stamp(occurred_at).is_some()
}

/// Whether a received transition may reach the store at all: the
/// stamp gate above, plus the (status, sale link) pair it carries.
///
/// Core stores both halves of the pair verbatim (it judges only
/// that the status is in the floor-plan vocabulary, and freshness),
/// so an inconsistent pair wedged the row and announced it:
/// occupied with no sale is unopenable, and a free status carrying
/// a link is shown available yet held. A present-but-blank/padded/
/// control link wedged it the same way, to a sale no terminal
/// holds. The uplink producer already refuses to publish every
/// one of those shapes (`table_status_uplink`, same pair rule),
/// and core's doors never mint them (occupied is reached only
/// through assign, which links the sale), so no legitimate frame
/// carries one. An unknown status refuses whole here too, before
/// the store, rather than reaching core as an apply failure. The
/// consistent pairs -- occupied with its sale, each free status
/// without one -- still apply, like the lease arms held-cart gate.
pub(crate) fn table_status_may_apply(
    status: &str,
    active_sale_id: Option<&str>,
    occurred_at: &str,
) -> bool {
    table_status_stamp_may_apply(occurred_at)
        && kasirmu_core::TableStatus::from_str(status).is_some()
        && (status == "occupied") == active_sale_id.is_some()
        && foundation::identity::validate_optional_identity_exact("active_sale_id", active_sale_id)
            .is_ok()
}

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
