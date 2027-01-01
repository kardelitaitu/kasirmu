//! Replicated KDS event application for the desktop LAN shell:
//! which open stores hold the ticket a frame names, and applying
//! the frame to one store. Split from `setup_lan.rs` for the
//! file-size budget; the uplink wiring and announce verdicts stay
//! there.

/// What one open store did with a replicated KDS event. A store that
/// could not be opened or locked contributes no outcome, so an empty
/// outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KdsStoreOutcome {
    /// The transition landed in this store.
    Applied,
    /// Nothing landed: a refused scope/status arm, a transition the
    /// forward-only machine absorbed, or a placed echo (the desktop
    /// is the ticket origin and does not ingest it).
    NotApplied,
    /// The apply was attempted and failed.
    ApplyFailed,
}

/// The open stores holding the identity a KDS frame names: the
/// (ticket, line) pair for a bump, the ticket alone for a ready or
/// recall. `OrderPlaced` names no row this shell ingests, so it has
/// no holders and applies nowhere, as before. A store that cannot
/// be opened, locked or read withholds only itself and logs, rather
/// than flattening its read error into "does not hold it" silently.
pub(crate) fn kds_event_holders(
    db_manager: &platform_core::StoreDatabaseManager,
    event: &crate::lan_server::KdsSyncEvent,
) -> Vec<String> {
    let (order_id, line_id) = match event {
        crate::lan_server::KdsSyncEvent::LineItemBumped(bump) => {
            (bump.kds_order_id.as_str(), Some(bump.line_item_id.as_str()))
        }
        crate::lan_server::KdsSyncEvent::OrderReady(ready) => (ready.kds_order_id.as_str(), None),
        crate::lan_server::KdsSyncEvent::Recalled(recalled) => {
            (recalled.kds_order_id.as_str(), None)
        }
        crate::lan_server::KdsSyncEvent::OrderPlaced(_) => return Vec::new(),
    };
    let mut holders = Vec::new();
    for store_id in db_manager.open_store_ids() {
        let held = db_manager.open_store(&store_id).ok().and_then(|conn| {
            conn.lock().ok().map(|db| {
                let store = kasirmu_core::db::Store::new(&db);
                match line_id {
                    Some(line_id) => store
                        .get_kds_order_lines(order_id)
                        .map(|lines| lines.iter().any(|line| line.id == line_id)),
                    None => store.get_kds_order(order_id).map(|order| order.is_some()),
                }
            })
        });
        match held {
            Some(Ok(true)) => holders.push(store_id),
            Some(Ok(false)) => {}
            Some(Err(e)) => tracing::warn!(
                error = %e,
                store = %store_id,
                order = %order_id,
                "could not check a store for a replicated KDS event"
            ),
            None => tracing::warn!(
                store = %store_id,
                order = %order_id,
                "a store was unavailable while checking a replicated KDS event"
            ),
        }
    }
    holders
}

/// Apply one replicated KDS event to one open store database.
///
/// Extracted from the uplink closure so the receive arms are testable
/// against a real store without a Tauri app. `OrderPlaced` is a no-op
/// here: the desktop is the ticket origin and its queue snapshot is
/// rebuilt from its own database after every event.
pub(crate) fn apply_uplink_kds_event(
    db: &rusqlite::Connection,
    event: &crate::lan_server::KdsSyncEvent,
) -> KdsStoreOutcome {
    let store = kasirmu_core::db::Store::new(db);
    match event {
        crate::lan_server::KdsSyncEvent::LineItemBumped(bump) => {
            // The wire contract scopes this event by (kds_order_id,
            // line_item_id): the producer always names the line's parent
            // ticket. This arm used only line_item_id, so a bump claiming
            // one ticket moved a line on another — and a blank or unknown
            // ticket scope moved it too. The caller holds the db lock
            // across the arm, so the membership check and the write cannot
            // be split by another LAN event.
            let belongs = store
                .get_kds_order_lines(&bump.kds_order_id)
                .map(|lines| lines.iter().any(|l| l.id == bump.line_item_id))
                .unwrap_or(false);
            if !belongs {
                tracing::warn!(
                    order = %bump.kds_order_id,
                    line = %bump.line_item_id,
                    "refusing a KDS line bump whose line does not belong to the named ticket"
                );
                return KdsStoreOutcome::NotApplied;
            }
            match store.try_apply_remote_kds_line_bump(&bump.line_item_id, &bump.to_status) {
                // A refusal is a stale replay the state machine absorbed
                // (`Ok(false)`); only a real failure deserves a log line.
                Ok(true) => KdsStoreOutcome::Applied,
                Ok(false) => KdsStoreOutcome::NotApplied,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        line = %bump.line_item_id,
                        "failed to apply a replicated KDS line bump"
                    );
                    KdsStoreOutcome::ApplyFailed
                }
            }
        }
        crate::lan_server::KdsSyncEvent::OrderReady(ready) => {
            match store.try_apply_remote_kds_status(&ready.kds_order_id, "ready") {
                // A refusal is the forward-only machine doing its job on a late
                // or replayed event; only a real failure is worth a log.
                Ok(true) => KdsStoreOutcome::Applied,
                Ok(false) => KdsStoreOutcome::NotApplied,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        order = %ready.kds_order_id,
                        "failed to apply a replicated KDS ready"
                    );
                    KdsStoreOutcome::ApplyFailed
                }
            }
        }
        crate::lan_server::KdsSyncEvent::Recalled(recalled) => {
            // The wire contract scopes this event by `line_item_id`:
            // `Some(..)` recalls ONE line, `None` the whole ticket. This
            // arm used to ignore the field and always run the
            // whole-ticket writer, so a peer recalling a single dish
            // un-served the entire ticket here. There is no core
            // line-recall writer to route to yet (the line writer is
            // forward-only), so a line-scoped recall is refused loudly
            // rather than silently escalated to whole-ticket scope;
            // `Some(blank)` names no line and is refused the same way.
            if let Some(line_item_id) = &recalled.line_item_id {
                tracing::warn!(
                    order = %recalled.kds_order_id,
                    line = %line_item_id,
                    "refusing a line-scoped KDS recall: no line-recall writer, not escalating it to a whole-ticket recall"
                );
                return KdsStoreOutcome::NotApplied;
            }
            // Both producers publish Recalled only for a resulting
            // status of preparing or pending (ready has its own
            // OrderReady event; served/cancelled publish nothing).
            // The core router sends a non-served ticket through the
            // forward-only writer, so an implausible recall_to was
            // not refused there: cancelled cancelled a live ticket,
            // served served a ready one, and ready un-served a
            // served ticket under a spelling no producer emits.
            // Refuse wire drift whole, like the mobile
            // placed/discovered status-plausibility gate.
            if !matches!(recalled.recall_to.as_str(), "preparing" | "pending") {
                tracing::warn!(
                    order = %recalled.kds_order_id,
                    recall_to = %recalled.recall_to,
                    "refusing a KDS recall with an implausible target status"
                );
                return KdsStoreOutcome::NotApplied;
            }
            // The stamp is the stale-recall guard's only input:
            // core discards a recall no newer than `served_at`,
            // and an unreadable stamp counts as not newer -- but
            // a far-future stamp defeats the guard outright, so
            // a recall generated before the ticket was served,
            // buffered by a peer whose clock is broken far
            // ahead, read as newer than any `served_at` and
            // un-served the finished ticket. The pending ->
            // preparing spelling has no core stamp check at all.
            // Refuse an unbelievable stamp whole, like the
            // placed-ticket and table-claim doors; the
            // foundation default tolerance (24h) still admits a
            // peer clock minutes fast, and the canonical
            // spelling is what core compares.
            let occurred_at = match foundation::timestamp::bounded_stamp(&recalled.occurred_at) {
                Ok(stamp) => stamp,
                Err(fault) => {
                    tracing::warn!(
                        order = %recalled.kds_order_id,
                        occurred_at = %recalled.occurred_at,
                        fault = %fault,
                        "refusing a KDS recall with an unbelievable stamp"
                    );
                    return KdsStoreOutcome::NotApplied;
                }
            };
            // KDS-03: route a served ticket through the recall writer; the
            // forward-only writer silently rejected the backward move, so a
            // recall never reached a peer board. The writer also returns
            // Ok with the unchanged row for a stale recall (served after
            // the event) and a same-status no-op, so Applied means the
            // header status actually moved.
            let before = store
                .get_kds_order(&recalled.kds_order_id)
                .ok()
                .flatten()
                .map(|order| order.status);
            match store.apply_remote_kds_recall_at(
                &recalled.kds_order_id,
                &recalled.recall_to,
                Some(occurred_at.as_str()),
            ) {
                Ok(order) if before.as_deref() != Some(order.status.as_str()) => {
                    KdsStoreOutcome::Applied
                }
                Ok(_) => KdsStoreOutcome::NotApplied,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        order = %recalled.kds_order_id,
                        "failed to apply a replicated KDS recall"
                    );
                    KdsStoreOutcome::ApplyFailed
                }
            }
        }
        crate::lan_server::KdsSyncEvent::OrderPlaced(_) => KdsStoreOutcome::NotApplied,
    }
}
