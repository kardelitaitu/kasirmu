//! Discovery-snapshot announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a discovery snapshot may be announced to the UI
//! lived where no test could reach it. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_table_status`).
//!
//! The rule mirrors the CRDT, table-lease, and table-status arms: only a
//! snapshot this store actually applied (or, for the KDS queue, at least
//! plausibly attempted to ingest and landed a ticket from) is
//! announced. The discovery arm used to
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
//! already returns the snapshot leases the replica accepted plus the
//! releases for leases it no longer carries, and the daemon announces
//! exactly those.

/// What happened to one discovered KDS queue snapshot.
///
/// Plausibility is judged ticket by ticket here, mirroring the
/// refusals `apply_discovered_queue` and ingest apply, and then the
/// landed count out of `apply_discovered_queue` is folded in
/// (`with_landed_count`): a snapshot with at least one ticket that
/// could land and did announces, and one whose tickets were all
/// refused -- implausible, duplicated, carrying a line resident on
/// another ticket, or lost to a store failure at ingest -- landed
/// nothing and announces nothing.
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
    /// before or at ingest, so nothing could land.
    AllRefused,
}

impl DiscoveredQueueOutcome {
    /// Classify one received queue snapshot by its tickets, mirroring
    /// the refusals `apply_discovered_queue` and ingest apply: a
    /// duplicated ticket id or a line id carried by two tickets
    /// refuses every carrier, `discovered_ticket_plausible` refuses
    /// impossible quantities/statuses/positions and unbelievable
    /// header or line stamps, and ingest refuses
    /// blank, padded, or control-bearing order, sale, store, target,
    /// station, line, and sku identities whole; interior whitespace
    /// is part of the spelling ingest stores, so it refuses none of
    /// them. One ticket that could
    /// land makes the snapshot attempted; none makes it all-refused.
    /// Absent store/target and no stations stay legitimate, as ingest
    /// treats them, and a header-only legacy ticket stays plausible.
    /// Apply still runs either way — plausibility gates the
    /// announcement, never the ingest.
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
                && foundation::identity::validate_identity_exact("kds_order_id", &ticket.order.id)
                    .is_ok()
                && foundation::identity::validate_identity_exact("sale_id", &ticket.order.sale_id)
                    .is_ok()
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

    /// Fold in the landed count out of `apply_discovered_queue`: an
    /// attempted snapshot that landed no ticket (every ticket
    /// refused for a board-resident line, or a store failure at
    /// ingest) changed nothing, so the attempt alone must not
    /// announce it. The empty and no-state verdicts stand either
    /// way; they land nothing by construction.
    pub(crate) fn with_landed_count(self, landed: usize) -> Self {
        match (self, landed) {
            (DiscoveredQueueOutcome::Attempted, 0) => DiscoveredQueueOutcome::AllRefused,
            (outcome, _) => outcome,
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

/// Whether one discovery-snapshot table row may reach the store.
///
/// Core's snapshot apply judges only name, capacity, geometry, and
/// status: it stores the (status, `active_sale_id`) pair verbatim
/// and, for a blank `id`, mints a fresh UUID -- so a garbled row
/// wedged the floor plan to a sale no terminal holds, an occupied
/// row with no sale wedged it occupied-yet-unopenable, a free
/// status carrying a link wedged it free-yet-owned, and every
/// reconnect snapshot carrying a blank id created another phantom
/// table. The live table-status arm already refuses the garbled
/// sale link and the inconsistent pair whole
/// (`table_status_may_apply`, same pair rule), and core's doors
/// never mint either shape; the snapshot is the same wire from
/// the same peer, so its rows are judged the same way here, before
/// the store. The consistent pairs -- occupied with its sale,
/// each free status without one -- stay legitimate.
///
/// The stamps are judged the same way the desktop producer judges
/// them before publishing (`table_discovery_plausible`): core stores
/// a present `updated_at` verbatim as the row's freshness and falls
/// back to text order when it does not parse, so a garbled stamp
/// sorting after every RFC-3339 year ("zzzz..."), or a far-future
/// one, applied and then beat every legitimate later edit and
/// status transition, freezing the floor plan on that frame's
/// status and sale link. Blank stamps stay the legacy spelling of
/// absent, which core treats as create-only.
///
/// The fields core does judge are judged here too, for the opposite
/// reason: core validates name, capacity, geometry, and status for
/// the whole batch before any write, so one row failing those
/// checks rejected every clean row beside it -- and the same
/// poisoned row rides every reconnect snapshot, so the floor plan
/// never landed at all. Mirroring core's bounds per row refuses
/// only the bad row; core-accepted boundary values (capacity 0,
/// geometry at 0/100, the 2% minimum size) stay legitimate.
///
/// The soft-delete flag is judged too: the desktop producer
/// publishes only active tables (`list_tables` filters
/// `active = 1`) and the snapshot apply is monotonic -- it never
/// deletes -- so an `active = false` row has no legitimate
/// producer. Core stores the flag verbatim, so a forged or
/// garbled inactive row with a newer stamp soft-deleted a live
/// (even occupied) table off the floor plan, an unknown inactive
/// row squatted its id against a later unstamped create, and an
/// inactive twin incriminated its clean copy under the duplicate
/// verdict below. A deleted table simply stops riding the
/// snapshot, as the producer already has it.
pub(crate) fn discovered_table_may_apply(table: &kasirmu_core::Table) -> bool {
    table.active
        && !table.name.trim().is_empty()
        && table.capacity >= 0
        && kasirmu_core::TableStatus::from_str(&table.status).is_some()
        && (table.status == "occupied") == table.active_sale_id.is_some()
        && [table.pos_x, table.pos_y, table.width, table.height]
            .iter()
            .all(|value| value.is_finite() && (0.0..=100.0).contains(value))
        && table.width >= 2.0
        && table.height >= 2.0
        && foundation::identity::validate_identity_exact("table_id", &table.id).is_ok()
        && foundation::identity::validate_optional_identity_exact(
            "active_sale_id",
            table.active_sale_id.as_deref(),
        )
        .is_ok()
        && foundation::timestamp::bounded_stamps(&[
            ("created_at", Some(table.created_at.as_str())),
            ("updated_at", Some(table.updated_at.as_str())),
        ])
        .is_ok()
}

/// The snapshot rows that may reach the store, in snapshot order.
/// Refusal is per row, like the KDS queue snapshot: one garbled
/// row must not block the rest of the floor plan from landing.
///
/// A table id carried twice among the applyable rows refuses
/// every copy, the KDS queue snapshot's duplicate verdict: the
/// snapshot is one capture of a primary-keyed table, so a repeat
/// is wire drift or a forged batch, and core -- applying rows
/// sequentially against the evolving local row -- has no sound
/// winner for it. Equal-stamp copies are first-wins, so occupied
/// with a sale link vs free would be decided by wire order
/// alone, and an unstamped first copy creates the row stamped
/// "now", after which its stamped twin loses the freshness
/// comparison. Refusing every copy keeps whatever the floor
/// plan already holds; unambiguous rows still land. A copy
/// already refused per row does not incriminate its clean twin:
/// duplication is judged among applyable rows only.
///
/// Judged believable is not enough for the stamps: core stores a
/// present `updated_at` verbatim as the row freshness, so an
/// offset or whole-second spelling would land in a shape that
/// sorts on the wrong side of the canonical UTC-millisecond
/// spelling the freshness doors compare as text (07:00+07:00 is
/// midnight UTC yet sorts after 06:00Z; `...:00Z` sorts above
/// `...:00.500Z`), and a later legitimate edit or status
/// transition could lose to this older row. The desktop producer
/// canonicalises before publishing for exactly this reason; the
/// receiver is the same wire from any peer, so believable stamps
/// land canonical here too. Blank stays blank, the legacy
/// spelling of absent.
pub(crate) fn applyable_discovered_tables(
    tables: &[kasirmu_core::Table],
) -> Vec<kasirmu_core::Table> {
    let applyable: Vec<&kasirmu_core::Table> = tables
        .iter()
        .filter(|table| discovered_table_may_apply(table))
        .collect();
    let mut seen = std::collections::HashSet::with_capacity(applyable.len());
    let mut duplicated = std::collections::HashSet::new();
    for table in &applyable {
        if !seen.insert(table.id.as_str()) {
            duplicated.insert(table.id.as_str());
        }
    }
    applyable
        .into_iter()
        .filter(|table| !duplicated.contains(table.id.as_str()))
        .map(|table| {
            let mut table = table.clone();
            for stamp in [&mut table.created_at, &mut table.updated_at] {
                if let Some(canonical) =
                    foundation::timestamp::canonical_optional_stamp(Some(stamp.as_str()))
                {
                    *stamp = canonical;
                }
            }
            table
        })
        .collect()
}

#[cfg(test)]
#[path = "lan_discovery_tests.rs"]
mod tests;
