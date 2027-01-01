//! Purchasing command doors (Wave C / C4) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/purchasing.rs`.
//!
//! The DTOs and pure `&Connection` bodies live in
//! `modules_purchasing::commands` (PR 189 bridge-size repair,
//! 2026-12-31) and are re-exported / delegated to below, so shell
//! imports, Specta registration and wire shapes are unchanged. What
//! stays here is the door wiring: the ten global-database operations
//! and their session-scoped ADR #7 variants (the `*_scoped` set),
//! each consuming a [`BridgeCtx`](crate::ctx::BridgeCtx).
//!
//! Gate order, store construction (`Store::new`, cache-free — as the
//! shell used) and error paths are verbatim ports of the command
//! bodies: field validation still runs before the session is
//! resolved or the global lock taken, the scoped variants authorize
//! through the scope-aware global-identity gate
//! (`ctx.require_session_permission`, mirroring
//! `commands/authz.rs::require_permission_for_session`) exactly as
//! the shell did, and a shim maps
//! [`BridgeError`](crate::error::BridgeError) back to `AppError` so
//! the wire shape never moves. The module bodies return
//! `PurchasingError`, mapped arm-for-arm onto the exact
//! `BridgeError` variants they produced before the move.

use kasirmu_core::permissions;
use modules_purchasing::commands;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// The supplier / purchase-order DTOs live in
// `modules_purchasing::commands`; re-exported here so shell imports
// and wire shapes are unchanged.
pub use modules_purchasing::commands::{
    CreatePurchaseOrderArgs, CreateSupplierArgs, PoLineInput, PurchaseOrderDto,
    PurchaseOrderLineDto, ReceivePoLineDto, SupplierDto, UpdatePoStatusArgs, UpdateSupplierArgs,
};

// ── Supplier / purchase-order commands (global database) ────────────

/// List suppliers from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn list_suppliers(ctx: &BridgeCtx<'_>) -> Result<Vec<SupplierDto>, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_list_suppliers(&db)?)
}

/// Get one supplier from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn get_supplier(
    ctx: &BridgeCtx<'_>,
    id: &str,
) -> Result<Option<SupplierDto>, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_get_supplier(&db, id)?)
}

/// Create a supplier from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for a blank required field and
/// [`BridgeError::Core`] on validation or DB failures.
pub async fn create_supplier(
    ctx: &BridgeCtx<'_>,
    args: &CreateSupplierArgs,
) -> Result<SupplierDto, BridgeError> {
    commands::validate_supplier_args(&args.name, &args.code)?;
    let db = ctx.lock_global().await;
    Ok(commands::run_create_supplier(&db, args)?)
}

/// Update a supplier from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for a blank required field and
/// [`BridgeError::Core`] on validation or DB failures.
pub async fn update_supplier(
    ctx: &BridgeCtx<'_>,
    args: &UpdateSupplierArgs,
) -> Result<SupplierDto, BridgeError> {
    commands::validate_supplier_args(&args.name, &args.code)?;
    let db = ctx.lock_global().await;
    Ok(commands::run_update_supplier(&db, args)?)
}

/// List purchase orders from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn list_purchase_orders(
    ctx: &BridgeCtx<'_>,
) -> Result<Vec<PurchaseOrderDto>, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_list_purchase_orders(&db)?)
}

/// Get one purchase order from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn get_purchase_order(
    ctx: &BridgeCtx<'_>,
    id: &str,
) -> Result<Option<PurchaseOrderDto>, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_get_purchase_order(&db, id)?)
}

/// Create a purchase order from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for a blank required field and
/// [`BridgeError::Core`] on validation or DB failures.
pub async fn create_purchase_order(
    ctx: &BridgeCtx<'_>,
    args: &CreatePurchaseOrderArgs,
) -> Result<PurchaseOrderDto, BridgeError> {
    commands::validate_create_purchase_order_args(args)?;
    let db = ctx.lock_global().await;
    Ok(commands::run_create_purchase_order(&db, args)?)
}

/// Update a purchase order's status from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn update_po_status(
    ctx: &BridgeCtx<'_>,
    args: &UpdatePoStatusArgs,
) -> Result<PurchaseOrderDto, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_update_po_status(&db, args)?)
}

/// Receive a purchase order in full from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn receive_purchase_order(
    ctx: &BridgeCtx<'_>,
    id: &str,
) -> Result<PurchaseOrderDto, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_receive_purchase_order(&db, id)?)
}

/// Receive a purchase order with per-line received/damaged quantities (warehouse Phase 2 — damage marking) from the global database.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the store operation fails.
pub async fn receive_purchase_order_with_lines(
    ctx: &BridgeCtx<'_>,
    id: &str,
    lines: &[ReceivePoLineDto],
) -> Result<PurchaseOrderDto, BridgeError> {
    let db = ctx.lock_global().await;
    Ok(commands::run_receive_purchase_order_with_lines(
        &db, id, lines,
    )?)
}

// ── Scoped variants (ADR #7) ────────────────────────────────────────

/// Scoped variant of [`list_suppliers`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:view`, and
/// [`BridgeError::Core`] on store errors.
pub async fn list_suppliers_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<SupplierDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_VIEW)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_list_suppliers(&db)?)
}

/// Scoped variant of [`get_supplier`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:view`, and
/// [`BridgeError::Core`] on store errors.
pub async fn get_supplier_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<Option<SupplierDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_VIEW)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_get_supplier(&db, id)?)
}

/// Scoped variant of [`create_supplier`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::Invalid`] for a blank required field,
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn create_supplier_scoped(
    ctx: &BridgeCtx<'_>,
    args: &CreateSupplierArgs,
    session_token: &str,
) -> Result<SupplierDto, BridgeError> {
    commands::validate_supplier_args(&args.name, &args.code)?;
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_create_supplier(&db, args)?)
}

/// Scoped variant of [`update_supplier`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::Invalid`] for a blank required field,
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn update_supplier_scoped(
    ctx: &BridgeCtx<'_>,
    args: &UpdateSupplierArgs,
    session_token: &str,
) -> Result<SupplierDto, BridgeError> {
    commands::validate_supplier_args(&args.name, &args.code)?;
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_update_supplier(&db, args)?)
}

/// Scoped variant of [`list_purchase_orders`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn list_purchase_orders_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<PurchaseOrderDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_list_purchase_orders(&db)?)
}

/// Scoped variant of [`get_purchase_order`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:view`, and
/// [`BridgeError::Core`] on store errors.
pub async fn get_purchase_order_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<Option<PurchaseOrderDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_VIEW)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_get_purchase_order(&db, id)?)
}

/// Scoped variant of [`create_purchase_order`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::Invalid`] for a blank required field,
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn create_purchase_order_scoped(
    ctx: &BridgeCtx<'_>,
    args: &CreatePurchaseOrderArgs,
    session_token: &str,
) -> Result<PurchaseOrderDto, BridgeError> {
    commands::validate_create_purchase_order_args(args)?;
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_create_purchase_order(&db, args)?)
}

/// Scoped variant of [`update_po_status`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn update_po_status_scoped(
    ctx: &BridgeCtx<'_>,
    args: &UpdatePoStatusArgs,
    session_token: &str,
) -> Result<PurchaseOrderDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_update_po_status(&db, args)?)
}

/// Scoped variant of [`receive_purchase_order`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn receive_purchase_order_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<PurchaseOrderDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_receive_purchase_order(&db, id)?)
}

/// Scoped variant of [`receive_purchase_order_with_lines`] (ADR #7).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `purchasing:manage`, and
/// [`BridgeError::Core`] on store errors.
pub async fn receive_purchase_order_with_lines_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    lines: &[ReceivePoLineDto],
    session_token: &str,
) -> Result<PurchaseOrderDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: enforce per-domain permission on this scoped command.
    // Receiving a PO mutates stock — require PURCHASING_MANAGE (write),
    // matching receive_purchase_order_scoped, not PURCHASING_VIEW (read).
    ctx.require_session_permission(&session, permissions::PURCHASING_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_receive_purchase_order_with_lines(
        &db, id, lines,
    )?)
}

#[cfg(test)]
#[path = "purchasing_tests.rs"]
mod tests;
