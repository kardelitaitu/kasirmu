//! Kitchen Display System (KDS) command doors.
//!
//! Every KDS command requires `kds:view` or `kds:update`, authorized against the
//! global identity DB through [`BridgeCtx::require_session_permission`](crate::ctx::BridgeCtx::require_session_permission) (ADR #7).
//!
//! The service bodies moved to `modules_kitchen` (2026-12-30): runtime-plan
//! routing, chit printing and the order reads/writes live there, below the
//! bridge and above `kasirmu-core`. What stays here is the door layer —
//! session resolution, the permission gate, store-DB opening, the
//! `kds:orders-changed` / `kds:chit-printed` UI pushes through
//! [`BridgeCtx::emitter`](crate::ctx::BridgeCtx::emitter) (`None` = silent
//! no-op), and rebuilding the exact [`BridgeError`](crate::error::BridgeError) arms from
//! `modules_kitchen::KitchenError`.

use std::sync::Arc;

use kasirmu_core::KdsOrder;
use kasirmu_core::permissions;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ctx::{BridgeCtx, EventSink};
use crate::error::BridgeError;

/// Payload of the `kds:orders-changed` UI event: a bare refetch signal.
/// Transparent over `()` so it serializes as JSON `null`, byte-identical
/// to every existing `sink.emit("kds:orders-changed", Value::Null)` site;
/// the shells wrap it in a `tauri_specta::Event` newtype (the bridge is
/// tauri-free and cannot name that trait).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(transparent)]
pub struct KdsOrdersChanged(pub ());

/// Payload of the `kds:course-fired` UI event, as the front end reads it.
/// The LAN frame that produces this event is forwarded raw today and may
/// carry further fields; this type names only the two the UI consumes
/// (`useKdsRealtime`), both optional, so a frame missing either still
/// deserializes. `display_number` crosses as TS `number` (safe-integer
/// bound, same rule as pilot money fields).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct KdsCourseFired {
    /// Course that was fired (e.g. "main"), when the frame names one.
    #[serde(default)]
    pub course: Option<String>,
    /// Display number of the order whose course fired, when present.
    #[serde(default)]
    pub display_number: Option<u64>,
}

/// Runtime-plan routing and chit-job planning, owned by
/// `modules_kitchen::runtime_plan` since 2026-12-30; re-exported so
/// shell paths stay unchanged.
pub use modules_kitchen::runtime_plan::{
    KdsChitJob, TOPOLOGY_RUNTIME_SETTING_KEY, build_kds_chit_jobs, runtime_kds_hardware_targets,
    runtime_kds_target_instances, should_create_kds_tickets,
};

/// Read the compiled runtime topology plan for a store from the global DB.
///
/// Returns `Ok(None)` when the store has no runtime plan (legacy path).
///
/// # Errors
///
/// Returns [`BridgeError::Core`] on DB errors and [`BridgeError::Internal`] when
/// the stored JSON cannot be parsed.
pub fn resolve_runtime_kds_plan(
    conn: &rusqlite::Connection,
    store_id: &str,
) -> Result<Option<Value>, BridgeError> {
    Ok(modules_kitchen::runtime_plan::resolve_runtime_kds_plan(
        conn, store_id,
    )?)
}

/// Adapt the bridge event sink into the kitchen module's chit-printed
/// callback, preserving the exact `kds:chit-printed` payload.
fn chit_printed_callback(
    emitter: Option<&Arc<dyn EventSink>>,
) -> Option<Box<modules_kitchen::chit::ChitPrintedCallback<'static>>> {
    emitter.map(|sink| {
        let sink = sink.clone();
        Box::new(move |order: &KdsOrder, target_instance_id: Option<&str>| {
            sink.emit(
                "kds:chit-printed",
                serde_json::json!({
                    "orderId": order.id,
                    "displayNumber": order.display_number,
                    "targetInstanceId": target_instance_id,
                }),
            );
        }) as Box<modules_kitchen::chit::ChitPrintedCallback<'static>>
    })
}

/// Print a kitchen chit for a single KDS order (kitchen/default
/// printer fallback; silently skips with no printer registered).
pub async fn print_kds_chit_for_order(
    order: &KdsOrder,
    registry: &kasirmu_hal::DriverRegistry,
    emitter: Option<&Arc<dyn EventSink>>,
) -> bool {
    let callback = chit_printed_callback(emitter);
    modules_kitchen::chit::print_kds_chit_for_order(order, registry, callback.as_deref()).await
}

/// Print one routed chit job on the hardware endpoint topology selected.
async fn print_kds_chit_job(
    job: &KdsChitJob,
    order: &KdsOrder,
    registry: &kasirmu_hal::DriverRegistry,
    emitter: Option<&Arc<dyn EventSink>>,
) -> bool {
    let callback = chit_printed_callback(emitter);
    modules_kitchen::chit::print_kds_chit_job(job, order, registry, callback.as_deref()).await
}

/// Print every routed chit for a batch of orders (best effort, no errors).
pub async fn try_auto_print_kds_chit_jobs(
    orders: &[KdsOrder],
    kds_instance_ids: &[String],
    plan: &Value,
    registry: &kasirmu_hal::DriverRegistry,
    emitter: Option<&Arc<dyn EventSink>>,
) {
    let callback = chit_printed_callback(emitter);
    modules_kitchen::chit::try_auto_print_kds_chit_jobs(
        orders,
        kds_instance_ids,
        plan,
        registry,
        callback.as_deref(),
    )
    .await;
}

/// Try to print kitchen chits for every order in the slice.
/// Best-effort: logs failures but does not return errors. Called
/// automatically after KDS order creation.
pub async fn try_auto_print_kds_chits(
    orders: &[KdsOrder],
    registry: &kasirmu_hal::DriverRegistry,
    emitter: Option<&Arc<dyn EventSink>>,
) {
    let callback = chit_printed_callback(emitter);
    modules_kitchen::chit::try_auto_print_kds_chits(orders, registry, callback.as_deref()).await;
}

/// List KDS orders for the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:view` gate,
/// store-DB opening and the store query.
pub async fn list_kds_orders_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    status: Option<String>,
) -> Result<Vec<KdsOrder>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_VIEW)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let orders =
        modules_kitchen::orders::list_orders(&db, status.as_deref(), &session.instance_id)?;
    drop(db);
    Ok(orders)
}

/// Get the kitchen queue for the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:view` gate,
/// store-DB opening and the store query.
pub async fn get_kds_queue_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    kds_zone: Option<String>,
) -> Result<Vec<KdsOrder>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_VIEW)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let orders = modules_kitchen::orders::queue(&db, kds_zone.as_deref(), &session.instance_id)?;
    drop(db);
    Ok(orders)
}

/// Update the items on a KDS order in the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:update` gate,
/// store-DB opening and the store update.
pub async fn update_kds_order_items_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: kasirmu_core::UpdateKdsOrderItemsInput,
) -> Result<KdsOrder, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_UPDATE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let order = modules_kitchen::orders::update_order_items(&db, args, &session.instance_id)?;
    drop(db);

    // Push real-time update to all KDS displays.
    if let Some(sink) = &ctx.emitter {
        sink.emit("kds:orders-changed", Value::Null);
    }

    Ok(order)
}

/// Update a KDS order's status in the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:update` gate,
/// store-DB opening and the store update.
pub async fn update_kds_status_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
    status: &str,
) -> Result<KdsOrder, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_UPDATE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    // The Expo-recall decision (served -> preparing/ready takes the
    // dedicated recall writer) lives in the kitchen service.
    let order = modules_kitchen::orders::update_status(&db, id, status, &session.instance_id)?;
    drop(db);

    // Push real-time update to all KDS displays (1a: real-time push).
    if let Some(sink) = &ctx.emitter {
        sink.emit("kds:orders-changed", Value::Null);
    }

    Ok(order)
}

/// Create KDS orders in the store resolved from a session token. ADR #7.
///
/// Passes the session's `store_id` so the KDS order carries store identity
/// for defense-in-depth filtering on KDS tablets (ADR #8). Returns one
/// KDS order per kitchen zone; an empty vec when no restaurant items exist.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:update` gate,
/// the runtime-plan read, store-DB opening and the fan-out write.
pub async fn create_kds_order_from_sale_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    sale_id: &str,
) -> Result<Vec<KdsOrder>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_UPDATE)
        .await?;
    let runtime_plan = {
        let db = ctx.lock_global().await;
        resolve_runtime_kds_plan(&db, &session.store_id)?
    };
    let runtime_targets = runtime_plan
        .as_ref()
        .map(|plan| runtime_kds_target_instances(plan, &session.instance_id));
    // Scope-limit the DB access so Store is dropped before .await.
    let orders = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        modules_kitchen::orders::create_from_sale(
            &db,
            sale_id,
            &session.store_id,
            runtime_targets.as_deref(),
        )?
    }; // conn, db, store dropped here

    // Push real-time update to all KDS displays - skip if no kitchen items.
    if !orders.is_empty()
        && let Some(sink) = &ctx.emitter
    {
        sink.emit("kds:orders-changed", Value::Null);
    }

    // Route fan-out chits to the hardware endpoints attached to each KDS
    // target. A missing runtime plan retains the legacy kitchen/default
    // printer fallback.
    if let Some(plan) = runtime_plan.as_ref() {
        try_auto_print_kds_chit_jobs(
            &orders,
            runtime_targets.as_deref().unwrap_or(&[]),
            plan,
            ctx.registry,
            ctx.emitter.as_ref(),
        )
        .await;
    } else {
        try_auto_print_kds_chits(&orders, ctx.registry, ctx.emitter.as_ref()).await;
    }

    Ok(orders)
}

/// Get a KDS order from the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:view` gate,
/// store-DB opening and the store query.
pub async fn get_kds_order_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<Option<KdsOrder>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_VIEW)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let order = modules_kitchen::orders::get_order(&db, id, &session.instance_id)?;
    drop(db);
    Ok(order)
}

/// Print a kitchen chit for a specific KDS order by ID (scoped - ADR #7).
///
/// Useful for manual re-print from the KDS screen when a chit was lost
/// or damaged. Returns `true` if the chit was printed, `false` if the
/// order was not found or no printer was available.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:update` gate,
/// the runtime-plan read, store-DB opening and the store query.
pub async fn print_kds_chit_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    order_id: &str,
) -> Result<bool, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_UPDATE)
        .await?;
    // Scope-limit the DB access so Store is dropped before .await.
    let order = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        modules_kitchen::orders::get_order(&db, order_id, &session.instance_id)?
    }; // conn, db, store dropped here

    let Some(order) = order else {
        return Ok(false);
    };

    let runtime_plan = {
        let db = ctx.lock_global().await;
        resolve_runtime_kds_plan(&db, &session.store_id)?
    };
    if let Some(plan) = runtime_plan {
        let kds_instance_ids = vec![session.instance_id.clone()];
        let jobs = build_kds_chit_jobs(std::slice::from_ref(&order), &kds_instance_ids, &plan);
        if !jobs.is_empty() {
            let mut printed = false;
            for job in &jobs {
                printed |=
                    print_kds_chit_job(job, &order, ctx.registry, ctx.emitter.as_ref()).await;
            }
            return Ok(printed);
        }
    }

    let printed = print_kds_chit_for_order(&order, ctx.registry, ctx.emitter.as_ref()).await;
    Ok(printed)
}

/// Get all line items for a KDS order (scoped - ADR #7).
///
/// Returns structured line items with course and modifier data,
/// ordered by course priority then line position.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:view` gate,
/// store-DB opening and the store query.
pub async fn get_kds_order_lines_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    order_id: &str,
) -> Result<Vec<kasirmu_core::KdsLineItem>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_VIEW)
        .await?;
    let order = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        modules_kitchen::orders::order_lines(&db, order_id, &session.instance_id)?
    };
    Ok(order)
}

/// Update the status of a single KDS line item in the store resolved
/// from a session token. ADR #7.
///
/// Returns the updated line item with the new status and timestamp.
///
/// # Errors
///
/// Propagates [`BridgeError`] from session resolution, the `kds:update` gate,
/// store-DB opening and the store update.
pub async fn update_kds_line_item_status_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    item_id: &str,
    status: &str,
) -> Result<kasirmu_core::KdsLineItem, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::KDS_UPDATE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let item =
        modules_kitchen::orders::update_line_status(&db, item_id, status, &session.instance_id)?;
    drop(db);

    // Push real-time update to all KDS displays.
    if let Some(sink) = &ctx.emitter {
        sink.emit("kds:orders-changed", Value::Null);
    }

    Ok(item)
}
#[cfg(test)]
/// Print a built job list against its orders (ghost jobs skip).
async fn print_kds_chit_jobs(
    jobs: &[KdsChitJob],
    orders: &[KdsOrder],
    registry: &kasirmu_hal::DriverRegistry,
    emitter: Option<&Arc<dyn EventSink>>,
) {
    let callback = chit_printed_callback(emitter);
    modules_kitchen::chit::print_kds_chit_jobs(jobs, orders, registry, callback.as_deref()).await;
}

#[cfg(test)]
use kasirmu_core::db::Store;

#[cfg(test)]
#[path = "kds_tests.rs"]
mod kds_tests;
