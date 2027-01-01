//! Classification of the shared KDS queue snapshot cache for the
//! scoped refresh in `commands::kds`.
//!
//! The cache is written by two producers: the setup_lan rebuild
//! (every active ticket in every open store, no instance filter)
//! and the scoped refresh (one session's store and instance). The
//! scan here is the seam between them: it decides which cached
//! tickets the refresh may reuse, which are foreign and must be
//! carried over untouched, and which are ambiguous or implausible
//! misses to re-read live.

/// A read guard on the cached KDS queue snapshot, recovering a
/// poisoned guard: mapping a poisoned read to an empty snapshot
/// serves a peer a queue it cannot tell from a genuinely empty
/// one, and skipping the cache scan in the scoped refresh evicts
/// foreign tickets it cannot see. The snapshot is replaced whole
/// under the write guard, so a panic there cannot leave a ticket
/// half-written.
fn kds_queue_snapshot_guard(
    cache: &std::sync::RwLock<crate::lan_server::KdsQueueSnapshot>,
) -> std::sync::RwLockReadGuard<'_, crate::lan_server::KdsQueueSnapshot> {
    match cache.read() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!(
                "kds-sync queue cache lock poisoned; recovering guard to serve snapshot"
            );
            poisoned.into_inner()
        }
    }
}

/// Reusable cached tickets by order id: line items and station routing.
pub(crate) type ReusableKdsTickets =
    std::collections::HashMap<String, (Vec<kasirmu_core::KdsLineItem>, Vec<String>)>;

/// Classify the cached snapshot for a scoped refresh: tickets this
/// session may reuse line items/routing from, and foreign tickets
/// (another instance's target, another store's row) to carry over
/// untouched. The snapshot is shared with the setup_lan rebuild,
/// which appends tickets across every open store, so the same
/// ticket id can appear twice, a cached ticket can carry one line
/// id twice, and a line can sit on a ticket it does not belong to
/// -- every such shape, and any implausible cached ticket, is a
/// miss the caller re-reads live, never a reuse. A foreign ticket
/// whose id the live queue also carries is ambiguous and drops.
/// An unresolvable session preserves and reuses nothing: without
/// one, own and foreign tickets are indistinguishable, so no
/// cached ticket may lend its lines to a live order either. The
/// read guard is taken and dropped inside this call, recovering
/// from poison, so it never spans the caller's awaits or its write swap.
pub(crate) fn scan_cached_kds_snapshot(
    cache: &std::sync::RwLock<crate::lan_server::KdsQueueSnapshot>,
    session: Option<&kasirmu_core::session::SessionContext>,
    live_orders: &[kasirmu_core::KdsOrder],
) -> (ReusableKdsTickets, Vec<crate::lan_server::KdsQueueTicket>) {
    if session.is_none() {
        return (std::collections::HashMap::new(), Vec::new());
    }
    let guard = kds_queue_snapshot_guard(cache);
    let mut reusable = std::collections::HashMap::new();
    let mut foreign: Vec<crate::lan_server::KdsQueueTicket> = Vec::new();
    let (mut ambiguous, mut owners, mut seen) = (
        std::collections::HashSet::new(),
        std::collections::HashMap::new(),
        std::collections::HashSet::new(),
    );
    for ticket in &guard.tickets {
        let oid = ticket.order.id.as_str();
        // Every id is recorded, foreign included: a foreign ticket
        // is carried over, not classified into `reusable`, so
        // keying duplicate detection on `reusable` alone let two
        // foreign copies of one id both carry over (and let an own
        // copy after a foreign one reuse), publishing the duplicate
        // the setup_lan rebuild refuses whole. Ambiguity drops the
        // earlier foreign copy too, whichever side was seen first.
        let mut bad = ambiguous.contains(oid)
            || !seen.insert(oid)
            || !crate::setup_lan::kds_snapshot_ticket_plausible(ticket);
        for item in &ticket.line_items {
            bad |= item.kds_order_id != oid;
            if let Some(owner) = owners.insert(item.id.as_str(), oid) {
                reusable.remove(owner);
                foreign.retain(|t| t.order.id != owner);
                ambiguous.insert(owner);
                bad = true;
            }
        }
        if bad {
            reusable.remove(oid);
            foreign.retain(|t| t.order.id != oid);
            ambiguous.insert(oid);
        } else if session.is_some_and(|s| {
            matches!(&ticket.order.target_instance_id, Some(t) if t != &s.instance_id)
                || matches!(&ticket.order.store_id, Some(st) if st != &s.store_id)
        }) {
            // Foreign tickets are never a reuse source for this
            // session's orders: a same-id foreign ticket would lend
            // another store's lines.
            foreign.extend((!live_orders.iter().any(|o| o.id == oid)).then(|| ticket.clone()));
        } else {
            let rows = (ticket.line_items.clone(), ticket.stations.clone());
            reusable.insert(ticket.order.id.clone(), rows);
        }
    }
    (reusable, foreign)
}

#[cfg(test)]
#[path = "kds_cache_tests.rs"]
mod tests;
