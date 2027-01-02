//! KDS order service: ticket reads and writes scoped to one workspace
//! instance, over a caller-opened store connection.
//!
//! Moved from `kasirmu_bridge::kds` (2026-12-30). CONTRACT — callers
//! must gate: nothing here resolves a session or checks a permission.
//! The bridge doors run `kds:view` / `kds:update` first, open the store
//! DB, and own the `kds:orders-changed` event and chit printing after
//! a write returns.

use kasirmu_core::db::Store;
use kasirmu_core::{KdsLineItem, KdsOrder, UpdateKdsOrderItemsInput};
use rusqlite::Connection;

use crate::error::KitchenError;
use crate::runtime_plan::should_create_kds_tickets;

/// List KDS orders visible to `instance_id`, optionally status-filtered.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn list_orders(
    conn: &Connection,
    status: Option<&str>,
    instance_id: &str,
) -> Result<Vec<KdsOrder>, KitchenError> {
    Ok(Store::new(conn).list_kds_orders_for_instance(status, instance_id)?)
}

/// Get the kitchen queue visible to `instance_id`, optionally
/// zone-filtered.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn queue(
    conn: &Connection,
    kds_zone: Option<&str>,
    instance_id: &str,
) -> Result<Vec<KdsOrder>, KitchenError> {
    Ok(Store::new(conn).get_kds_queue_for_instance(kds_zone, instance_id)?)
}

/// Update the items on a KDS order visible to `instance_id`.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store update.
pub fn update_order_items(
    conn: &Connection,
    args: UpdateKdsOrderItemsInput,
    instance_id: &str,
) -> Result<KdsOrder, KitchenError> {
    Ok(Store::new(conn).update_kds_order_items_for_instance(args, instance_id)?)
}

/// Update a KDS order's status for `instance_id`.
///
/// The Expo recall is the one BACKWARD move an operator can make.
/// `update_kds_status` stays forward-only on purpose (a stale LAN
/// replay must not resurrect a ticket the pass already cleared), so a
/// served ticket asked back to preparing/ready takes the dedicated
/// recall writer instead.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store read or update.
pub fn update_status(
    conn: &Connection,
    id: &str,
    status: &str,
    instance_id: &str,
) -> Result<KdsOrder, KitchenError> {
    let store = Store::new(conn);
    let order = if matches!(status, "preparing" | "ready")
        && store
            .get_kds_order_for_instance(id, instance_id)?
            .is_some_and(|order| order.status == "served")
    {
        store.recall_kds_order_for_instance(id, status, instance_id)?
    } else {
        store.update_kds_status_for_instance(id, status, instance_id)?
    };
    Ok(order)
}

/// Create KDS orders from a completed sale, fanned out to
/// `runtime_targets`.
///
/// `runtime_targets` is `None` on the legacy no-plan path (one
/// untargeted ticket per kitchen zone) and `Some(&[])` when a runtime
/// plan exists but routes this POS nowhere — routing intentionally
/// disabled, so no ticket is created. The order carries `store_id`
/// for defense-in-depth filtering on KDS tablets (ADR #8).
///
/// # Errors
///
/// Returns [`KitchenError::Validation`] when a target instance id is
/// blank, padded or invisible-only — it names no display, so the ticket would be
/// created unreachable and the paid sale would never fire — or when
/// `store_id` is blank, padded, control-bearing or invisible-only:
/// it is stamped verbatim onto the ticket, where the daily counter,
/// the ticket-prefix lookup and the tablet store filter (ADR #8)
/// all match it exactly, so an inexact spelling misfiles the paid
/// ticket under a store no consumer names — and propagates
/// [`KitchenError::Core`] from the fan-out write.
pub fn create_from_sale(
    conn: &Connection,
    sale_id: &str,
    store_id: &str,
    runtime_targets: Option<&[String]>,
) -> Result<Vec<KdsOrder>, KitchenError> {
    // The store stamp is validated before the routing-disabled
    // early return below: a caller naming no store has a broken
    // scope whether or not this sale would have fired, and
    // refusing leaves the sale unconsumed for a corrected retry.
    // `validate_identity` refuses blank/padded/control spellings;
    // the invisible-only supplement covers format characters it
    // cannot see (a zero-width store id stamps a ticket every
    // exact-match consumer reads as a different, unnamed store).
    if foundation::identity::is_blank_identity(store_id) {
        return Err(KitchenError::Validation {
            field: "store_id",
            message: "store_id must not be empty or contain whitespace/control characters"
                .to_owned(),
        });
    }
    foundation::identity::validate_identity("store_id", store_id).map_err(|e| {
        KitchenError::Validation {
            field: e.field,
            message: e.message,
        }
    })?;
    if let Some(targets) = runtime_targets {
        for target in targets {
            // Invisible-only supplement, twin of the store stamp
            // above: a zero-width target is neither whitespace nor
            // control, so the identity gate alone stamped the paid
            // ticket for a display that cannot exist.
            if foundation::identity::is_blank_identity(target) {
                return Err(KitchenError::Validation {
                    field: "target_instance_id",
                    message:
                        "target_instance_id must not be empty or contain whitespace/control characters"
                            .to_owned(),
                });
            }
            foundation::identity::validate_identity("target_instance_id", target).map_err(|e| {
                KitchenError::Validation {
                    field: e.field,
                    message: e.message,
                }
            })?;
        }
    }
    if !should_create_kds_tickets(runtime_targets) {
        return Ok(Vec::new());
    }
    let target_instance_ids = runtime_targets.unwrap_or(&[]);
    Ok(Store::new(conn).complete_sale_to_kds_fanout(
        sale_id,
        Some(store_id),
        target_instance_ids,
    )?)
}

/// Get one KDS order visible to `instance_id`.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn get_order(
    conn: &Connection,
    id: &str,
    instance_id: &str,
) -> Result<Option<KdsOrder>, KitchenError> {
    Ok(Store::new(conn).get_kds_order_for_instance(id, instance_id)?)
}

/// Get all line items for a KDS order visible to `instance_id`,
/// ordered by course priority then line position.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn order_lines(
    conn: &Connection,
    order_id: &str,
    instance_id: &str,
) -> Result<Vec<KdsLineItem>, KitchenError> {
    Ok(Store::new(conn).get_kds_order_lines_for_instance(order_id, instance_id)?)
}

/// Update the status of a single KDS line item on an order visible to
/// `instance_id`.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store update.
pub fn update_line_status(
    conn: &Connection,
    item_id: &str,
    status: &str,
    instance_id: &str,
) -> Result<KdsLineItem, KitchenError> {
    Ok(Store::new(conn).update_kds_line_item_status_for_instance(item_id, status, instance_id)?)
}

#[cfg(test)]
#[path = "orders_tests.rs"]
mod tests;
