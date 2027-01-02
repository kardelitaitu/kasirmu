//! Uplink frames a LAN peer sends up to this terminal: dispatch by
//! tag prefix, apply to the open stores / lease tracker, and announce
//! only what landed.
//!
//! Split out of `setup_lan.rs` (which keeps boot config, discovery
//! providers, forwarder assembly, and the snapshot writers) so each
//! file stays inside the per-file size budget. This is the sole
//! receive-side implementation: the parent module wires
//! [`uplink_handler_from`] into production and re-exports the
//! test-facing names, rather than carrying a second copy of the arms.

use super::{apply_kds_snapshot_rebuild, collect_kds_tickets};
use crate::state::AppState;
use foundation::identity::{crdt_batch_belongs_to_store, validate_optional_identity_exact};
use kasirmu_bridge::ctx::EventSink;
use std::sync::Arc;
use tauri::Manager;

/// The seam call itself, split from `UplinkContext` so the
/// routing (and the `None` no-op) is testable without building
/// a whole dispatch context.
pub(crate) fn emit_via(
    emitter: Option<&Arc<dyn EventSink>>,
    event: &'static str,
    payload: serde_json::Value,
) {
    if let Some(emitter) = emitter {
        emitter.emit(event, payload);
    }
}

/// Announce a typed payload through the seam: serialised first, and a
/// payload that cannot serialise announces nothing -- emitting a
/// placeholder `null` would tell the UI a lock/claim landed with none
/// of its fields, which no listener can act on.
#[cfg(test)]
pub(crate) fn emit_serialized_via<T: serde::Serialize>(
    emitter: Option<&Arc<dyn EventSink>>,
    event: &'static str,
    payload: &T,
) {
    if let Ok(payload) = serde_json::to_value(payload) {
        emit_via(emitter, event, payload);
    }
}

/// The side effects an uplink frame can reach, minus the socket.
///
/// Extracted from configure() (2026-12-30) so the frame arms -- the largest
/// body of business rules in this module -- can be driven from a test
/// without a live peer. Every effect is a closure, so a test asserts on what
/// the arm decided instead of observing it over the wire, and the production
/// wiring stays the only place that knows about Tauri.
pub(crate) struct UplinkContext<'a> {
    /// Open store databases a frame is judged against.
    pub(crate) db_manager: &'a platform_core::StoreDatabaseManager,
    /// KDS queue snapshot cache, rebuilt after a KDS frame lands.
    pub(crate) kds_cache: &'a std::sync::RwLock<crate::lan_server::KdsQueueSnapshot>,
    /// Table-lease tracker, mutated by lease and claim frames.
    pub(crate) table_leases: &'a std::sync::RwLock<crate::lan_server::TableLeaseTracker>,
    /// Re-broadcast a frame to the other connected peers.
    pub(crate) broadcast: &'a dyn Fn(String),
    /// Emit a named UI event with a JSON payload.
    pub(crate) emit: &'a dyn Fn(&str, serde_json::Value),
    /// Announce that the KDS board changed.
    pub(crate) emit_kds_changed: &'a dyn Fn(),
}

/// Build the LAN uplink handler from the pieces it needs, so the wiring can be
/// driven without starting a listener.
///
/// The closure only ever ran inside the forwarder's peer task: it named the
/// emit/broadcast callbacks, assembled the [`UplinkContext`] and called
/// [`apply_uplink_message`]. Nothing about that needs the accept loop.
///
/// Production wiring (`configure` in the parent module) uses this
/// constructor. Announcements leave through the bridge `EventSink` seam cloned from
/// the managed state -- never a raw `AppHandle` emit; no managed state
/// means announcements are a no-op.
pub(crate) fn uplink_handler_from<R: tauri::Runtime>(
    app_handle: tauri::AppHandle<R>,
    db_manager: std::sync::Arc<platform_core::StoreDatabaseManager>,
    kds_cache: std::sync::Arc<std::sync::RwLock<kasirmu_lan::KdsQueueSnapshot>>,
    table_leases: std::sync::Arc<std::sync::RwLock<kasirmu_lan::TableLeaseTracker>>,
    forwarder_handle: kasirmu_lan::LanForwarderHandle,
) -> crate::lan_server::UplinkHandler {
    let emitter = app_handle
        .try_state::<AppState>()
        .and_then(|state| state.bridge_ctx().emitter.clone());
    std::sync::Arc::new(move |raw_msg: String| {
        let emit_kds_changed = || crate::ipc_specta::emit_kds_orders_changed(emitter.as_ref());
        let emit = |name: &str, payload: serde_json::Value| {
            // The EventSink seam takes a &'static str; the frame arms
            // above emit exactly these names, so name them statically
            // rather than leaking or forking the seam.
            let event: &'static str = match name {
                "sync:crdt-delta-received" => "sync:crdt-delta-received",
                "tables:lock-acquired" => "tables:lock-acquired",
                "tables:lock-released" => "tables:lock-released",
                "tables:claim-requested" => "tables:claim-requested",
                "tables:status-changed" => "tables:status-changed",
                "tabs:changed" => "tabs:changed",
                _ => return,
            };
            emit_via(emitter.as_ref(), event, payload);
        };
        let broadcast = |msg: String| forwarder_handle.broadcast(msg);
        let ctx = UplinkContext {
            db_manager: &db_manager,
            kds_cache: &kds_cache,
            table_leases: &table_leases,
            broadcast: &broadcast,
            emit: &emit,
            emit_kds_changed: &emit_kds_changed,
        };
        apply_uplink_message(&raw_msg, &ctx);
    })
}

/// Apply one uplink frame from a peer to the open stores and the UI.
///
/// A frame is re-broadcast to the other peers FIRST, except the table-lease
/// and table-claim frames, a garbled-stamp or implausible-pair
/// table-status frame, a KDS recall this terminal refuses whole,
/// and a CRDT batch mixing two stamped tenants: those wait for their verdict below, because re-broadcasting first announced refused acquires and foreign
/// releases to every peer, and a peer whose replica had not seen the holder
/// accepted the refused terminal as holder. An implausible claim likewise
/// propagated as a handover request naming no table and no requester, a
/// garbled stamp as a floor-plan wedge, an implausible or
/// unbelievable-stamp recall as a ticket move no peer may legitimately
/// apply, and a mixed-tenant batch as another tenant's mutations
/// smuggled into a peer store's outbox behind this store's item.
///
/// Each arm announces only what LANDED: the emits used to be unconditional,
/// so a foreign-tenant CRDT batch, a batch every store failed to apply, a
/// refused recall/bump, an unknown or stale table, and a frame received with
/// no store open all told the UI that something had changed when nothing had.
pub(crate) fn apply_uplink_message(raw_msg: &str, ctx: &UplinkContext<'_>) {
    if !uplink_rebroadcast_deferred(raw_msg) {
        (ctx.broadcast)(raw_msg.to_string());
    }

    let trimmed = raw_msg.trim();
    if trimmed.starts_with(crate::lan_server::KDS_EVENT_TAG_PREFIX) {
        if let Ok(event) = serde_json::from_str::<crate::lan_server::KdsSyncEvent>(trimmed) {
            handle_uplink_kds_frame(ctx, &event);
        }
    } else if trimmed.starts_with(crate::lan_server::CRDT_EVENT_TAG_PREFIX) {
        if let Ok(crate::lan_server::CrdtSyncEvent::DeltaBroadcast(delta)) =
            serde_json::from_str::<crate::lan_server::CrdtSyncEvent>(trimmed)
        {
            handle_uplink_crdt_frame(ctx, &delta);
        }
    } else if trimmed.starts_with(crate::lan_server::TABLE_EVENT_TAG_PREFIX) {
        match serde_json::from_str::<crate::lan_server::TableSyncEvent>(trimmed) {
            Ok(event) => handle_uplink_table_frame(ctx, raw_msg, &event),
            Err(_) => {
                // A table frame this build cannot parse applied nothing, so it
                // announces nothing: the old null emits forced a floor-plan and
                // open-bills reload for a frame that was never understood.
                tracing::debug!("dropping an unparseable LAN table event frame");
            }
        }
    }
}

/// One replicated KDS frame: apply only to its unambiguous holder,
/// rebuild the queue snapshot, and announce only what landed.
fn handle_uplink_kds_frame(ctx: &UplinkContext<'_>, event: &crate::lan_server::KdsSyncEvent) {
    // A KDS frame names a ticket (and, for a bump, a line) but
    // no store, so an identity two open stores both hold is
    // ambiguous: fanning the frame out to every store let one
    // store's peer move the other store's ticket too -- the
    // same ambiguity the snapshot rebuild below refuses whole
    // and table status refuses by moving neither copy. An
    // ambiguous identity moves neither row; a uniquely held
    // one applies to its holder only. A store that cannot be
    // read withholds only itself, matching table status.
    let holders = kds_event_holders(ctx.db_manager, event);
    let mut outcomes = Vec::new();
    if holders.len() > 1 {
        tracing::warn!(
            holders = holders.len(),
            "refusing a replicated KDS event: the ticket id is claimed by two stores and the frame names no store"
        );
        outcomes.push(KdsStoreOutcome::NotApplied);
    } else if let Some(store_id) = holders.first()
        && let Ok(conn) = ctx.db_manager.open_store(store_id)
        && let Ok(db) = conn.lock()
    {
        outcomes.push(apply_uplink_kds_event(&db, event));
    }

    // A partial rebuild must never replace the cache: one unreadable
    // store would wipe its tickets for every reconnecting KDS peer,
    // so any per-store failure preserves the previous snapshot,
    // matching commands/kds.rs. A genuinely empty queue from
    // fully-read stores still clears it.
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
    apply_kds_snapshot_rebuild(ctx.kds_cache, per_store);

    // Announce only what landed, like the CRDT, lease, and
    // table-status arms (and the mobile KDS gate): a refused
    // recall/bump, a ready the forward-only machine absorbed, a
    // placed echo this shell does not ingest, and a frame received
    // with no store open all announced a board change that never
    // landed.
    if kds_event_should_announce(outcomes) {
        (ctx.emit_kds_changed)();
    }
}

/// One replicated CRDT frame: apply the delta batch to the store it
/// belongs to, and announce only newly landed rows.
fn handle_uplink_crdt_frame(
    ctx: &UplinkContext<'_>,
    delta: &crate::lan_server::CrdtDeltaBroadcast,
) {
    // One batch belongs to one store: applying it to every
    // open store let store A's deltas land in store B and
    // carried the wire's tenant into B's outbox. Judge
    // EVERY item, not just the first: apply_crdt_delta_batch
    // inserts the whole batch into the store's outbox, so a
    // batch led by this store's item (or a blank one)
    // smuggled another tenant's mutations in behind it.
    let mut outcomes = Vec::new();
    for store_id in ctx.db_manager.open_store_ids() {
        if let Ok(conn) = ctx.db_manager.open_store(&store_id)
            && let Ok(db) = conn.lock()
        {
            // An unreadable stamp refuses the batch:
            // flattening the read error to "unstamped"
            // applied a foreign tenant's batch under
            // the legacy rule (see the helper below).
            let belongs = match crdt_batch_belongs_or_refuse(
                kasirmu_core::Settings::get(&db, "license.tenant_id"),
                delta.batch.iter().map(|item| item.tenant_id.as_str()),
            ) {
                Ok(belongs) => belongs,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        store = %store_id,
                        "refusing a replicated CRDT delta batch: this store's tenant stamp could not be read"
                    );
                    outcomes.push(CrdtStoreOutcome::ApplyFailed);
                    continue;
                }
            };
            if !belongs {
                tracing::debug!(
                    store = %store_id,
                    "skipping a replicated CRDT delta for another tenant"
                );
                outcomes.push(CrdtStoreOutcome::ForeignTenant);
                continue;
            }
            // One transaction per store, integer priority
            // tier, and a failed write is reported rather
            // than dropped.
            let store = kasirmu_core::db::Store::new(&db);
            match store.apply_crdt_delta_batch(&delta.batch) {
                // The count is rows actually inserted:
                // a replay (INSERT OR IGNORE) and an
                // empty batch both insert 0, so
                // discarding it announced a replication
                // that landed nothing new.
                Ok(0) => outcomes.push(CrdtStoreOutcome::AlreadyHeld),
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
    if crdt_delta_should_announce(outcomes) {
        (ctx.emit)(
            "sync:crdt-delta-received",
            serde_json::to_value(delta).unwrap_or_default(),
        );
    }
}

/// One replicated table frame: lease verdicts, claims, and status
/// transitions, each announced only when accepted.
fn handle_uplink_table_frame(
    ctx: &UplinkContext<'_>,
    raw_msg: &str,
    event: &crate::lan_server::TableSyncEvent,
) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    match event {
        crate::lan_server::TableSyncEvent::LockAcquired(_) => {
            if let Some(TableLeaseAnnouncement::Acquired(lock)) =
                apply_uplink_table_lease(ctx.table_leases, event, now_ms)
            {
                // Re-broadcast the grant that landed, not the
                // raw wire frame: the wire ttl may be the
                // unclamped value try_acquire refused to
                // install and its label the garbled one
                // cleaned above, so forwarding it verbatim
                // told peers a lease this terminal does not
                // hold. Same landed value the UI emit carries.
                if let Ok(frame) = serde_json::to_string(
                    &crate::lan_server::TableSyncEvent::LockAcquired(lock.clone()),
                ) {
                    (ctx.broadcast)(frame);
                }
                (ctx.emit)(
                    "tables:lock-acquired",
                    serde_json::to_value(&lock).unwrap_or(serde_json::Value::Null),
                );
            }
        }
        crate::lan_server::TableSyncEvent::LockReleased(_) => {
            if let Some(TableLeaseAnnouncement::Released(rel)) =
                apply_uplink_table_lease(ctx.table_leases, event, now_ms)
            {
                // Re-broadcast the release that landed, not
                // the raw wire frame: a cart-keyed release
                // resolved to its table here, and a peer
                // re-judging the cart key could refuse it
                // (same cart on two tables in its replica,
                // or no held-cart mapping), leaving the
                // lease live there to TTL. Same resolved
                // value the UI emit carries.
                if let Ok(frame) = serde_json::to_string(
                    &crate::lan_server::TableSyncEvent::LockReleased(rel.clone()),
                ) {
                    (ctx.broadcast)(frame);
                }
                (ctx.emit)(
                    "tables:lock-released",
                    serde_json::to_value(&rel).unwrap_or(serde_json::Value::Null),
                );
            }
        }
        crate::lan_server::TableSyncEvent::ClaimRequested(claim) => {
            // Announce -- and re-broadcast, deferred above -- only a
            // claim that names a table, a requester, and a believable
            // request time.
            if table_claim_should_announce(claim, now_ms) {
                (ctx.broadcast)(raw_msg.to_string());
                (ctx.emit)(
                    "tables:claim-requested",
                    serde_json::to_value(claim).unwrap_or(serde_json::Value::Null),
                );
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

/// One replicated table-status transition: apply only to its
/// unambiguous holder, and announce only what landed.
fn apply_uplink_table_status(
    ctx: &UplinkContext<'_>,
    change: &crate::lan_server::TableStatusChanged,
) {
    // The floor plan is replicated over the LAN: a status
    // line from another terminal is the only way this terminal
    // learns about it. Only a table this terminal already has is
    // updated -- the event carries no store key, so creating an
    // unknown row here would guess which store DB it belongs to;
    // creation travels with the discovery handshake instead. The
    // same missing key makes a table id two open stores both hold
    // ambiguous: applying to every holder let one store's peer move
    // the other store's table and announced whichever copy landed
    // last, so -- like table discovery, which publishes neither copy
    // of a duplicated id -- an ambiguous id moves neither row.
    // A store that cannot be read withholds only itself, matching
    // discovery's partial-union rule.
    // The stamp must parse: core's freshness rule
    // falls back to text order for an unparseable
    // stamp, so one that sorts after the stored
    // stamp ("zzzz..." beats every RFC-3339 year)
    // applied, stored itself as `updated_at`, and
    // beat every later legitimate transition the
    // same way, wedging the floor plan on the
    // garbled frame's status. No producer mints a
    // non-RFC-3339 stamp. A parseable stamp keeps
    // core's rule whole, including its five-minute
    // future clamp, so only parseability gates here.
    let stamp_parseable = foundation::timestamp::parse_stamp(&change.occurred_at).is_some();
    if !stamp_parseable {
        tracing::warn!(
            table_id = %change.table.id,
            occurred_at = %change.occurred_at,
            "refusing a replicated table status transition with a garbled stamp"
        );
    }
    // The (status, active_sale_id) pair must be one a
    // producer can mint: core's remote apply judges
    // only the status vocabulary and writes both
    // fields verbatim, so occupied with no sale
    // wedged the floor plan occupied-yet-unopenable
    // and a free status carrying a link wedged it
    // free-yet-owned. See the helper below.
    let pair_plausible = table_status_pair_plausible(&change.table);
    if !pair_plausible {
        tracing::warn!(
            table_id = %change.table.id,
            status = %change.table.status,
            "refusing a replicated table status transition with an unknown or inconsistent sale pair"
        );
    }
    let mut holders = Vec::new();
    for store_id in ctx.db_manager.open_store_ids() {
        let holder = ctx.db_manager.open_store(&store_id).ok().and_then(|conn| {
            conn.lock()
                .ok()
                .map(|db| kasirmu_core::db::Store::new(&db).get_table(&change.table.id))
        });
        match holder {
            Some(Ok(Some(_))) => holders.push(store_id),
            Some(Ok(None)) => {}
            Some(Err(e)) => tracing::warn!(
                error = %e,
                store = %store_id,
                table_id = %change.table.id,
                "could not check a store for a replicated table status transition"
            ),
            None => tracing::warn!(
                store = %store_id,
                table_id = %change.table.id,
                "a store was unavailable while checking a replicated table status transition"
            ),
        }
    }
    let mut applied = None;
    let mut outcomes = Vec::new();
    if holders.len() > 1 {
        tracing::warn!(
            table_id = %change.table.id,
            holders = holders.len(),
            "refusing a replicated table status transition: the table id is claimed by two stores and the frame names no store"
        );
        outcomes.push(TableStatusStoreOutcome::NotApplied);
    } else if stamp_parseable
        && pair_plausible
        && let Some(store_id) = holders.first()
        && let Ok(conn) = ctx.db_manager.open_store(store_id)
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
    if table_status_should_announce(outcomes)
        && let Some(table) = applied
    {
        let payload = serde_json::to_value(&table).unwrap_or(serde_json::Value::Null);
        (ctx.emit)("tables:status-changed", payload);
        (ctx.emit)("tabs:changed", serde_json::Value::Null);
    }
}

/// Whether an uplink frame's peer re-broadcast must wait for its
/// verdict: the lease tracker for a table-lease transition, the
/// plausibility gate for a table-claim request, the stamp and
/// sale-pair gates for a table-status transition, and the
/// plausibility gates for a KDS recall, and a CRDT batch mixing
/// two stamped tenants. A status
/// frame whose stamp does not parse is refused
/// whole by the receive arm (no producer mints a non-RFC-3339
/// stamp, and a text-order freshness rule would let it wedge a
/// peer's floor plan), as is a status frame whose (status, sale
/// link) pair no producer mints (core writes the pair verbatim, so
/// forwarding it wedges a peer's floor plan the same way), and a
/// recall whose target status no producer emits (cancelled/served publish nothing, ready has its
/// own event, so an older peer without the gate would cancel or
/// serve a live ticket) or whose stamp is unbelievable (a
/// far-future stamp defeats the stale-recall guard and un-serves a
/// finished ticket there). Forwarding any of those raw before the
/// verdict handed peers a frame this terminal had already judged
/// unapplyable; deferred, they are never re-broadcast. A parseable
/// status frame and a plausible recall keep the immediate
/// re-broadcast: a peer holding the unique copy still needs them,
/// and only the holder can judge freshness or staleness. A
/// line-scoped recall also keeps it: the wire contract defines
/// that scope, so a peer with a line-recall writer may legitimately
/// apply it even though this shell cannot. A mixed-tenant CRDT
/// batch is judged against no store at all: only mixing two
/// stamped tenants fails that judgement, and such a batch belongs
/// to no single store -- the receive arm refuses it whole for
/// every open store, while applying it anywhere inserts the whole
/// batch into that store's outbox -- so deferred, it is never
/// re-broadcast. A single-tenant batch (foreign here, blank items
/// included) keeps the immediate re-broadcast: a peer holding
/// that tenant still needs it. Only a frame that
/// parses as one of these is judged here; every other frame --
/// including a frame this build cannot parse, which a newer peer
/// may still understand -- keeps the immediate raw re-broadcast.
pub(crate) fn uplink_rebroadcast_deferred(raw_msg: &str) -> bool {
    let trimmed = raw_msg.trim();
    if trimmed.starts_with(crate::lan_server::KDS_EVENT_TAG_PREFIX) {
        return match serde_json::from_str::<crate::lan_server::KdsSyncEvent>(trimmed) {
            Ok(crate::lan_server::KdsSyncEvent::Recalled(recalled)) => {
                !matches!(recalled.recall_to.as_str(), "preparing" | "pending")
                    || foundation::timestamp::bounded_stamp(&recalled.occurred_at).is_err()
            }
            _ => false,
        };
    }
    if trimmed.starts_with(crate::lan_server::CRDT_EVENT_TAG_PREFIX) {
        return match serde_json::from_str::<crate::lan_server::CrdtSyncEvent>(trimmed) {
            Ok(crate::lan_server::CrdtSyncEvent::DeltaBroadcast(delta)) => {
                !crdt_batch_belongs_to_store(
                    None,
                    delta.batch.iter().map(|item| item.tenant_id.as_str()),
                )
            }
            Err(_) => false,
        };
    }
    if !trimmed.starts_with(crate::lan_server::TABLE_EVENT_TAG_PREFIX) {
        return false;
    }
    match serde_json::from_str::<crate::lan_server::TableSyncEvent>(trimmed) {
        Ok(
            crate::lan_server::TableSyncEvent::LockAcquired(_)
            | crate::lan_server::TableSyncEvent::LockReleased(_)
            | crate::lan_server::TableSyncEvent::ClaimRequested(_),
        ) => true,
        Ok(crate::lan_server::TableSyncEvent::StatusChanged(change)) => {
            foundation::timestamp::parse_stamp(&change.occurred_at).is_none()
                || !table_status_pair_plausible(&change.table)
        }
        Err(_) => false,
    }
}

/// Judge a batch against the store tenant as READ, not as defaulted.
///
/// `crdt_batch_belongs_to_store` treats an unstamped store as legacy
/// and applies any single-tenant batch. Flattening a failed
/// `license.tenant_id` read to `None` therefore read a database
/// error as "never stamped" and applied another tenant's batch to
/// this store (and into its outbox). An unreadable tenant is not an
/// absent one: the error propagates and the caller refuses the
/// batch. Mirrors the mobile shell's gate of the same name.
pub(crate) fn crdt_batch_belongs_or_refuse<'a, E>(
    store_tenant_read: Result<Option<String>, E>,
    item_tenants: impl IntoIterator<Item = &'a str>,
) -> Result<bool, E> {
    let store_tenant = store_tenant_read?;
    Ok(crdt_batch_belongs_to_store(
        store_tenant.as_deref(),
        item_tenants,
    ))
}

/// What one open store did with a replicated CRDT delta batch. A store
/// that could not be opened or locked contributes no outcome, so an
/// empty outcome list means nothing was even attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CrdtStoreOutcome {
    Applied,
    /// The batch was this store's, but every row was already held
    /// (a replay) or the batch was empty: nothing new landed.
    AlreadyHeld,
    ForeignTenant,
    ApplyFailed,
}

/// Whether a replicated CRDT delta batch may be announced to the UI as
/// received: only when at least one store actually applied it. A batch
/// every store skipped as another tenant's, already held (a replay or
/// an empty batch), failed to apply, or never saw (no store open /
/// lock unavailable) landed nowhere new and must not be announced as
/// replicated.
pub(crate) fn crdt_delta_should_announce(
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
pub(crate) enum TableStatusStoreOutcome {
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
/// `tabs:changed`): only when the table's unambiguous holder actually
/// applied it. Duplicate holders are refused as `NotApplied`, so they
/// can never manufacture an announcement.
pub(crate) fn table_status_should_announce(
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

/// Whether a replicated KDS event may be announced to the UI
/// (`kds:orders-changed`): only when the ticket's unambiguous holder
/// actually applied it. Duplicate holders are refused as
/// `NotApplied`, so they can never manufacture an announcement.
pub(crate) fn kds_event_should_announce(
    outcomes: impl IntoIterator<Item = KdsStoreOutcome>,
) -> bool {
    outcomes
        .into_iter()
        .any(|outcome| outcome == KdsStoreOutcome::Applied)
}

/// Whether a replicated table-status (status, active_sale_id) pair
/// is one a legitimate producer can mint: a status in the
/// floor-plan vocabulary, occupied exactly when a sale is linked,
/// and a present link in the exact identity shape downstream
/// matching keys on. Core's doors never mint any other shape
/// (occupied is reached only through assign, which links the sale;
/// leaving occupied with a link is refused, freeing is release's
/// job), and core's remote apply writes the pair verbatim judging
/// only the vocabulary -- so an inconsistent pair applied here
/// wedged the floor plan occupied-yet-unopenable or
/// free-yet-owned, and a blank or padded link named no sale a peer
/// holds. The mobile producer refuses to publish the same shapes;
/// this is the receive-side twin, refusing whole rather than
/// inventing a repaired pair no transition committed.
fn table_status_pair_plausible(table: &kasirmu_core::Table) -> bool {
    kasirmu_core::TableStatus::from_str(&table.status).is_some()
        && (table.status == "occupied") == table.active_sale_id.is_some()
        && validate_optional_identity_exact("active_sale_id", table.active_sale_id.as_deref())
            .is_ok()
}

/// Whether a replicated table-claim request may be announced to
/// the UI (`tables:claim-requested`) and re-broadcast to peers:
/// only when it names a table and a requesting terminal in the
/// producer identity shape (matched verbatim downstream, so a
/// blank or padded spelling names nothing a holder can act on)
/// and carries a believable request time. A claim is a request,
/// not a state change, so no tracker or store verdict applies --
/// plausibility is the whole gate, and an implausible claim
/// announces and propagates nothing. Believable means the same
/// bound the lease doors apply: parseable, at or after the stamp
/// floor, and no more than the table-status family's five-minute
/// skew tolerance ahead of this clock -- a far-future claim is
/// not a request anyone minted honestly.
pub(crate) fn table_claim_should_announce(
    claim: &crate::lan_server::TableClaimRequested,
    now_ms: u64,
) -> bool {
    foundation::identity::classify_identity(&claim.table_id).is_ok()
        && foundation::identity::classify_identity(&claim.requester_terminal_id).is_ok()
        && stamp_believable(&claim.requested_at, now_ms)
}

/// Whether a replicated table-family stamp may be believed:
/// parseable, at or after the stamp floor, and no more than the
/// family's five-minute skew tolerance ahead of this clock. The
/// acquire, release, and claim doors all judge by this one bound.
fn stamp_believable(stamp: &str, now_ms: u64) -> bool {
    chrono::DateTime::from_timestamp_millis(now_ms as i64)
        .is_some_and(|now| foundation::timestamp::bounded_stamp_at(stamp, now, 300).is_ok())
}

/// A table-lease transition the tracker accepted, to announce to the UI.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TableLeaseAnnouncement {
    Acquired(crate::lan_server::TableLockAcquired),
    Released(crate::lan_server::TableLockReleased),
}

/// The holder label a lease may carry into the tracker, the UI
/// announcement, and the discovery payload served from the tracker,
/// or `None` when the wire label is garbled.
///
/// `terminal_label` is display-only -- no tracker verdict keys on
/// it, and the UI falls back to `terminal_id` when it is absent --
/// so unlike a garbled stamp or held cart it must not refuse the
/// lease whole: the table would read free while the holder edits.
/// But a present-but-blank/padded/control label is not a name: a
/// whitespace-only label is truthy in the UI, so the conflict
/// warning named an invisible holder staff cannot find, and a
/// control/newline label can forge extra warning text. Drop such
/// labels to absent; interior whitespace ("Waiter Tablet 1") is a
/// legitimate label and survives verbatim. The mobile lease door
/// applies the same rule on its receive and discovery arms.
fn clean_terminal_label(label: Option<String>) -> Option<String> {
    label.filter(|label| {
        validate_optional_identity_exact("terminal_label", Some(label.as_str())).is_ok()
    })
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
pub(crate) fn apply_uplink_table_lease(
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
            // The stamp must parse, like the release gate's
            // `released_at` and the claim gate's `requested_at`:
            // the tracker judges an acquire stamp only for
            // stale-replay ordering and fails open when it cannot
            // parse, so a garbled `acquired_at` installed a live
            // lease that was announced and re-broadcast, and the
            // garbled stamp then sat in the tracker as the lease
            // epoch both ordering guards fail open against -- a
            // replayed prior-epoch claim overwrote the lease and a
            // stale prior-epoch release cleared it. No producer
            // mints a non-RFC-3339 stamp, so refusing whole loses
            // no legitimate claim; a garbled renewal likewise
            // leaves the live lease and its parseable epoch intact.
            // A parseable stamp must also be believable: one far
            // ahead of this clock (or before the stamp floor)
            // installs an epoch the holder's real-stamped renewal
            // and release both lose against, wedging the table to
            // TTL while the announcement, re-broadcast, and
            // discovery payload carry the future stamp -- the
            // bound is the table-status family's five-minute skew
            // tolerance, refused whole like the garbled stamp.
            // Likewise a present held_cart_id, matched verbatim
            // downstream, must name a tab: blank/padded/control
            // refuses whole instead of squatting uncheckably.
            if !stamp_believable(&lock.acquired_at, now_ms)
                || validate_optional_identity_exact("cart", lock.held_cart_id.as_deref()).is_err()
            {
                tracing::warn!(
                    table_id = %lock.table_id,
                    acquired_at = %lock.acquired_at,
                    "refusing a replicated table acquire with an unbelievable stamp or held cart id"
                );
                return None;
            }
            let mut lock = lock.clone();
            lock.terminal_label = clean_terminal_label(lock.terminal_label);
            match trk.try_acquire(lock.clone(), now_ms) {
                Ok(granted) => {
                    // Announce the grant the tracker actually holds,
                    // not the wire ttl: zero defaults and an
                    // over-long ttl clamps in try_acquire, and the
                    // UI counts the announced lease_ttl_ms from
                    // receipt -- announcing the raw value disagreed
                    // with the installed lease in both directions.
                    // The mobile live arm already announces the
                    // granted ttl; this arm must match it.
                    let mut lock = lock;
                    lock.lease_ttl_ms = granted.lease_ttl_ms;
                    Some(TableLeaseAnnouncement::Acquired(lock))
                }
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
            if let Some(released) = release_tracked_lease(&mut trk, rel, now_ms) {
                Some(TableLeaseAnnouncement::Released(released))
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

/// Release the tracked lease a release frame names, holder-checked.
///
/// A claim is keyed by the table id, but the release door carries
/// only the cart/tab id, which the claim named in `held_cart_id`.
/// Producers resolve that to the table when they can, yet publish
/// the cart key when they cannot (a desktop tracker that lost the
/// lease to restart/expiry, a tablet whose claim-key map forgot
/// the table) on the expectation that receivers resolve it there
/// -- the mobile receive arm does. Exact-matching only refused a
/// legitimate holder release as foreign, so it was never announced
/// or re-broadcast and the lease lingered to TTL refusing the
/// next holder meanwhile.
///
/// The cart resolution must name exactly ONE lease of the
/// releasing terminal, and the frame id must not name a live
/// table lease. One terminal can hold the same cart against two
/// tables, where picking the first tracker match would free an
/// arbitrary table in hash order; a foreign cart release must not
/// clear another holder's conflict warning; and `held_cart_id`
/// is wire-supplied, so a peer can claim its own table while
/// naming a victim's table id as its held cart -- reinterpreting
/// its refused foreign release as a cart release would announce
/// `Released` for the victim's table while that lease stays
/// live. An ambiguous, foreign, or colliding frame is refused
/// whole; the leases linger until a table-keyed release or TTL
/// expiry, the safe side.
///
/// The stamp must be believable, like the claim gate's
/// requested_at and the acquire gate's acquired_at: the tracker
/// fails open on an unparseable `released_at` (it proves no
/// stale-replay ordering), so a garbled stamp cleared the live
/// lease and was announced and re-broadcast even though no
/// producer mints a non-RFC-3339 stamp and the frame cannot prove
/// which lease epoch it belongs to. A far-future stamp proves no
/// more -- it passes the tracker's predates-the-lease ordering
/// against every epoch -- and no producer stamps beyond the
/// family's five-minute skew tolerance (a holder whose clock ran
/// that far ahead had its acquire refused whole). Refusing whole
/// leaves the lease to TTL, the same safe side as the cases
/// above.
/// Returns the release to announce -- naming the table that
/// actually freed, which for a cart-keyed frame is the resolved
/// table, not the cart key the frame carried -- or `None` when
/// the frame was refused whole.
fn release_tracked_lease(
    tracker: &mut crate::lan_server::TableLeaseTracker,
    rel: &crate::lan_server::TableLockReleased,
    now_ms: u64,
) -> Option<crate::lan_server::TableLockReleased> {
    if !stamp_believable(&rel.released_at, now_ms) {
        tracing::warn!(
            table_id = %rel.table_id,
            terminal = %rel.terminal_id,
            released_at = %rel.released_at,
            "refusing a replicated table release with an unbelievable stamp"
        );
        return None;
    }
    if tracker.release(rel) {
        return Some(rel.clone());
    }
    let active = tracker.active_leases(now_ms);
    if active.iter().any(|lease| lease.table_id == rel.table_id) {
        // The id names a live table lease the exact release just
        // refused (foreign holder, or a stale-stamped replay):
        // that judgement stands, never reinterpret the frame as
        // a cart id.
        return None;
    }
    let mut matches = active.into_iter().filter(|lease| {
        lease.held_cart_id.as_deref() == Some(rel.table_id.as_str())
            && lease.terminal_id == rel.terminal_id
    });
    let held = matches.next()?;
    if matches.next().is_some() {
        tracing::warn!(
            cart_id = %rel.table_id,
            terminal = %rel.terminal_id,
            "refusing an ambiguous cart-keyed table release matching multiple leases"
        );
        return None;
    }
    let resolved = crate::lan_server::TableLockReleased {
        table_id: held.table_id,
        terminal_id: rel.terminal_id.clone(),
        released_at: rel.released_at.clone(),
    };
    tracker.release(&resolved).then_some(resolved)
}

/// The open stores holding the identity a KDS frame names: the
/// (ticket, line) pair for a bump, the ticket alone for a ready or
/// recall. `OrderPlaced` names no row this shell ingests, so it has
/// no holders and applies nowhere, as before. A store that cannot
/// be opened, locked or read withholds only itself and logs, rather
/// than flattening its read error into "does not hold it" silently.
fn kds_event_holders(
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
