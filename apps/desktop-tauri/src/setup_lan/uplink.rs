//! Uplink frames a LAN peer sends up to this terminal: dispatch by
//! tag prefix, apply to the open stores / lease tracker, and announce
//! only what landed.
//!
//! Split out of `setup_lan.rs` (which keeps boot config, discovery
//! providers, forwarder assembly, and the snapshot writers) so each
//! file stays inside the per-file size budget; behaviour and the
//! reasoning in the doc comments below are unchanged by the move.

use super::{apply_kds_snapshot_rebuild, collect_kds_tickets, crdt_batch_belongs_or_refuse};
use crate::state::AppState;

use kasirmu_bridge::ctx::EventSink;
use std::sync::Arc;
use tauri::Manager;

/// Everything one uplink frame's dispatch touches, cloned out of
/// app state once at boot so the handler closure owns it.
///
/// UI announcements leave through `emitter`, the bridge's
/// `EventSink` seam (R10 #3), cloned out of the running
/// `AppState`'s `BridgeCtx` at boot -- the same door every
/// delegated command and the sync daemons' settings sink use
/// (`setup_cloud`). Holding a raw `AppHandle` here forked that
/// path: a second shell would have had to find and copy these
/// broadcasts. `None` is the headless/mock shape (`AppState`
/// holds no handle), where an announcement is a silent no-op,
/// never a dispatch failure.
#[derive(Clone)]
pub(super) struct UplinkContext {
    db_manager: platform_core::StoreDatabaseManager,
    emitter: Option<Arc<dyn EventSink>>,
    kds_cache: Arc<std::sync::RwLock<kasirmu_lan::KdsQueueSnapshot>>,
    table_leases: Arc<std::sync::RwLock<kasirmu_lan::TableLeaseTracker>>,
    forwarder_handle: crate::lan_server::LanForwarderHandle,
}

impl UplinkContext {
    /// Announce one UI event through the seam, if this shell has one.
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        emit_via(self.emitter.as_ref(), event, payload);
    }

    /// Announce a typed payload: serialised first, and a payload
    /// that cannot serialise announces nothing -- emitting a
    /// placeholder `null` would tell the UI a lock/claim landed
    /// with none of its fields, which no listener can act on.
    /// (The raw-handle form had the same net effect: Tauri's
    /// serialisation error was discarded by `let _ =`.)
    fn emit_serialized<T: serde::Serialize>(&self, event: &'static str, payload: &T) {
        emit_serialized_via(self.emitter.as_ref(), event, payload);
    }
}

/// The seam call itself, split from `UplinkContext` so the
/// routing (and the `None` no-op) is testable without building
/// a whole dispatch context.
pub(super) fn emit_via(
    emitter: Option<&Arc<dyn EventSink>>,
    event: &'static str,
    payload: serde_json::Value,
) {
    if let Some(emitter) = emitter {
        emitter.emit(event, payload);
    }
}

pub(super) fn emit_serialized_via<T: serde::Serialize>(
    emitter: Option<&Arc<dyn EventSink>>,
    event: &'static str,
    payload: &T,
) {
    if let Ok(payload) = serde_json::to_value(payload) {
        emit_via(emitter, event, payload);
    }
}

/// The uplink handler: frames a peer sends up to this terminal.
pub(super) fn make_uplink_handler<R: tauri::Runtime>(
    app: &tauri::App<R>,
    forwarder_handle: crate::lan_server::LanForwarderHandle,
) -> crate::lan_server::UplinkHandler {
    let ctx = UplinkContext {
        db_manager: app.state::<AppState>().db_manager.clone(),
        emitter: app.state::<AppState>().bridge_ctx().emitter.clone(),
        kds_cache: app.state::<AppState>().kds_queue_cache.clone(),
        table_leases: app.state::<AppState>().table_lease_tracker.clone(),
        forwarder_handle,
    };
    std::sync::Arc::new(move |raw_msg: String| dispatch_uplink_frame(&ctx, &raw_msg))
}

/// Route one uplink frame by its tag prefix. Re-broadcast
/// happens here, before the verdict arms, except for the
/// deferred lease/claim frames (see below).
pub(super) fn dispatch_uplink_frame(ctx: &UplinkContext, raw_msg: &str) {
    // Re-broadcast uplink event to all other connected peers --
    // except table-lease and table-claim frames, which wait
    // for their verdict below: re-broadcasting first announced
    // refused acquires and foreign releases to every peer, and
    // a peer whose replica had not seen the holder then
    // accepted the refused terminal as holder; an implausible
    // claim likewise propagated as a handover request naming
    // no table or requester.
    if !uplink_rebroadcast_deferred(raw_msg) {
        ctx.forwarder_handle.broadcast(raw_msg.to_string());
    }

    let trimmed = raw_msg.trim();
    if trimmed.starts_with(crate::lan_server::KDS_EVENT_TAG_PREFIX) {
        handle_uplink_kds_frame(ctx, trimmed);
    } else if trimmed.starts_with(crate::lan_server::CRDT_EVENT_TAG_PREFIX) {
        handle_uplink_crdt_frame(ctx, trimmed);
    } else if trimmed.starts_with(crate::lan_server::TABLE_EVENT_TAG_PREFIX) {
        handle_uplink_table_frame(ctx, raw_msg, trimmed);
    }
}

/// One replicated KDS frame: apply to every open store,
/// rebuild the queue snapshot, announce only what landed.
pub(super) fn handle_uplink_kds_frame(ctx: &UplinkContext, trimmed: &str) {
    let Ok(event) = serde_json::from_str::<crate::lan_server::KdsSyncEvent>(trimmed) else {
        return;
    };
    let mut outcomes = Vec::new();
    for store_id in ctx.db_manager.open_store_ids() {
        if let Ok(conn) = ctx.db_manager.open_store(&store_id)
            && let Ok(db) = conn.lock()
        {
            outcomes.push(apply_uplink_kds_event(&db, &event));
        }
    }

    // Refresh the KDS queue snapshot cache from the open
    // store databases. A partial rebuild must never
    // replace the cache: one unreadable store would wipe
    // its tickets (or publish them line-less / broadcast-
    // routed) for every reconnecting KDS peer, so any
    // per-store failure preserves the previous snapshot,
    // matching commands/kds.rs. A genuinely empty queue
    // from fully-read stores still clears it.
    let per_store: Vec<_> = ctx
        .db_manager
        .open_store_ids()
        .into_iter()
        .map(|store_id| {
            let conn = ctx
                .db_manager
                .open_store(&store_id)
                .map_err(|e| format!("store {store_id}: {e:?}"))?;
            let db = conn
                .lock()
                .map_err(|_| format!("store {store_id}: db lock poisoned"))?;
            collect_kds_tickets(&db).map_err(|e| format!("store {store_id}: {e}"))
        })
        .collect();
    apply_kds_snapshot_rebuild(&ctx.kds_cache, per_store);

    // Announce only what landed, like the CRDT, lease,
    // and table-status arms (and the mobile KDS gate):
    // the emit used to be unconditional, so a refused
    // recall/bump, a ready the forward-only machine
    // absorbed, a placed echo this shell does not
    // ingest, and a frame received with no store open
    // all announced a board change that never landed.
    if kds_event_should_announce(outcomes) {
        crate::ipc_specta::emit_kds_orders_changed(ctx.emitter.as_ref());
    }
}

/// One replicated CRDT frame: apply the delta batch to the
/// store it belongs to, announce only what landed.
pub(super) fn handle_uplink_crdt_frame(ctx: &UplinkContext, trimmed: &str) {
    let Ok(event) = serde_json::from_str::<crate::lan_server::CrdtSyncEvent>(trimmed) else {
        return;
    };
    let crate::lan_server::CrdtSyncEvent::DeltaBroadcast(delta) = event;
    // One batch belongs to one store: applying it to every
    // open store let store A's deltas land in store B and
    // carried the wire's tenant into B's outbox. Judge
    // EVERY item, not just the first:
    // apply_crdt_delta_batch inserts the whole batch
    // into the store's outbox, so a batch led by this
    // store's item (or a blank one) smuggled another
    // tenant's mutations in behind it.
    let mut outcomes = Vec::new();
    for store_id in ctx.db_manager.open_store_ids() {
        if let Ok(conn) = ctx.db_manager.open_store(&store_id)
            && let Ok(db) = conn.lock()
        {
            let belongs = crdt_batch_belongs_or_refuse(
                kasirmu_core::Settings::get(&db, "license.tenant_id"),
                delta.batch.iter().map(|item| item.tenant_id.as_str()),
            );
            if !matches!(belongs, Ok(true)) {
                if belongs.is_err() {
                    tracing::warn!(
                        store = %store_id,
                        "refusing a replicated CRDT delta: store tenant unreadable"
                    );
                    outcomes.push(CrdtStoreOutcome::ApplyFailed);
                    continue;
                }
                tracing::debug!(
                    store = %store_id,
                    "skipping a replicated CRDT delta for another tenant"
                );
                outcomes.push(CrdtStoreOutcome::ForeignTenant);
                continue;
            }
            // One transaction per store, integer priority tier,
            // and a failed write is reported rather than dropped.
            let store = kasirmu_core::db::Store::new(&db);
            match store.apply_crdt_delta_batch(&delta.batch) {
                Ok(_) => outcomes.push(CrdtStoreOutcome::Applied),
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        store = %store_id,
                        "failed to apply a replicated CRDT delta batch"
                    );
                    outcomes.push(CrdtStoreOutcome::ApplyFailed);
                }
            }
        }
    }
    // Announce only what landed. The emit used to be
    // unconditional, so a foreign-tenant batch, a batch
    // every store failed to apply, and a batch received
    // with no store open were all announced to the UI as
    // replicated though nothing was written.
    if crdt_delta_should_announce(outcomes) {
        ctx.emit(
            "sync:crdt-delta-received",
            serde_json::to_value(&delta).unwrap_or_default(),
        );
    }
}

/// One replicated table frame: lease verdicts, claims, and
/// status transitions, each announced only when accepted.
pub(super) fn handle_uplink_table_frame(ctx: &UplinkContext, raw_msg: &str, trimmed: &str) {
    let Ok(event) = serde_json::from_str::<crate::lan_server::TableSyncEvent>(trimmed) else {
        // A table frame this build cannot parse applied
        // nothing, so it announces nothing: the old null
        // emits forced a floor-plan/open-bills reload for a
        // frame that was never understood, let alone landed.
        tracing::debug!("dropping an unparseable LAN table event frame");
        return;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    match &event {
        crate::lan_server::TableSyncEvent::LockAcquired(_) => {
            if let Some(TableLeaseAnnouncement::Acquired(lock)) =
                apply_uplink_table_lease(&ctx.table_leases, &event, now_ms)
            {
                ctx.forwarder_handle.broadcast(raw_msg.to_string());
                ctx.emit_serialized("tables:lock-acquired", &lock);
            }
        }
        crate::lan_server::TableSyncEvent::LockReleased(_) => {
            if let Some(TableLeaseAnnouncement::Released(rel)) =
                apply_uplink_table_lease(&ctx.table_leases, &event, now_ms)
            {
                ctx.forwarder_handle.broadcast(raw_msg.to_string());
                ctx.emit_serialized("tables:lock-released", &rel);
            }
        }
        crate::lan_server::TableSyncEvent::ClaimRequested(claim) => {
            // Announce -- and re-broadcast, deferred
            // above -- only a claim that names a
            // table, a requester, and a parseable
            // request time. The emit used to be
            // unconditional, so a claim for no table
            // from no terminal was announced here and
            // propagated to every peer as a handover
            // request nobody could act on.
            if table_claim_should_announce(claim) {
                ctx.forwarder_handle.broadcast(raw_msg.to_string());
                ctx.emit_serialized("tables:claim-requested", claim);
            } else {
                tracing::warn!(
                    table_id = %claim.table_id,
                    requester = %claim.requester_terminal_id,
                    "refusing an implausible replicated table claim request"
                );
            }
        }
        crate::lan_server::TableSyncEvent::StatusChanged(change) => {
            apply_uplink_table_status(ctx, change);
        }
    }
}

/// One replicated table-status transition: apply to every
/// open store that has the table, announce only what landed.
pub(super) fn apply_uplink_table_status(
    ctx: &UplinkContext,
    change: &crate::lan_server::TableStatusChanged,
) {
    // The floor plan is replicated over the LAN, so a status
    // line from another terminal is the only way this terminal
    // learns about it: tables never travel through the cloud.
    // The event used to be dropped here and announced as a bare
    // `null`, so the desktop DB kept the old status — its own
    // floor plan stayed stale until reload, and the discovery
    // provider served that stale row back to a reconnecting
    // tablet, which re-applied it (LAN-01).
    //
    // Only a table this terminal already has is updated: the
    // event carries no store key, so creating an unknown row
    // here would guess which store DB it belongs to. Creation
    // travels with the discovery handshake instead.
    let mut applied = None;
    let mut outcomes = Vec::new();
    for store_id in ctx.db_manager.open_store_ids() {
        if let Ok(conn) = ctx.db_manager.open_store(&store_id)
            && let Ok(db) = conn.lock()
        {
            let store = kasirmu_core::db::Store::new(&db);
            match store.apply_remote_table_status(&change.table, &change.occurred_at) {
                Ok(Some(table)) => {
                    applied = Some(table);
                    outcomes.push(TableStatusStoreOutcome::Applied);
                }
                Ok(None) => {
                    outcomes.push(TableStatusStoreOutcome::NotApplied);
                }
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        table_id = %change.table.id,
                        "failed to apply a remote table status transition"
                    );
                    outcomes.push(TableStatusStoreOutcome::ApplyFailed);
                }
            }
        }
    }
    // Announce only what landed, like the CRDT and
    // lease arms: the emits used to be unconditional,
    // so an unknown/stale table, a failed apply, and
    // a frame received with no store open all emitted
    // a null status payload (ignored by the floor-plan
    // listener) plus `tabs:changed`, forcing a reload
    // of the floor plan and the open bills for a
    // transition that never landed.
    if table_status_should_announce(outcomes)
        && let Some(table) = applied
    {
        let payload = serde_json::to_value(&table).unwrap_or(serde_json::Value::Null);
        ctx.emit("tables:status-changed", payload);
        ctx.emit("tabs:changed", serde_json::Value::Null);
    }
}
/// Whether an uplink frame's peer re-broadcast must wait for its
/// verdict: the lease tracker for a table-lease transition, the
/// plausibility gate for a table-claim request. Only a frame that
/// parses as one of those is judged here; every other frame --
/// including a table frame this build cannot parse, which a newer
/// peer may still understand -- keeps the immediate raw
/// re-broadcast.
pub(super) fn uplink_rebroadcast_deferred(raw_msg: &str) -> bool {
    let trimmed = raw_msg.trim();
    trimmed.starts_with(crate::lan_server::TABLE_EVENT_TAG_PREFIX)
        && matches!(
            serde_json::from_str::<crate::lan_server::TableSyncEvent>(trimmed),
            Ok(crate::lan_server::TableSyncEvent::LockAcquired(_)
                | crate::lan_server::TableSyncEvent::LockReleased(_)
                | crate::lan_server::TableSyncEvent::ClaimRequested(_))
        )
}

/// What one open store did with a replicated CRDT delta batch. A store
/// that could not be opened or locked contributes no outcome, so an
/// empty outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CrdtStoreOutcome {
    Applied,
    ForeignTenant,
    ApplyFailed,
}

/// Whether a replicated CRDT delta batch may be announced to the UI as
/// received: only when at least one store actually applied it. A batch
/// every store skipped as another tenant's, failed to apply, or never
/// saw (no store open / lock unavailable) landed nowhere and must not
/// be announced as replicated.
pub(super) fn crdt_delta_should_announce(
    outcomes: impl IntoIterator<Item = CrdtStoreOutcome>,
) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == CrdtStoreOutcome::Applied)
}

/// What one open store did with a replicated table-status transition.
/// A store that could not be opened or locked contributes no outcome,
/// so an empty outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TableStatusStoreOutcome {
    /// The transition was newer than the local row and applied.
    Applied,
    /// Nothing to apply: the table is unknown in this store (creation
    /// travels with the discovery handshake) or the transition was
    /// stale/replayed.
    NotApplied,
    /// The apply was attempted and failed.
    ApplyFailed,
}

/// Whether a replicated table-status transition may be announced to the
/// UI (`tables:status-changed` with the applied row, plus
/// `tabs:changed`): only when at least one store actually applied it.
/// In a multi-store install the table lives in one store and the rest
/// report `NotApplied` for the same frame, so one `Applied` suffices.
pub(super) fn table_status_should_announce(
    outcomes: impl IntoIterator<Item = TableStatusStoreOutcome>,
) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == TableStatusStoreOutcome::Applied)
}

/// What one open store did with a replicated KDS event. A store that
/// could not be opened or locked contributes no outcome, so an empty
/// outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KdsStoreOutcome {
    /// The transition landed in this store.
    Applied,
    /// Nothing landed: a refused scope/status arm, a transition the
    /// forward-only machine absorbed, or a placed echo (the desktop
    /// is the ticket origin and does not ingest it).
    NotApplied,
    /// The apply was attempted and failed.
    ApplyFailed,
}

/// Whether a replicated KDS event may be announced to the UI
/// (`kds:orders-changed`): only when at least one store actually
/// applied it. In a multi-store install the ticket lives in one
/// store and the rest report `NotApplied` for the same frame, so
/// one `Applied` suffices.
pub(super) fn kds_event_should_announce(
    outcomes: impl IntoIterator<Item = KdsStoreOutcome>,
) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == KdsStoreOutcome::Applied)
}

/// Whether a replicated table-claim request may be announced to
/// the UI (`tables:claim-requested`) and re-broadcast to peers:
/// only when it names a table and a requesting terminal in the
/// producer identity shape (matched verbatim downstream, so a
/// blank or padded spelling names nothing a holder can act on)
/// and carries a parseable request time. A claim is a request,
/// not a state change, so no tracker or store verdict applies --
/// plausibility is the whole gate, and an implausible claim
/// announces and propagates nothing.
pub(super) fn table_claim_should_announce(claim: &crate::lan_server::TableClaimRequested) -> bool {
    foundation::identity::classify_identity(&claim.table_id).is_ok()
        && foundation::identity::classify_identity(&claim.requester_terminal_id).is_ok()
        && foundation::timestamp::parse_stamp(&claim.requested_at).is_some()
}

/// A table-lease transition the tracker accepted, to announce to the UI.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum TableLeaseAnnouncement {
    Acquired(crate::lan_server::TableLockAcquired),
    Released(crate::lan_server::TableLockReleased),
}
/// Apply one replicated table-lease event to the lease tracker.
///
/// Extracted from the uplink closure so the receive arms are testable
/// without a Tauri app. Only a transition the tracker ACCEPTED is
/// returned for announcement: the arms used to emit the raw frame
/// regardless, so a refused acquire (another terminal holds the lease)
/// showed the refused terminal as holder on the floor plan, and a
/// foreign release could clear the holder's conflict warning on screen,
/// while the tracker and the discovery payload kept naming the holder.
pub(super) fn apply_uplink_table_lease(
    tracker: &std::sync::RwLock<crate::lan_server::TableLeaseTracker>,
    event: &crate::lan_server::TableSyncEvent,
    now_ms: u64,
) -> Option<TableLeaseAnnouncement> {
    // Recover a poisoned guard instead of dropping the event: the
    // tracker is a plain map of whole leases mutated by single
    // insert/remove/retain steps, so a panic under the guard cannot
    // leave a lease half-written -- at worst a transition did not land,
    // which event ordering already allows. Dropping made this terminal
    // lease-blind for the rest of the session (every later acquire and
    // release discarded) while peers kept acting on their holders.
    let mut trk = match tracker.write() {
        Ok(trk) => trk,
        Err(poisoned) => {
            tracing::warn!(
                "table lease tracker lock poisoned; recovering guard to apply lease event"
            );
            poisoned.into_inner()
        }
    };
    match event {
        crate::lan_server::TableSyncEvent::LockAcquired(lock) => {
            match trk.try_acquire(lock.clone(), now_ms) {
                Ok(_) => Some(TableLeaseAnnouncement::Acquired(lock.clone())),
                Err(holder) => {
                    tracing::warn!(
                        table_id = %lock.table_id,
                        holder = %holder.terminal_id,
                        requester = %lock.terminal_id,
                        "refusing a replicated table lock held by another terminal"
                    );
                    None
                }
            }
        }
        crate::lan_server::TableSyncEvent::LockReleased(rel) => {
            if trk.release(rel) {
                Some(TableLeaseAnnouncement::Released(rel.clone()))
            } else {
                tracing::warn!(
                    table_id = %rel.table_id,
                    terminal = %rel.terminal_id,
                    "refusing a replicated table release from a non-holder"
                );
                None
            }
        }
        _ => None,
    }
}

/// Apply one replicated KDS event to one open store database.
///
/// Extracted from the uplink closure so the receive arms are testable
/// against a real store without a Tauri app. `OrderPlaced` is a no-op
/// here: the desktop is the ticket origin and its queue snapshot is
/// rebuilt from its own database after every event.
pub(super) fn apply_uplink_kds_event(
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
                Some(recalled.occurred_at.as_str()),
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
