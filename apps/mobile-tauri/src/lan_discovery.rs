//! Discovery-snapshot announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a discovery snapshot may be announced to the UI
//! lived where no test could reach it. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_table_status`).
//!
//! The rule mirrors the CRDT, table-lease, and table-status arms: only a
//! snapshot this store actually applied (or, for the KDS queue, at least
//! plausibly attempted to ingest) is announced. The discovery arm used to
//! emit unconditionally whenever a snapshot field was present, so a failed
//! table apply, a table snapshot that applied zero rows (empty, or every
//! row stale/unstamped), an empty KDS queue, and a queue snapshot whose
//! every ticket ingest would refuse (garbled carried identities, a
//! duplicated ticket or line id, impossible quantities) all announced a
//! change that never landed — a `kds:orders-changed` refetch of an
//! unchanged board, and a null `tables:status-changed` payload the
//! floor-plan listener ignores.
//!
//! The lease sub-arm needs no decision here: `reconcile_discovered_leases`
//! already returns only the snapshot leases the replica accepted, and the
//! daemon announces exactly those.

/// What happened to one discovered KDS queue snapshot.
///
/// `apply_discovered_queue` reports no count: per-ticket refusals are
/// judged and logged inside `kds_ticket`, and ingest itself refuses a
/// ticket whole when an identity it exact-matches is blank, padded, or
/// control-bearing. So the strongest verdict available here is
/// plausibility, judged ticket by ticket against those same refusals:
/// a snapshot with at least one ticket that could land announces, and
/// one whose tickets would all be refused announces nothing. A ticket
/// refused only for a board-resident line or a store failure still
/// announces one refetch, which reloads DB truth and is wasteful
/// rather than wrong; tightening that needs a verdict out of ingest.
pub(crate) enum DiscoveredQueueOutcome {
    /// A non-empty snapshot was handed to ingest.
    Attempted,
    /// The snapshot carried no tickets, so nothing could be ingested.
    /// Ingest never clears the local board, so an empty snapshot is not
    /// a queue-cleared signal either.
    EmptySnapshot,
    /// No `AppState` was available, so nothing could be ingested.
    NoAppState,
    /// A non-empty snapshot whose every ticket would be refused
    /// before or at ingest, so nothing could land. The allow is
    /// until the daemon passes tickets instead of a count.
    #[allow(dead_code)]
    AllRefused,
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

    /// Classify one received queue snapshot by its tickets, mirroring
    /// the refusals `apply_discovered_queue` and ingest apply: a
    /// duplicated ticket id or a line id carried by two tickets
    /// refuses every carrier, `discovered_ticket_plausible` refuses
    /// impossible quantities/statuses/positions, and ingest refuses
    /// blank, padded, or control-bearing order, sale, store, target,
    /// station, line, and sku identities whole. One ticket that could
    /// land makes the snapshot attempted; none makes it all-refused.
    /// Absent store/target and no stations stay legitimate, as ingest
    /// treats them, and a header-only legacy ticket stays plausible.
    /// Apply still runs either way — plausibility gates the
    /// announcement, never the ingest.
    ///
    /// The allow is until the daemon in `setup_lan` passes the
    /// snapshot's tickets here instead of their count to
    /// `from_snapshot`; that wiring is another lane's file this run.
    #[allow(dead_code)]
    pub(crate) fn from_snapshot_tickets(
        has_app_state: bool,
        tickets: &[kasirmu_lan::KdsQueueTicket],
    ) -> Self {
        if !has_app_state {
            return DiscoveredQueueOutcome::NoAppState;
        }
        if tickets.is_empty() {
            return DiscoveredQueueOutcome::EmptySnapshot;
        }
        // The duplicate verdicts `apply_discovered_queue` reaches
        // before ingest: a repeated ticket id refuses both copies,
        // and a line id carried by two tickets refuses both carriers.
        // Only lines naming their own ticket count as carried, as
        // there.
        let mut seen = std::collections::HashSet::with_capacity(tickets.len());
        let mut refused: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut line_owner: std::collections::HashMap<&str, &str> =
            std::collections::HashMap::new();
        for ticket in tickets {
            if !seen.insert(ticket.order.id.as_str()) {
                refused.insert(ticket.order.id.as_str());
            }
            for line in ticket
                .line_items
                .iter()
                .filter(|l| l.kds_order_id == ticket.order.id)
            {
                if let Some(owner) = line_owner.insert(line.id.as_str(), ticket.order.id.as_str())
                    && owner != ticket.order.id
                {
                    refused.insert(owner);
                    refused.insert(ticket.order.id.as_str());
                }
            }
        }
        let any_could_land = tickets.iter().any(|ticket| {
            !refused.contains(ticket.order.id.as_str())
                && crate::kds_ticket::discovered_ticket_plausible(&ticket.order, &ticket.line_items)
                && foundation::identity::classify_identity(&ticket.order.id).is_ok()
                && foundation::identity::classify_identity(&ticket.order.sale_id).is_ok()
                && foundation::identity::validate_optional_identity_exact(
                    "store_id",
                    ticket.order.store_id.as_deref(),
                )
                .is_ok()
                && foundation::identity::validate_optional_identity_exact(
                    "target_instance_id",
                    ticket.order.target_instance_id.as_deref(),
                )
                .is_ok()
                && ticket.stations.iter().all(|station| {
                    foundation::identity::validate_identity_exact("target_instance_id", station)
                        .is_ok()
                })
                && ticket.line_items.iter().all(|line| {
                    foundation::identity::validate_identity_exact("kds_line_id", &line.id).is_ok()
                        && foundation::identity::validate_identity_exact("sku", &line.sku).is_ok()
                })
        });
        if any_could_land {
            DiscoveredQueueOutcome::Attempted
        } else {
            DiscoveredQueueOutcome::AllRefused
        }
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
