//! KDS event announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a received KDS event may be announced to the UI
//! lived where no test could reach it. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_discovery`).
//!
//! The rule mirrors the CRDT, table-lease, table-status, and discovery
//! arms: only a KDS event this store actually applied (or, for the
//! placed arm whose per-event refusals are judged inside `kds_ticket`,
//! at least plausibly attempted to apply) is announced as
//! `kds:orders-changed`. The KDS arm used to emit unconditionally, so a
//! missing `AppState` — where nothing could be applied at all —, an
//! order-ready the forward-only status machine refused, a replayed bump
//! it absorbed, and a refused or stale recall all announced a board
//! change that never landed, forcing a refetch of an unchanged kitchen
//! board. The placed arm kept announcing on attempt alone, so a ticket
//! naming no order or no sale, carrying no lines, or stamped with an
//! unparseable time announced the same phantom change; it is now judged
//! for plausibility first, like the table-claim arm, and then by
//! whether the ticket actually landed: a plausible ticket refused
//! for a line resident on another ticket, or lost to a store
//! failure at ingest, changed nothing either.

/// What happened to one received KDS event.
///
/// The placed arm is judged twice: plausibility here, then the
/// landed verdict out of `apply_placed` (`with_landed`), so a
/// plausible ticket refused in there -- a line resident on another
/// ticket, an ingest failure -- announces nothing, exactly as the
/// bumped, recalled, and order-ready arms announce only an event
/// that actually applied.
pub(crate) enum KdsEventOutcome {
    /// The placed event was plausible and handed to apply, or a
    /// bumped/recalled/order-ready transition applied.
    Attempted,
    /// The placed event was implausible, or the transition did not
    /// apply: the forward-only status machine refused or absorbed a
    /// late/replayed event, the arm refused it whole, or the write
    /// failed.
    NotApplied,
}

impl KdsEventOutcome {
    /// Classify a placed event by plausibility, like the table-claim
    /// arm: it must name an order and a sale in the producer identity
    /// shape (matched verbatim downstream, so a blank or padded
    /// spelling names nothing ingest will accept), and construct
    /// into a ticket: construction is judged by its owner, not
    /// re-derived here, because `order_from_placed` refuses whole
    /// the shapes plausibility alone passed -- no lines, impossible
    /// quantities, a duplicated line id or position, a line already
    /// past pending, a non-positive display number, and
    /// unbelievable header or line stamps (a parseable far-future
    /// or pre-floor stamp is not believable) -- and apply runs that
    /// same construction, so a ticket it refuses landed nothing to
    /// announce. The identities the ticket carries are judged
    /// the same way: ingest exact-matches the optional store,
    /// each station target, and each line's id,
    /// parent ticket, and sku, and refuses the whole ticket when one
    /// is blank, padded, or control-bearing, or a line names another
    /// ticket — announcing such a ticket announced a board change
    /// that never landed. Absent store and no stations stay
    /// legitimate (legacy / broadcast), as ingest treats them.
    /// Apply still runs either way — plausibility gates the
    /// announcement, never the ingest, so a ticket this store can
    /// land is never lost to the gate.
    pub(crate) fn from_placed_plausibility(placed: &kasirmu_lan::KdsOrderPlaced) -> Self {
        let carried_identities_clean = foundation::identity::validate_optional_identity_exact(
            "store_id",
            placed.store_id.as_deref(),
        )
        .is_ok()
            && placed.stations.iter().all(|station| {
                foundation::identity::validate_identity_exact("target_instance_id", station).is_ok()
            })
            && placed.items.iter().all(|line| {
                line.kds_order_id == placed.kds_order_id
                    && foundation::identity::validate_identity_exact("kds_line_id", &line.id)
                        .is_ok()
                    && foundation::identity::validate_identity_exact("sku", &line.sku).is_ok()
            });
        let plausible = foundation::identity::classify_identity(&placed.kds_order_id).is_ok()
            && foundation::identity::classify_identity(&placed.sale_id).is_ok()
            && carried_identities_clean
            && crate::kds_ticket::order_from_placed(placed).is_some();
        if plausible {
            KdsEventOutcome::Attempted
        } else {
            KdsEventOutcome::NotApplied
        }
    }

    /// Classify a bumped/recalled event by its apply verdict:
    /// `true` moved the board, `false` was refused, absorbed as a
    /// replay, discarded as stale, or failed to write.
    pub(crate) fn from_apply_verdict(applied: bool) -> Self {
        if applied {
            KdsEventOutcome::Attempted
        } else {
            KdsEventOutcome::NotApplied
        }
    }

    /// Classify an order-ready event by its apply result: `Ok(true)`
    /// applied, `Ok(false)` is the forward-only machine refusing a
    /// late/replayed event, and `Err` is a real write failure.
    pub(crate) fn from_ready_result<E>(result: &Result<bool, E>) -> Self {
        match result {
            Ok(true) => KdsEventOutcome::Attempted,
            Ok(false) | Err(_) => KdsEventOutcome::NotApplied,
        }
    }

    /// Fold in the placed arm's landed verdict: a plausible ticket
    /// that did not land (refused for a board-resident line, or an
    /// ingest failure) changed nothing, so the attempt alone must
    /// not announce it. An implausible ticket stays not-applied
    /// either way; plausibility gates first, as before.
    pub(crate) fn with_landed(self, landed: bool) -> Self {
        match (self, landed) {
            (KdsEventOutcome::Attempted, false) => KdsEventOutcome::NotApplied,
            (outcome, _) => outcome,
        }
    }

    /// Only an attempted/applied event may be announced to the UI.
    pub(crate) fn should_announce(&self) -> bool {
        matches!(self, KdsEventOutcome::Attempted)
    }
}

#[cfg(test)]
#[path = "lan_kds_tests.rs"]
mod tests;
