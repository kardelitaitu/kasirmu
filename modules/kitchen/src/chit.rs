//! Kitchen chit printing: resolve a printer through the HAL registry,
//! format the ticket, print it, and report success through a callback.
//!
//! Moved from `kasirmu_bridge::kds` (2026-12-30). The bridge owns the
//! `kds:chit-printed` UI event; it adapts its event sink into the
//! [`ChitPrintedCallback`] this module invokes, so no UI vocabulary
//! crosses into the kitchen module. Best-effort throughout: a missing
//! or failing printer logs and returns `false`, never an error.

use std::sync::Arc;

use kasirmu_core::KdsOrder;

use crate::runtime_plan::{KdsChitJob, build_kds_chit_jobs};
use serde_json::Value;

/// Called after a chit reaches its printer: the order and, for routed
/// jobs, the hardware instance that printed it (`None` on the legacy
/// kitchen/default fallback).
pub type ChitPrintedCallback<'a> = dyn Fn(&KdsOrder, Option<&str>) + Send + Sync + 'a;

/// Print one chit on a resolved printer and report it through the callback.
///
/// Returns `true` when the raw chit reached the printer. The callback is
/// dropped silently when none is injected (headless); the bridge adapter
/// turns it into the `kds:chit-printed` UI event.
async fn print_kds_chit_with_printer(
    order: &KdsOrder,
    printer: Arc<dyn kasirmu_hal::ReceiptPrinter>,
    on_printed: Option<&ChitPrintedCallback<'_>>,
    target_instance_id: Option<&str>,
) -> bool {
    let info = printer.device_info();
    let paper_width = if info.model.contains("58") {
        kasirmu_hal::drivers::receipt::PaperWidth::Narrow
    } else {
        kasirmu_hal::drivers::receipt::PaperWidth::Standard
    };
    let chit = kasirmu_hal::drivers::kds_chit::format_kds_chit_with_width(
        order.display_number,
        order.table_number.as_deref(),
        &order.items_summary,
        order.item_count,
        &order.notes,
        &order.received_at,
        &order.ticket_prefix,
        paper_width,
    );

    match printer.print_raw(&chit.data).await {
        Ok(_) => {
            tracing::info!(
                order_id = %order.id,
                display_number = ?order.display_number,
                target_instance_id,
                "kitchen chit printed"
            );
            if let Some(on_printed) = on_printed {
                on_printed(order, target_instance_id);
            }
            true
        }
        Err(e) => {
            tracing::warn!(
                order_id = %order.id,
                target_instance_id,
                error = %e,
                "kitchen chit print failed"
            );
            false
        }
    }
}

/// Print a kitchen chit for a single KDS order.
///
/// Tries the "kitchen" printer first; falls back to the "default"
/// receipt printer when the kitchen printer is missing OR its print
/// fails (registered but disconnected must not swallow the chit —
/// auto-print is best-effort, so nobody would see the failure). The
/// same device registered under both ids is attempted once, never
/// retried as its own fallback. Silently skips when no printer is
/// registered (the kitchen may not have a dedicated printer).
///
/// Returns `true` when the chit was printed, `false` when skipped.
pub async fn print_kds_chit_for_order(
    order: &KdsOrder,
    registry: &kasirmu_hal::DriverRegistry,
    on_printed: Option<&ChitPrintedCallback<'_>>,
) -> bool {
    // Find the best available printer - try "kitchen" first, then
    // "default" as the safety net for a missing or failing kitchen
    // printer.
    if let Some(kitchen) = registry.printer("kitchen").await {
        if print_kds_chit_with_printer(order, kitchen.clone(), on_printed, None).await {
            return true;
        }
        if let Some(fallback) = registry.printer("default").await
            && !Arc::ptr_eq(&kitchen, &fallback)
        {
            return print_kds_chit_with_printer(order, fallback, on_printed, None).await;
        }
        return false;
    }
    let Some(printer) = registry.printer("default").await else {
        tracing::trace!(
            order_id = %order.id,
            "kitchen chit: no printer available, skipping"
        );
        return false;
    };
    print_kds_chit_with_printer(order, printer, on_printed, None).await
}

/// Print one routed chit job on the hardware endpoint topology selected.
pub async fn print_kds_chit_job(
    job: &KdsChitJob,
    order: &KdsOrder,
    registry: &kasirmu_hal::DriverRegistry,
    on_printed: Option<&ChitPrintedCallback<'_>>,
) -> bool {
    // Hardware node IDs are the registry IDs. Accept the conventional
    // printer:<id> alias as well, but never fall back to another device:
    // topology explicitly selected this endpoint.
    let printer = match registry.printer(&job.hardware_instance_id).await {
        Some(printer) => Some(printer),
        None => {
            registry
                .printer(&format!("printer:{}", job.hardware_instance_id))
                .await
        }
    };
    let Some(printer) = printer else {
        tracing::warn!(
            order_id = %job.order_id,
            kds_instance_id = %job.kds_instance_id,
            hardware_instance_id = %job.hardware_instance_id,
            "targeted kitchen chit skipped: hardware printer is not registered"
        );
        return false;
    };
    print_kds_chit_with_printer(order, printer, on_printed, Some(&job.hardware_instance_id)).await
}

/// Whether a ticket is still being worked. Auto-print fires only
/// for these: a retried create-from-sale returns the existing
/// ticket even after it was served, and reprinting its chit would
/// invite the kitchen to cook food already served (or cancelled).
/// The manual reprint doors stay ungated.
fn is_active_ticket(order: &KdsOrder) -> bool {
    matches!(order.status.as_str(), "pending" | "preparing" | "ready")
}

/// Print every routed chit for a batch of orders (best effort, no errors).
/// Terminal (served/cancelled) tickets are skipped — see
/// [`is_active_ticket`].
pub async fn try_auto_print_kds_chit_jobs(
    orders: &[KdsOrder],
    kds_instance_ids: &[String],
    plan: &Value,
    registry: &kasirmu_hal::DriverRegistry,
    on_printed: Option<&ChitPrintedCallback<'_>>,
) {
    let active: Vec<KdsOrder> = orders
        .iter()
        .filter(|order| is_active_ticket(order))
        .cloned()
        .collect();
    let jobs = build_kds_chit_jobs(&active, kds_instance_ids, plan);
    print_kds_chit_jobs(&jobs, &active, registry, on_printed).await;
}

/// Print a built job list against the orders it was built from. Split
/// from [`try_auto_print_kds_chit_jobs`] so the ghost-job skip is a
/// reachable decision: jobs built there always name an order in the
/// same slice, so the skip could only fire if the two lists diverged.
pub async fn print_kds_chit_jobs(
    jobs: &[KdsChitJob],
    orders: &[KdsOrder],
    registry: &kasirmu_hal::DriverRegistry,
    on_printed: Option<&ChitPrintedCallback<'_>>,
) {
    let order_map: std::collections::HashMap<&str, &KdsOrder> = orders
        .iter()
        .map(|order| (order.id.as_str(), order))
        .collect();
    for job in jobs {
        let Some(order) = order_map.get(job.order_id.as_str()) else {
            continue;
        };
        print_kds_chit_job(job, order, registry, on_printed).await;
    }
}

/// Try to print kitchen chits for every active order in the slice.
///
/// Best-effort: logs failures but does not return errors.
/// Called automatically after KDS order creation; terminal
/// (served/cancelled) tickets are skipped — see [`is_active_ticket`].
/// A ticket carried twice in one batch prints once, matching the
/// routed path job dedupe: two identical chits invite the kitchen
/// to cook the same order twice. Terminal copies do not claim the
/// ticket, so a stale served copy cannot suppress an active one.
pub async fn try_auto_print_kds_chits(
    orders: &[KdsOrder],
    registry: &kasirmu_hal::DriverRegistry,
    on_printed: Option<&ChitPrintedCallback<'_>>,
) {
    let mut seen = std::collections::HashSet::with_capacity(orders.len());
    for order in orders.iter().filter(|order| is_active_ticket(order)) {
        if seen.insert(order.id.as_str()) {
            print_kds_chit_for_order(order, registry, on_printed).await;
        }
    }
}

// ── Scoped command bodies ─────────────────────────────────────────

#[cfg(test)]
#[path = "chit_tests.rs"]
mod tests;
