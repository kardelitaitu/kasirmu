//! KDS device service: registration, listing, lookup, connection
//! status, deactivation and order acknowledgement over a
//! caller-opened store connection.
//!
//! Moved from `kasirmu_bridge::kds_device` (2026-12-30). CONTRACT —
//! callers must gate: nothing here resolves a session or checks a
//! permission. The bridge doors run `kds:view` / `kds:update` first
//! and resolve the restaurant scope from the session.

use kasirmu_core::db::Store;
use kasirmu_core::kds::{KdsConnectionStatus, KdsDevice, RegisterKdsDeviceInput};
use rusqlite::Connection;

use crate::error::KitchenError;

/// Register a new KDS device bound to a Restaurant POS. The caller
/// supplies a pre-hashed pairing token (SHA-256 of the QR enrollment
/// token) and its expiry; the device starts `disconnected` and active.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store write.
pub fn register(
    conn: &Connection,
    input: RegisterKdsDeviceInput,
) -> Result<KdsDevice, KitchenError> {
    Ok(Store::new(conn).register_kds_device(input)?)
}

/// List all KDS devices for one Restaurant POS scope.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn list_for_restaurant(
    conn: &Connection,
    restaurant_pos_id: &str,
) -> Result<Vec<KdsDevice>, KitchenError> {
    Ok(Store::new(conn).list_kds_devices_for_restaurant(restaurant_pos_id)?)
}

/// Get a single KDS device by ID.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn get(conn: &Connection, device_id: &str) -> Result<Option<KdsDevice>, KitchenError> {
    Ok(Store::new(conn).get_kds_device(device_id)?)
}

/// Update a KDS device's connection status. Setting `Connected` also
/// updates `last_seen_at`.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store write.
pub fn update_status(
    conn: &Connection,
    device_id: &str,
    status: KdsConnectionStatus,
) -> Result<(), KitchenError> {
    Store::new(conn).update_kds_device_status(device_id, status)?;
    Ok(())
}

/// Deactivate a KDS device (soft-delete). Deactivated devices no
/// longer receive routed orders; the record is retained for audit.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store write.
pub fn deactivate(conn: &Connection, device_id: &str) -> Result<(), KitchenError> {
    Store::new(conn).deactivate_kds_device(device_id)?;
    Ok(())
}

/// Acknowledge a KDS order — the device accepted the ticket and
/// started prep, advancing it pending -> preparing. Optimistic
/// locking: if another device already acknowledged, returns `false`
/// instead of erroring.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store write.
pub fn ack_order(conn: &Connection, order_id: &str, device_id: &str) -> Result<bool, KitchenError> {
    Ok(Store::new(conn).ack_kds_order(order_id, device_id)?)
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
