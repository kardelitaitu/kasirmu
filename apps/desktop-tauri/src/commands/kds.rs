//! Kitchen Display System (KDS) commands.
//!
//! IPC surface for the kitchen order queue: list orders, update status,
//! create tickets from completed sales.
//!
//! All KDS commands require `kds:view` or `kds:update` permission.
//!
//! Bodies live in [`kasirmu_bridge::kds`]; each shim borrows a [`BridgeCtx`](kasirmu_bridge::ctx::BridgeCtx) from
//! `AppState` and maps `BridgeError` back to `AppError` variant-for-variant so
//! the wire shape is untouched. The pure topology helpers and the chit printers
//! stay reachable from here (and from the sibling test mount) through `pub use`.
//!
//! kds-sync: the kitchen-transition shims are also the publish seam for the
//! [`kasirmu_lan`] `KdsSyncEvent` LAN protocol (bridge/core must not depend on
//! kasirmu-lan, so the events are published here) and keep
//! [`AppState::kds_queue_cache`](crate::state::AppState::kds_queue_cache) fresh for reconnecting peers.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tauri::{Emitter, State};

use foundation::identity::trimmed_identity_strict_control;
use kasirmu_core::{KdsOrder, session::SessionContext};
use kasirmu_lan::{
    KdsLineItemBumped, KdsOrderPlaced, KdsOrderReady, KdsOrderRecalled, KdsQueueSnapshot,
    KdsQueueTicket, KdsSyncEvent,
};
use serde_json::Value;

use crate::error::AppError;
use crate::state::AppState;

#[allow(unused_imports)] // sibling kds_tests.rs depends on it
use crate::commands::topology::TOPOLOGY_RUNTIME_SETTING_KEY;
#[allow(unused_imports)] // sibling kds_tests.rs depends on it
use kasirmu_core::db::Store;

use kasirmu_bridge::ctx::{BridgeCtx, EventSink};
use kasirmu_bridge::kds::get_kds_order_lines_scoped as bridge_kds_lines;
pub use kasirmu_bridge::kds::{
    KdsChitJob, build_kds_chit_jobs, resolve_runtime_kds_plan, runtime_kds_hardware_targets,
    runtime_kds_target_instances, should_create_kds_tickets, try_auto_print_kds_chit_jobs,
};
use kasirmu_bridge::kds_routing::resolve_kds_targets;

/// Sink view of a shell `AppHandle`, for the two retained helpers below.
///
/// Mirrors the private `TauriEventSink` in `commands/authz.rs`: the extracted
/// bodies emit through [`EventSink`], while these helpers keep their original
/// `Option<&AppHandle>` parameter because it is part of the shell API.
struct HandleSink(tauri::AppHandle);

impl EventSink for HandleSink {
    fn emit(&self, event: &'static str, payload: Value) {
        let _ = self.0.emit(event, payload);
    }
}

fn sink_for(app: Option<&tauri::AppHandle>) -> Option<Arc<dyn EventSink>> {
    app.map(|app| Arc::new(HandleSink(app.clone())) as Arc<dyn EventSink>)
}

// ── kds-sync (LAN multi-terminal state sync) ───────────────────────
//
// `KdsSyncEvent` lives in `kasirmu-lan`, not `kasirmu-core::events`, and neither
// `kasirmu-bridge` nor `kasirmu-core` may depend on `kasirmu-lan` (dependency
// inversion). These shims are the only place both worlds are in scope,
// so publishing is this module's job — this is what the
// `INTEGRATION(kasirmu-lan kds-sync)` notes in `crates/kasirmu-lan/src/lib.rs`
// ask desktop-tauri to do.

/// Publish one KDS sync event on the kernel bus, best-effort.
///
/// The `kds.sync` subscriber registered in `lib.rs` (the LAN forwarder's
/// `kds_sync_handler`) serialises it and fans it out to connected KDS
/// peers with station filtering. A bus failure is logged and swallowed:
/// an already-committed kitchen transition must never turn into a failed
/// command response because the LAN side hiccuped.
async fn publish_kds_sync(state: &AppState, event: KdsSyncEvent) {
    if let Err(e) = state.kernel.lock().await.event_bus().publish(&event) {
        tracing::warn!(error = %e, "kds.sync publish failed");
    }
}

/// Rebuild [`AppState::kds_queue_cache`] from the live active queue.
///
/// The cache is what the LAN `KdsQueueProvider` serves (synchronously,
/// inside the per-peer accept task) to a reconnecting KDS peer as the
/// `active_queue` of its discovery response, so it must be refreshed
/// after every transition this terminal performs.
///
/// Borrow ordering is the point of the shape: every bridge call is
/// awaited into owned locals first (queue rows, per-order lines, per-
/// order stations from `resolve_kds_targets`), and only then is the
/// `std::sync::RwLock` write guard taken — held for the pointer swap
/// alone, never across an `.await`, and never touching the async DB
/// mutex the provider must not see.
///
/// Best-effort like the publish: any failure is logged and leaves the
/// previous snapshot in place.
async fn refresh_kds_queue_cache(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    cache: &Arc<std::sync::RwLock<KdsQueueSnapshot>>,
    dirty_order_id: Option<&str>,
) {
    let orders = match kasirmu_bridge::kds::get_kds_queue_scoped(ctx, session_token, None).await {
        Ok(orders) => orders,
        Err(e) => {
            tracing::warn!(error = %e, "kds-sync cache refresh: active-queue query failed");
            return;
        }
    };

    let session = ctx.resolve_session(session_token).ok();
    let (mut cached_tickets, mut foreign) =
        partition_cached_kds_tickets(cache, session.as_ref(), &orders);
    let mut tickets = Vec::with_capacity(orders.len());
    for order in orders {
        let (line_items, stations) = if dirty_order_id != Some(&order.id)
            && let Some(cached) = cached_tickets.remove(&order.id)
        {
            cached
        } else {
            // A failed line or station read refuses the whole refresh:
            // publishing the ticket line-less, or with empty stations
            // (the broadcast fallback), would degrade the snapshot for
            // every reconnecting peer, so the previous one stays.
            let Ok(line_items) = bridge_kds_lines(ctx, session_token, &order.id).await else {
                tracing::warn!(order_id = %order.id, "kds-sync line read failed");
                return;
            };
            let Ok(stations) = resolve_kds_targets(ctx, session_token, &order.id).await else {
                tracing::warn!(order_id = %order.id, "kds-sync station read failed");
                return;
            };
            (line_items, stations)
        };

        tickets.push(KdsQueueTicket {
            order,
            line_items,
            stations,
        });
    }
    // Carry the foreign tickets over, unless one shares a line id
    // with a live ticket: that is the ambiguous shape the rebuild
    // refuses, and dropping the foreign copy publishes a clean
    // snapshot where refusing would keep the ambiguous previous one.
    let mut live = HashSet::new();
    for ticket in &tickets {
        live.extend(ticket.line_items.iter().map(|i| &i.id));
    }
    foreign.retain(|f| f.line_items.iter().all(|i| !live.contains(&i.id)));
    tickets.extend(foreign);
    // A malformed ticket/line/station identity refuses the whole
    // refresh, as in the setup_lan rebuild: ids are producer-minted
    // and matched verbatim downstream, so a blank or padded spelling
    // names nothing a peer bump/recall or scoped subscription can
    // exact-match. Publishing it would strand the ticket instead of
    // keeping the last trustworthy snapshot (implausible line_position too).
    if tickets
        .iter()
        .any(|ticket| !crate::setup_lan::kds_snapshot_ticket_plausible(ticket))
    {
        tracing::warn!(
            "kds-sync cache refresh: malformed identity or implausible line position; keeping previous snapshot"
        );
        return;
    }
    let snapshot = KdsQueueSnapshot {
        generated_at: chrono::Utc::now().to_rfc3339(),
        tickets,
    };
    // Recover a poisoned guard instead of discarding the rebuild: the
    // snapshot is replaced whole, so no half-written state survives,
    // while discarding wedged the cache -- the LAN provider serves a
    // poisoned read as an empty queue. Clearing the poison under the
    // write guard heals that read path with the swap.
    let mut guard = cache.write().unwrap_or_else(|poisoned| {
        tracing::warn!("kds-sync cache refresh: snapshot lock poisoned; recovering guard");
        poisoned.into_inner()
    });
    *guard = snapshot;
    cache.clear_poison();
}

/// Phase 1 of [`refresh_kds_queue_cache`]: split the previous snapshot
/// into reusable rows for this session's orders and foreign tickets to
/// carry over (see the O-H16 note inside).
fn partition_cached_kds_tickets(
    cache: &Arc<std::sync::RwLock<KdsQueueSnapshot>>,
    session: Option<&SessionContext>,
    orders: &[KdsOrder],
) -> (
    HashMap<String, (Vec<kasirmu_core::KdsLineItem>, Vec<String>)>,
    Vec<KdsQueueTicket>,
) {
    // O-H16: Re-use cached line items and station routing for unchanged orders.
    // Each status transition or line bump only fetches what actually changed,
    // avoiding O(active tickets) awaited bridge round-trips on every keystroke.
    // An ambiguous cache entry is a miss, never a reuse: the snapshot
    // is shared with the setup_lan rebuild, which appends tickets
    // across every open store, so the same ticket id can appear twice
    // (a plain collect would silently keep the last store's lines and
    // routing), a cached ticket can carry one line id twice, and a
    // line can sit on a ticket it does not belong to (foreign
    // kds_order_id, or the same line id resident on two tickets) --
    // a peer bump/recall would name two rows or steal the line from
    // its real ticket. Every such shape is dropped here (both
    // carriers, for a resident-elsewhere line) and re-read from this
    // store below, so the snapshot carries only live rows. An
    // implausible cached ticket (malformed line/station identity,
    // negative or duplicated line_position) is a miss for the same
    // reason: reusing it would fail the final plausibility check,
    // keep the poisoned snapshot, and refuse every later refresh
    // for that unchanged order forever, while a live re-read heals
    // it -- and a genuinely implausible live read still refuses.
    // This refresh reads only the session's store and instance, but
    // the snapshot it replaces is the setup_lan rebuild's: every
    // active ticket in every open store, no instance filter. A
    // cached ticket this session cannot see (another instance's
    // target, another store's row) is foreign, not served, so it is
    // carried over below instead of evicted -- a peer for that
    // instance/store reconnecting after a local transition must
    // still be served its ticket. Only this session's own tickets
    // leave by leaving the scoped queue. An unresolvable session
    // preserves nothing, exactly the old replace-whole behaviour.
    let mut foreign = Vec::new();
    let mut cached_tickets: HashMap<_, _> = HashMap::new();
    if let Ok(guard) = cache.read() {
        let (mut ambiguous, mut owners) = (HashSet::new(), HashMap::new());
        for ticket in &guard.tickets {
            let oid = ticket.order.id.as_str();
            let mut bad = ambiguous.contains(oid)
                || cached_tickets.contains_key(oid)
                || !crate::setup_lan::kds_snapshot_ticket_plausible(ticket);
            for item in &ticket.line_items {
                bad |= item.kds_order_id != oid;
                if let Some(owner) = owners.insert(item.id.as_str(), oid) {
                    cached_tickets.remove(owner);
                    ambiguous.insert(owner);
                    bad = true;
                }
            }
            if bad {
                cached_tickets.remove(oid);
                ambiguous.insert(oid);
            } else if session.is_some_and(|s| {
                matches!(&ticket.order.target_instance_id, Some(t) if t != &s.instance_id)
                    || matches!(&ticket.order.store_id, Some(st) if st != &s.store_id)
            }) {
                // Foreign tickets are never a reuse source for this
                // session's orders (a same-id foreign ticket would
                // lend another store's lines), and one whose id this
                // queue also carries is ambiguous, so it drops.
                foreign.extend((!orders.iter().any(|o| o.id == oid)).then(|| ticket.clone()));
            } else {
                let rows = (ticket.line_items.clone(), ticket.stations.clone());
                cached_tickets.insert(ticket.order.id.clone(), rows);
            }
        }
    }

    (cached_tickets, foreign)
}

/// List KDS orders for the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn list_kds_orders_scoped(
    session_token: String,
    status: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<KdsOrder>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::kds::list_kds_orders_scoped(&ctx, &session_token, status)
        .await
        .map_err(Into::into)
}

/// Get the kitchen queue for the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn get_kds_queue_scoped(
    session_token: String,
    kds_zone: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<KdsOrder>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::kds::get_kds_queue_scoped(&ctx, &session_token, kds_zone)
        .await
        .map_err(Into::into)
}

/// Update the items on a KDS order in the store resolved from a session token. ADR #7.
///
/// kds-sync: the replacement refreshes the queue cache with this order
/// dirty, like every other committed kitchen transition here — without
/// it a reconnecting peer was served the pre-replacement summary, count
/// and line rows until some later transition happened to refresh.
#[tauri::command]
#[specta::specta]
pub async fn update_kds_order_items_scoped(
    session_token: String,
    args: kasirmu_core::UpdateKdsOrderItemsInput,
    state: State<'_, AppState>,
) -> Result<KdsOrder, AppError> {
    let cache = state.kds_queue_cache.clone();
    let ctx = state.bridge_ctx();
    let order =
        kasirmu_bridge::kds::update_kds_order_items_scoped(&ctx, &session_token, args).await?;
    refresh_kds_queue_cache(&ctx, &session_token, &cache, Some(&order.id)).await;
    Ok(order)
}

/// Update a KDS order's status in the store resolved from a session token. ADR #7.
///
/// kds-sync: a committed transition to `ready` publishes
/// [`KdsSyncEvent::OrderReady`]; a move back to `preparing`/`pending`
/// publishes [`KdsSyncEvent::Recalled`] (the recall-to status rides in
/// the event). Every other status change is silent but still refreshes
/// the queue cache, since served/cancelled tickets leave the snapshot.
#[tauri::command]
#[specta::specta]
pub async fn update_kds_status_scoped(
    session_token: String,
    id: String,
    status: String,
    state: State<'_, AppState>,
) -> Result<KdsOrder, AppError> {
    let cache = state.kds_queue_cache.clone();
    let ctx = state.bridge_ctx();
    let order =
        kasirmu_bridge::kds::update_kds_status_scoped(&ctx, &session_token, &id, &status).await?;
    if matches!(order.status.as_str(), "ready" | "preparing" | "pending") {
        // All bridge awaits complete before the kernel lock is taken.
        let stations = resolve_kds_targets(&ctx, &session_token, &order.id)
            .await
            .unwrap_or_default();
        // Normalise the cached identity like the table-lease doors:
        // the cache can hold a legacy provisioning row verbatim, and
        // peers bind the claimed bumper exactly, so a padded spelling
        // names no bound terminal while blank/garbled is absent.
        let bumped_by = trimmed_identity_strict_control(ctx.terminal_id().await);
        let occurred_at = chrono::Utc::now().to_rfc3339();
        let event = if order.status == "ready" {
            KdsSyncEvent::OrderReady(KdsOrderReady {
                kds_order_id: order.id.clone(),
                sale_id: order.sale_id.clone(),
                stations,
                display_number: order.display_number,
                ready_at: order.ready_at.clone(),
                bumped_by,
                occurred_at,
            })
        } else {
            KdsSyncEvent::Recalled(KdsOrderRecalled {
                kds_order_id: order.id.clone(),
                sale_id: order.sale_id.clone(),
                line_item_id: None,
                stations,
                recall_to: order.status.clone(),
                reason: None,
                occurred_at,
            })
        };
        publish_kds_sync(&state, event).await;
    }
    refresh_kds_queue_cache(&ctx, &session_token, &cache, None).await;
    Ok(order)
}

/// Create KDS orders in the store resolved from a session token. ADR #7.
///
/// Passes the session's `store_id` so the KDS order carries store identity
/// for defense-in-depth filtering on KDS tablets (ADR #8). Returns one
/// KDS order per kitchen zone; an empty vec when no restaurant items exist.
///
/// kds-sync: every ticket created by the fan-out publishes its own
/// [`KdsSyncEvent::OrderPlaced`] (stations from `resolve_kds_targets`,
/// line items re-read so peers get the structured rows), then the queue
/// cache is refreshed once for the whole batch.
#[tauri::command]
#[specta::specta]
pub async fn create_kds_order_from_sale_scoped(
    session_token: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<KdsOrder>, AppError> {
    let cache = state.kds_queue_cache.clone();
    let ctx = state.bridge_ctx();
    let orders =
        kasirmu_bridge::kds::create_kds_order_from_sale_scoped(&ctx, &session_token, &sale_id)
            .await?;
    if !orders.is_empty() {
        for order in &orders {
            let stations = resolve_kds_targets(&ctx, &session_token, &order.id)
                .await
                .unwrap_or_default();
            let items = bridge_kds_lines(&ctx, &session_token, &order.id)
                .await
                .unwrap_or_default();
            let event = KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
                kds_order_id: order.id.clone(),
                sale_id: order.sale_id.clone(),
                store_id: order.store_id.clone(),
                stations,
                display_number: order.display_number,
                table_number: order.table_number.clone(),
                ticket_prefix: order.ticket_prefix.clone(),
                items,
                notes: order.notes.clone(),
                priority: order.priority,
                occurred_at: chrono::Utc::now().to_rfc3339(),
            });
            publish_kds_sync(&state, event).await;
        }
        refresh_kds_queue_cache(&ctx, &session_token, &cache, None).await;
    }
    Ok(orders)
}

/// Get a KDS order from the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn get_kds_order_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<KdsOrder>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::kds::get_kds_order_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

/// Print a kitchen chit for a single KDS order.
///
/// Tries the "kitchen" printer first; falls back to the "default"
/// receipt printer. Silently skips when no printer is registered
/// (the kitchen may not have a dedicated printer).
///
/// Returns `true` when the chit was printed, `false` when skipped.
pub async fn print_kds_chit_for_order(
    order: &KdsOrder,
    registry: &kasirmu_hal::DriverRegistry,
    app: Option<&tauri::AppHandle>,
) -> bool {
    let sink = sink_for(app);
    kasirmu_bridge::kds::print_kds_chit_for_order(order, registry, sink.as_ref()).await
}

/// Print a kitchen chit for a specific KDS order by ID (scoped - ADR #7).
///
/// Useful for manual re-print from the KDS screen when a chit was lost
/// or damaged. Returns`true` if the chit was printed, `false` if the
/// order was not found or no printer was available.
#[tauri::command]
#[specta::specta]
pub async fn print_kds_chit_scoped(
    session_token: String,
    order_id: String,
    state: State<'_, AppState>,
) -> Result<bool, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::kds::print_kds_chit_scoped(&ctx, &session_token, &order_id)
        .await
        .map_err(Into::into)
}

// ── KDS line items ─────────────────────────────────────

/// Get all line items for a KDS order (scoped - ADR #7).
///
/// Returns structured line items with course and modifier data,
/// ordered by course priority then line position.
#[tauri::command]
#[specta::specta]
pub async fn get_kds_order_lines_scoped(
    session_token: String,
    order_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<kasirmu_core::KdsLineItem>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::kds::get_kds_order_lines_scoped(&ctx, &session_token, &order_id)
        .await
        .map_err(Into::into)
}

/// Update the status of a single KDS line item in the store resolved
/// from a session token. ADR #7.
///
/// Returns the updated line item with the new status and timestamp.
///
/// kds-sync: publishes [`KdsSyncEvent::LineItemBumped`] for the committed
/// bump. The event carries the parent order's `sale_id`, so when the
/// parent order cannot be resolved the publish is skipped with a warning
/// (never emit a bump the peers cannot attribute) — the cache refresh
/// still runs, and the command itself always reports the update.
#[tauri::command]
#[specta::specta]
pub async fn update_kds_line_item_status_scoped(
    session_token: String,
    item_id: String,
    status: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::KdsLineItem, AppError> {
    let cache = state.kds_queue_cache.clone();
    let ctx = state.bridge_ctx();
    let item = kasirmu_bridge::kds::update_kds_line_item_status_scoped(
        &ctx,
        &session_token,
        &item_id,
        &status,
    )
    .await?;
    let stations = resolve_kds_targets(&ctx, &session_token, &item.kds_order_id)
        .await
        .unwrap_or_default();
    match kasirmu_bridge::kds::get_kds_order_scoped(&ctx, &session_token, &item.kds_order_id).await
    {
        Ok(Some(parent)) => {
            let event = KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
                kds_order_id: item.kds_order_id.clone(),
                sale_id: parent.sale_id,
                line_item_id: item.id.clone(),
                stations,
                to_status: item.item_status.clone(),
                bumped_by: trimmed_identity_strict_control(ctx.terminal_id().await),
                occurred_at: chrono::Utc::now().to_rfc3339(),
            });
            publish_kds_sync(&state, event).await;
        }
        Ok(None) => tracing::warn!(
            kds_order_id = %item.kds_order_id,
            "kds.sync line_item_bumped skipped: parent order not found"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            kds_order_id = %item.kds_order_id,
            "kds.sync line_item_bumped skipped: parent order lookup failed"
        ),
    }
    refresh_kds_queue_cache(&ctx, &session_token, &cache, Some(&item.kds_order_id)).await;
    Ok(item)
}

/// Try to print kitchen chits for every order in the slice.
///
/// Best-effort: logs failures but does not return errors.
/// Called automatically after KDS order creation.
///
/// Takes owned clones of registry and app so the caller can drop any
/// Tauri state borrows before the first `.await`.
pub async fn try_auto_print_kds_chits(
    orders: &[KdsOrder],
    registry: &kasirmu_hal::DriverRegistry,
    app: Option<&tauri::AppHandle>,
) {
    let sink = sink_for(app);
    kasirmu_bridge::kds::try_auto_print_kds_chits(orders, registry, sink.as_ref()).await;
}

#[cfg(test)]
#[path = "kds_lan_live_tests.rs"]
mod kds_lan_live_tests;

#[cfg(test)]
#[path = "kds_tests.rs"]
mod tests;
