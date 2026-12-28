//! Weight-scale bridge module (Wave D).
//!
//! Scale reads resolve the session scope from the opaque token and then go
//! straight to the HAL driver registry ([`BridgeCtx::registry`](crate::ctx::BridgeCtx::registry)); a register
//! with no scale yields `None` rather than an error, exactly as the shell
//! command bodies did.
//!
//! Absence and failure are kept apart on purpose. `None` means the register
//! has no scale bound; it is a defined state a UI can render as "no scale".
//! A read that fails, or an id in the snapshot that no longer resolves to a
//! driver, is an error and is surfaced as one — the scale snapshot and the
//! lookup are taken under one write guard precisely so a concurrent
//! unregister cannot turn a present device into a silent omission.

use serde::Serialize;

use std::sync::Arc;

use kasirmu_hal::{WeightReading, WeightScale};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Information about a detected scale device.
#[derive(Debug, Serialize, specta::Type)]
pub struct ScaleDeviceInfo {
    /// Vendor ID in hex (e.g. `"0x0922"`).
    pub vendor_id: String,
    /// Product ID in hex (e.g. `"0x8001"`).
    pub product_id: String,
    /// Platform device path.
    pub device_path: String,
}

/// Read scale weight, unscoped.
///
/// The tablet shell exposes an unscoped door alongside the scoped one; this
/// is that body, kept next to its scoped twin so both shells share one
/// implementation. Prefer the scoped form wherever a session token exists —
/// this one performs no scope resolution and therefore carries no permission
/// check.
///
/// # Errors
///
/// Propagates scale [`kasirmu_hal::HalError`]s; a register with no scale
/// yields `Ok(None)` by design.
pub async fn read_scale_weight(ctx: &BridgeCtx<'_>) -> Result<Option<WeightReading>, BridgeError> {
    read_registered_scale(ctx.registry.scale("default").await)
}

/// Read the register's scale if one is bound.
///
/// The one place absence and failure are told apart for a read: no
/// scale bound is `Ok(None)` (a defined state), a bound scale whose
/// read fails is the driver's error — never collapsed into the same
/// `None`, or a disconnected scale would render as "no scale".
fn read_registered_scale(
    scale: Option<Arc<dyn WeightScale>>,
) -> Result<Option<WeightReading>, BridgeError> {
    match scale {
        Some(s) => Ok(Some(s.read_weight()?)),
        None => Ok(None),
    }
}

/// Read scale weight (scoped).
///
/// Requires `SALES_PROCESS` (checkout weighing) or `INVENTORY_VIEW`
/// (stock weighing); a session with neither is refused before the
/// device is touched.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown token,
/// [`BridgeError::PermissionDenied`] without either permission, and
/// propagates scale [`kasirmu_hal::HalError`]s; a register with no scale yields
/// `Ok(None)` by design.
pub async fn read_scale_weight_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Option<WeightReading>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    if ctx
        .require_session_permission(&session, kasirmu_core::permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, kasirmu_core::permissions::INVENTORY_VIEW)
            .await?;
    }
    read_registered_scale(ctx.registry.scale("default").await)
}

/// List scale devices (scoped).
///
/// Requires `SETTINGS_READ` (Settings hardware view) or
/// `SALES_PROCESS` (checkout): the list discloses device serials, so
/// a session with neither is refused before the registry is read.
///
/// Takes the snapshot and the driver lookup from one registry call, so an id
/// in the snapshot always resolves to the driver it named. A concurrent
/// unregister cannot leave an id whose driver is already gone.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown token,
/// [`BridgeError::PermissionDenied`] without either permission, and
/// [`BridgeError::Internal`] if the snapshot names an id the registry can no
/// longer resolve. That branch is unreachable through the single-call
/// registry accessor but is kept as a loud guard: omitting the device would
/// report a shorter list than the truth, and a device that is present is
/// exactly what an operator must not have hidden from them.
pub async fn list_scale_devices_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<ScaleDeviceInfo>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    if ctx
        .require_session_permission(&session, kasirmu_core::permissions::SETTINGS_READ)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, kasirmu_core::permissions::SALES_PROCESS)
            .await?;
    }
    scale_device_infos(ctx.registry.scales().await)
}

/// Map a registry snapshot to device infos, refusing a snapshot entry
/// whose driver no longer resolves.
///
/// Split from [`list_scale_devices_scoped`] so the refusal arm is
/// reachable in a test: the registry's single-guard snapshot always
/// pairs an id with its driver today, so the `None` entry the guard
/// exists for cannot be produced through the registry — but if that
/// ever changes, omitting the device would report a shorter list
/// than the truth, and a present device is exactly what an operator
/// must not have hidden from them.
fn scale_device_infos(
    scales: Vec<(String, Option<Arc<dyn WeightScale>>)>,
) -> Result<Vec<ScaleDeviceInfo>, BridgeError> {
    let mut devices = Vec::with_capacity(scales.len());
    for (id, scale) in scales {
        let Some(scale) = scale else {
            return Err(BridgeError::Internal(format!(
                "scale \"{id}\" is listed by the registry but no longer resolves to a driver; refusing to report a shorter device list than the truth"
            )));
        };
        let info = scale.device_info();
        devices.push(ScaleDeviceInfo {
            vendor_id: info.vendor,
            product_id: info.model,
            device_path: info.serial,
        });
    }
    Ok(devices)
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod scale_tests;
