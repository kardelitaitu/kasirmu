//! LAN uplink event construction for tablet-originated KDS transitions.
//!
//! The tablet is a LAN client: a status change committed here reaches the
//! desktop and peer tablets only as a raw JSON frame handed to
//! `send_lan_uplink`, whose global handle has no test seam. The
//! construction used to live inline in `commands::kds`, where no test
//! could reach it; it now lives here (same extraction as `lan_kds`), and
//! the command only sends what this returns.
//!
//! The rule mirrors the desktop producer: a committed transition to
//! `ready` publishes `kds.order_ready`; a move back to `preparing` or
//! `pending` publishes `kds.order_recalled` with the recall-to status in
//! the event. Every other status (`served`, `cancelled`, anything
//! unrecognised) publishes nothing — those tickets leave peers' boards
//! through the discovery snapshot, not an uplink frame. Stations stay
//! empty (broadcast to every peer): tablet tickets are untargeted, the
//! same legacy path `create_kds_order_from_sale_scoped` documents.

use kasirmu_core::KdsOrder;

/// The uplink frame for one committed KDS status transition, serialised
/// ready for `send_lan_uplink`, or `None` when the resulting status
/// publishes nothing. `terminal_id` is the bumping terminal (ready frames
/// only; recalled frames carry no bumper on the wire) and `occurred_at`
/// the transition instant, both supplied by the caller so the frame is
/// deterministic under test.
pub(crate) fn kds_status_uplink(
    order: &KdsOrder,
    terminal_id: Option<String>,
    occurred_at: String,
) -> Option<String> {
    let event = match order.status.as_str() {
        "ready" => kasirmu_lan::KdsSyncEvent::OrderReady(kasirmu_lan::KdsOrderReady {
            kds_order_id: order.id.clone(),
            sale_id: order.sale_id.clone(),
            stations: vec![],
            display_number: order.display_number,
            ready_at: order.ready_at.clone(),
            bumped_by: terminal_id,
            occurred_at,
        }),
        "preparing" | "pending" => {
            kasirmu_lan::KdsSyncEvent::Recalled(kasirmu_lan::KdsOrderRecalled {
                kds_order_id: order.id.clone(),
                sale_id: order.sale_id.clone(),
                line_item_id: None,
                stations: vec![],
                recall_to: order.status.clone(),
                reason: None,
                occurred_at,
            })
        }
        _ => return None,
    };
    serde_json::to_string(&event).ok()
}

#[cfg(test)]
#[path = "lan_uplink_tests.rs"]
mod tests;
