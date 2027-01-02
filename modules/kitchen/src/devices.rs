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
/// Returns [`KitchenError::Validation`] when the name, scope or a
/// station id is invisible-only or invisible-edged, and propagates
/// [`KitchenError::Core`] from the store write.
pub fn register(
    conn: &Connection,
    input: RegisterKdsDeviceInput,
) -> Result<KdsDevice, KitchenError> {
    // Invisible supplement, twin of the routing save door: the
    // store's identity gate refuses blank/padded/control spellings
    // but cannot see invisible format characters, yet every field
    // here is matched verbatim downstream — the name by the
    // unique guard, the scope by list/resolve, station ids by
    // routing claims. An invisible-edged station registered a
    // display claiming nothing, after which the stored-device
    // resolve gate refused every ticket for that station (or the
    // catch-all broadcast it); an invisible-edged name slipped a
    // second visually identical display past the unique guard.
    // Blank spellings keep the store's typed refusal, exactly as
    // at the save door; interior invisible characters are part of
    // a spelling and stay legitimate.
    let invisible = |field: &'static str, value: &str| -> Result<(), KitchenError> {
        if !value.trim().is_empty()
            && (foundation::identity::is_blank_identity(value)
                || crate::routing::has_invisible_edge(value))
        {
            return Err(KitchenError::Validation {
                field,
                message: format!("{field} must not be invisible-only or invisible-edged"),
            });
        }
        Ok(())
    };
    invisible("name", &input.name)?;
    invisible("restaurant_pos_id", &input.restaurant_pos_id)?;
    for station_id in &input.station_ids {
        invisible("station_ids", station_id)?;
    }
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
