//! KDS order-routing command doors — the tauri-free half of
//! `apps/desktop-tauri/src/commands/kds_routing.rs`. The routing
//! service bodies moved to `modules_kitchen::routing` (2026-12-30);
//! the doors keep session resolution, the permission gate, restaurant
//! scope resolution and store-DB opening.

//! Resolution is read-only over the store DB and emits nothing: the caller (the
//! Restaurant POS) pushes to the returned device ids itself, so this module has
//! no event-sink use. The pure 3-phase router stays in `kasirmu_core::kds`.
//! Routing rules (`kds_routing_rules`, todo-kds-agents-1) compose ON TOP of the
//! zone router per line; `get`/`save` manage the per-restaurant rule sets.

use kasirmu_core::kds::{KdsRoutingRule, KdsRoutingRuleInput};
use kasirmu_core::permissions;
use kasirmu_core::session::SessionContext;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// The Restaurant POS scope of a session: KDS device sessions carry
/// `restaurant_pos_id` directly; Restaurant POS sessions fall back to
/// their `terminal_id` (same resolution as device listing).
fn session_restaurant_pos_id(session: &SessionContext) -> &str {
    session
        .restaurant_pos_id
        .as_deref()
        .unwrap_or(&session.terminal_id)
}

/// Resolve which KDS device IDs should receive an order based on its
/// line items, the restaurant's active routing rules, and the registered
/// device station bindings.
///
/// Returns a list of device IDs. The caller is responsible for
/// filtering or pushing events to those devices.
///
/// Rules (the `kds_routing_rules` set for this restaurant) supply the
/// station for the lines they match — highest-ranked active rule wins per
/// line — and everything else falls back to the product `kitchen_zone`.
/// An empty rule set leaves routing identical to the frozen 3-phase
/// algorithm of `kasirmu_core::kds::resolve_kds_targets`:
/// 1. Station-based targeting — match line item → (rule station | zone) -> device
/// 2. Broadcast fallback — devices with empty station_ids get everything
/// 3. Catch-all — if any station has no claiming device, broadcast to all
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for a dead token,
/// [`BridgeError::PermissionDenied`] without `kds:view`, [`BridgeError::Invalid`]
/// with the exact `KDS order not found: {order_id}` text, and
/// [`BridgeError::Core`] or [`BridgeError::Internal`] for the store access.
pub async fn resolve_kds_targets(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    order_id: &str,
) -> Result<Vec<String>, BridgeError> {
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
    let targets = modules_kitchen::routing::resolve_targets(
        &db,
        session_restaurant_pos_id(&session),
        order_id,
    )?;
    Ok(targets)
}

/// List the KDS routing rules of the session's restaurant, highest
/// priority first (lower number = higher priority).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for a dead token,
/// [`BridgeError::PermissionDenied`] without `kds:view`, and
/// [`BridgeError::Internal`] for the store access.
pub async fn get_kds_routing_rules(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<KdsRoutingRule>, BridgeError> {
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
    let resto_id = session_restaurant_pos_id(&session);
    let rules = modules_kitchen::routing::list_rules(&db, resto_id)?;
    Ok(rules)
}

/// Replace the complete KDS routing rule set of the session's restaurant.
///
/// The submitted list is the new truth (saving `[]` clears the scope);
/// ids and timestamps are server-assigned and the whole replace runs in
/// one store transaction (`Store::save_kds_routing_rules`). Returns the
/// persisted rules as listed afterwards.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for a dead token,
/// [`BridgeError::PermissionDenied`] without `kds:update`,
/// [`BridgeError::Core`] for a rejected rule (blank matcher value /
/// target station), and [`BridgeError::Internal`] for the store access.
pub async fn save_kds_routing_rules(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    rules: Vec<KdsRoutingRuleInput>,
) -> Result<Vec<KdsRoutingRule>, BridgeError> {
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
    let resto_id = session_restaurant_pos_id(&session);
    let saved = modules_kitchen::routing::save_rules(&db, resto_id, &rules)?;
    Ok(saved)
}

#[cfg(test)]
use kasirmu_core::db::Store;

#[cfg(test)]
#[path = "kds_routing_tests.rs"]
mod kds_routing_tests;
