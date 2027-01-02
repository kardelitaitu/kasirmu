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

use std::collections::HashSet;
use std::sync::Arc;

use tauri::{Emitter, State};

use foundation::identity::trimmed_identity_strict_control;
use kasirmu_core::KdsOrder;
use kasirmu_lan::{
    KdsLineItemBumped, KdsOrderPlaced, KdsOrderReady, KdsOrderRecalled, KdsQueueSnapshot,
    KdsQueueTicket, KdsSyncEvent,
};
use serde_json::Value;

use crate::error::AppError;
use crate::state::AppState;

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

/// Normalise one identity a published frame carries, or refuse the
/// frame: peers exact-match ticket/sale/line/station/store
/// identities, so a legacy row holding a padded spelling published
/// a frame no peer could match while the local transition answered
/// Ok, and a blank/garbled identity names nothing a peer holds.
/// Padding is repaired by trimming, exactly as the `bumped_by`
/// cache identity already is; blank/garbled publishes nothing.
fn carried_identity(value: &str) -> Option<String> {
    trimmed_identity_strict_control(Some(value.to_owned()))
}

/// [`carried_identity`] over the station routing list. A malformed
/// entry refuses the whole frame rather than being dropped:
/// dropping every entry would turn a routed ticket into a
/// broadcast (empty stations), widening its audience. So does a
/// FAILED station read (`None`): empty stations is the broadcast
/// spelling, so a read failure folded to `vec![]` widened a routed
/// ticket to every station. Only a successful read may carry the
/// empty list that legitimately means broadcast.
fn carried_stations(stations: Option<Vec<String>>) -> Option<Vec<String>> {
    stations?.iter().map(|s| carried_identity(s)).collect()
}

/// [`carried_identity`] for an optional identity: absent stays
/// absent (legitimate), present-but-blank/garbled refuses the
/// frame instead of reading as absent.
fn carried_optional_identity(value: &Option<String>) -> Option<Option<String>> {
    match value {
        None => Some(None),
        Some(value) => carried_identity(value).map(Some),
    }
}

/// Build the status frame for a committed transition, or `None`
/// when a carried identity is blank/garbled (see
/// [`carried_identity`]) or the resulting status has no frame:
/// ready gets its own event, preparing/pending are recalls, and
/// every other spelling (served/cancelled, which publish nothing
/// by contract, or an unknown/blank/padded legacy spelling)
/// publishes nothing rather than a recall carrying it as
/// `recall_to` -- a frame every gated peer refuses whole, and an
/// ungated peer would cancel or serve a live ticket on. The seam
/// judges itself, like the mobile status uplink, instead of
/// relying on the caller to pre-filter. The ready frame's
/// informational fields get the believability judgement the placed/discovered doors apply:
/// a non-positive `display_number` (daily counter from 1, or
/// `None` legacy) and a blank, garbled, pre-floor, or far-future
/// `ready_at` publish as absent rather than verbatim -- shapes
/// every other KDS door refuses as implausible must not leave
/// this producer for a consumer to trust -- while the transition
/// itself still reaches peers, who apply it by ticket identity.
/// A believable stamp publishes in the canonical spelling peers
/// store and compare as text, not an offset spelling that sorts
/// on the wrong side. `bumped_by` is judged here too, like the
/// line-bump builder: padding publishes trimmed and a blank or
/// garbled claim absent, rather than verbatim into a frame the
/// identity-binding gate refuses whole. So is `occurred_at`,
/// with the required-stamp outcome: it has no absent spelling,
/// recall peers refuse an unbelievable one whole (it is the
/// stale-recall guard input) and ready replays order against
/// the snapshot `generated_at` as text, so a blank, padded,
/// garbled, pre-floor, or far-future stamp publishes nothing
/// and a believable one publishes canonical, not an offset
/// spelling that sorts on the wrong side.
fn kds_status_event(
    order: &KdsOrder,
    stations: Option<Vec<String>>,
    bumped_by: Option<String>,
    occurred_at: String,
) -> Option<KdsSyncEvent> {
    let kds_order_id = carried_identity(&order.id)?;
    let sale_id = carried_identity(&order.sale_id)?;
    let stations = carried_stations(stations)?;
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    Some(match order.status.as_str() {
        "ready" => KdsSyncEvent::OrderReady(KdsOrderReady {
            kds_order_id,
            sale_id,
            stations,
            display_number: order.display_number.filter(|n| *n >= 1),
            ready_at: order
                .ready_at
                .as_deref()
                .filter(|stamp| !stamp.trim().is_empty())
                .and_then(|stamp| foundation::timestamp::bounded_stamp(stamp).ok()),
            bumped_by: trimmed_identity_strict_control(bumped_by),
            occurred_at,
        }),
        "preparing" | "pending" => KdsSyncEvent::Recalled(KdsOrderRecalled {
            kds_order_id,
            sale_id,
            line_item_id: None,
            stations,
            recall_to: order.status.clone(),
            reason: None,
            occurred_at,
        }),
        _ => return None,
    })
}

/// Build the placed frame for a created ticket, or `None` when a
/// carried identity is blank/garbled. The line rows peers ingest
/// verbatim get the same normalisation, and a line naming another
/// ticket after normalisation refuses the frame whole, as peer
/// ingest does. So does every other shape peer ingest refuses
/// whole -- no lines (a failed line read reached here as an empty
/// vec), impossible quantities, one line id or position carried
/// twice, a negative position, a non-positive display number, an
/// unbelievable line stamp, a whitespace-only/padded/ASCII-
/// lowercase `ticket_prefix` (stamped trimmed/ASCII-uppercased,
/// blank as the empty sentinel), a line not in `pending`, a
/// blank/padded/legacy-spelled (`drinks`) line `course`, a
/// blank/padded/over-255-character line `display_name`, or a
/// blank `table_number`
/// (copied from the bound tables row, or `None` for takeaway;
/// padded names publish verbatim, as table doors store them
/// untrimmed) -- because publishing such a frame
/// reported success here while the ticket never landed there.
/// Believable line stamps publish in the canonical spelling peer
/// ingest stores, like the trimmed identities above. So does
/// `occurred_at`, with the required-stamp outcome like the status
/// frame: peer ingest refuses an unbelievable one whole (it
/// becomes `received_at`, ordered as text), so blank, padded,
/// garbled, pre-floor, or far-future publishes nothing and a
/// believable one publishes canonical, not an offset spelling.
fn kds_placed_event(
    order: &KdsOrder,
    stations: Option<Vec<String>>,
    mut items: Vec<kasirmu_core::KdsLineItem>,
    occurred_at: String,
) -> Option<KdsSyncEvent> {
    if placed_header_refused(order, items.is_empty()) {
        return None;
    }
    let kds_order_id = carried_identity(&order.id)?;
    let sale_id = carried_identity(&order.sale_id)?;
    let store_id = carried_optional_identity(&order.store_id)?;
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    let stations = carried_stations(stations)?;
    let mut line_ids = HashSet::with_capacity(items.len());
    let mut line_positions = HashSet::with_capacity(items.len());
    let mut quantity_sum = 0i64;
    for item in &mut items {
        let qty = normalize_placed_line(item, &kds_order_id, &mut line_ids, &mut line_positions)?;
        quantity_sum = quantity_sum.checked_add(qty)?;
    }
    if quantity_sum < 1 {
        return None;
    }
    Some(KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
        kds_order_id,
        sale_id,
        store_id,
        stations,
        display_number: order.display_number,
        table_number: order.table_number.clone(),
        ticket_prefix: order.ticket_prefix.clone(),
        items,
        notes: order.notes.clone(),
        priority: order.priority,
        occurred_at,
    }))
}

/// Header-shape refusal for [`kds_placed_event`], extracted for
/// RS-R1000 complexity: no lines, a non-positive display number, a
/// whitespace-only/padded/ASCII-lowercase `ticket_prefix`, or a
/// blank `table_number` publish nothing.
fn placed_header_refused(order: &KdsOrder, items_empty: bool) -> bool {
    items_empty
        || order.display_number.is_some_and(|n| n < 1)
        || order.ticket_prefix.trim() != order.ticket_prefix
        || order.ticket_prefix.to_ascii_uppercase() != order.ticket_prefix
        || order
            .table_number
            .as_deref()
            .is_some_and(|table| table.trim().is_empty())
}

/// Normalise one carried line of [`kds_placed_event`] in place, or
/// `None` when peer ingest would refuse the frame whole over it:
/// a line naming another ticket, a line not in `pending`, a
/// blank/padded/legacy-spelled (`drinks`) `course`, a
/// blank/padded/over-255-character `display_name`, an impossible
/// quantity, a negative position, one line id or position carried
/// twice, or an unbelievable line stamp. Returns the line quantity
/// for the caller's checked sum. Extracted for RS-R1000 complexity.
fn normalize_placed_line(
    item: &mut kasirmu_core::KdsLineItem,
    kds_order_id: &str,
    line_ids: &mut HashSet<String>,
    line_positions: &mut HashSet<i64>,
) -> Option<i64> {
    item.id = carried_identity(&item.id)?;
    item.kds_order_id = carried_identity(&item.kds_order_id)?;
    item.sku = carried_identity(&item.sku)?;
    if placed_line_refused(item, kds_order_id, line_ids, line_positions) {
        return None;
    }
    item.created_at = foundation::timestamp::bounded_stamp(&item.created_at).ok()?;
    for stamp in [
        &mut item.started_at,
        &mut item.ready_at,
        &mut item.served_at,
    ] {
        if let Some(value) = stamp.as_deref().filter(|v| !v.trim().is_empty()) {
            *stamp = Some(foundation::timestamp::bounded_stamp(value).ok()?);
        }
    }
    Some(item.qty)
}

/// The refusal predicate of [`normalize_placed_line`], split out so
/// neither half carries the whole RS-R1000 complexity. The id and
/// position inserts happen here, in the same order as before, so a
/// refused line still consumes its id/position slots exactly as the
/// inline form did.
fn placed_line_refused(
    item: &kasirmu_core::KdsLineItem,
    kds_order_id: &str,
    line_ids: &mut HashSet<String>,
    line_positions: &mut HashSet<i64>,
) -> bool {
    item.kds_order_id != kds_order_id
        || item.item_status != "pending"
        || item.course.as_deref().is_some_and(|course| {
            course.trim().is_empty() || course.trim() != course || course == "drinks"
        })
        || item.display_name.trim().is_empty()
        || item.display_name.trim() != item.display_name
        || item.display_name.chars().count() > 255
        || item.qty < 1
        || item.line_position < 0
        || !line_ids.insert(item.id.clone())
        || !line_positions.insert(item.line_position)
}

/// Build the line-bump frame, or `None` when a carried identity is
/// blank/garbled: an unattributable bump publishes nothing, the
/// same rule as a missing parent order. The bump target is judged
/// like the mobile line-bump uplink: core line writer mints only
/// the `KdsStatus` vocabulary and every peer receive door refuses
/// anything else, so an unknown, blank, padded, or garbled
/// `item_status` publishes nothing rather than a frame every peer
/// refuses while the local bump answers Ok. `bumped_by` is judged
/// here too, not only at the producer: peers bind the claimed
/// bumper exactly, so padding publishes trimmed and a blank or
/// garbled claim publishes absent (the bump still goes out
/// unattributed) rather than verbatim into a refused frame. So
/// is `occurred_at`, with the required-stamp outcome like the
/// status and placed frames: it has no absent spelling and
/// reconnect consumers order replayed events against the
/// snapshot `generated_at` as text, so a blank, padded,
/// garbled, pre-floor, or far-future stamp publishes nothing
/// and a believable one publishes canonical, not an offset
/// spelling that sorts on the wrong side.
fn kds_line_bumped_event(
    item: &kasirmu_core::KdsLineItem,
    sale_id: &str,
    stations: Option<Vec<String>>,
    bumped_by: Option<String>,
    occurred_at: String,
) -> Option<KdsSyncEvent> {
    kasirmu_core::KdsStatus::from_str(&item.item_status)?;
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    Some(KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
        kds_order_id: carried_identity(&item.kds_order_id)?,
        sale_id: carried_identity(sale_id)?,
        line_item_id: carried_identity(&item.id)?,
        stations: carried_stations(stations)?,
        to_status: item.item_status.clone(),
        bumped_by: trimmed_identity_strict_control(bumped_by),
        occurred_at,
    }))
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

    // O-H16: reuse cached line items and station routing for
    // unchanged orders, carrying foreign tickets over: the scan in
    // kds_cache classifies the shared snapshot (ambiguous or
    // implausible entries are misses re-read live below, so a
    // poisoned cache entry heals instead of wedging every later
    // refresh, while a genuinely implausible live read still
    // refuses at the plausibility check below).
    let session = ctx.resolve_session(session_token).ok();
    let (mut cached_tickets, mut foreign) =
        crate::kds_cache::scan_cached_kds_snapshot(cache, session.as_ref(), &orders);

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
    // while discarding wedged the cache for the session. Clearing the
    // poison under the write guard heals the lock with the swap.
    let mut guard = cache.write().unwrap_or_else(|poisoned| {
        tracing::warn!("kds-sync cache refresh: snapshot lock poisoned; recovering guard");
        poisoned.into_inner()
    });
    *guard = snapshot;
    cache.clear_poison();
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
            .ok();
        // Normalise the cached identity like the table-lease doors:
        // the cache can hold a legacy provisioning row verbatim, and
        // peers bind the claimed bumper exactly, so a padded spelling
        // names no bound terminal while blank/garbled is absent.
        let bumped_by = trimmed_identity_strict_control(ctx.terminal_id().await);
        let occurred_at = chrono::Utc::now().to_rfc3339();
        match kds_status_event(&order, stations, bumped_by, occurred_at) {
            Some(event) => publish_kds_sync(&state, event).await,
            None => tracing::warn!(
                kds_order_id = %order.id,
                "kds.sync status frame skipped: station read failed or blank/garbled carried identity"
            ),
        }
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
                .ok();
            let items = bridge_kds_lines(&ctx, &session_token, &order.id)
                .await
                .unwrap_or_default();
            match kds_placed_event(order, stations, items, chrono::Utc::now().to_rfc3339()) {
                Some(event) => publish_kds_sync(&state, event).await,
                None => tracing::warn!(
                    kds_order_id = %order.id,
                    "kds.sync order_placed skipped: station read failed, blank/garbled carried identity, or implausible ticket shape"
                ),
            }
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
        .ok();
    match kasirmu_bridge::kds::get_kds_order_scoped(&ctx, &session_token, &item.kds_order_id).await
    {
        Ok(Some(parent)) => {
            let bumped_by = trimmed_identity_strict_control(ctx.terminal_id().await);
            match kds_line_bumped_event(
                &item,
                &parent.sale_id,
                stations,
                bumped_by,
                chrono::Utc::now().to_rfc3339(),
            ) {
                Some(event) => publish_kds_sync(&state, event).await,
                None => tracing::warn!(
                    kds_order_id = %item.kds_order_id,
                    "kds.sync line_item_bumped skipped: station read failed or blank/garbled carried identity"
                ),
            }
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
