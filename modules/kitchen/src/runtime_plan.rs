//! KDS runtime-plan routing: which workspace instances a POS sale fans
//! out to, and which hardware endpoints print their chits.
//!
//! Moved from `kasirmu_bridge::kds` (2026-12-30): the topology compiler
//! has already validated the semantic relationship between instances;
//! this consumer only matches the stable route fields needed at
//! checkout. Session and permission doors stay in the bridge — nothing
//! here resolves a session or checks a permission.

use kasirmu_core::KdsOrder;
use serde_json::Value;

use crate::error::KitchenError;

/// Settings key under which the compiled POS runtime topology plan is stored.
///
/// Mirror of the shell constant `commands::topology::TOPOLOGY_RUNTIME_SETTING_KEY`
/// (private to that module; extracting it belongs to the topology slice). The
/// literal MUST stay byte-identical to it - KDS reads the plan the compiler wrote.
pub const TOPOLOGY_RUNTIME_SETTING_KEY: &str = "oz-pos/topology-runtime";

/// Select every KDS workspace instance targeted by POS runtime routes.
///
/// The topology compiler has already validated the semantic relationship;
/// this consumer only matches the stable route fields needed at checkout.
pub fn runtime_kds_target_instances(plan: &Value, source_instance_id: &str) -> Vec<String> {
    let mut targets = Vec::new();
    if let Some(routes) = plan.get("routes").and_then(Value::as_array) {
        for route in routes {
            // The generic operation pairing also feeds a warehouse
            // from a store POS; the compiler annotates that arm
            // target_node_kind="warehouse" and the sales consumer
            // claims it as a stock target. Only a workspace target
            // is a KDS feed. A legacy route without the annotation
            // keeps selecting as it did before the annotation.
            let target_is_kds_workspace = match route.get("target_node_kind") {
                None => true,
                Some(kind) => kind.as_str() == Some("workspace"),
            };
            let is_operation_route = route.get("source_instance_id").and_then(Value::as_str)
                == Some(source_instance_id)
                && route.get("from_port_id").and_then(Value::as_str) == Some("operation-out")
                && route.get("to_port_id").and_then(Value::as_str) == Some("operation-in")
                && route.get("relationship_type").and_then(Value::as_str) == Some("generic")
                && target_is_kds_workspace;
            if !is_operation_route {
                continue;
            }
            // A blank or padded target names no instance, exactly
            // like a missing or non-string one: selecting it would
            // stamp the ticket for a display that cannot exist, so
            // the paid sale would never fire in the kitchen.
            if let Some(target) = route.get("target_instance_id").and_then(Value::as_str)
                && foundation::identity::classify_identity(target).is_ok()
                && !foundation::identity::is_blank_identity(target)
                && !targets.iter().any(|existing| existing == target)
            {
                targets.push(target.to_owned());
            }
        }
    }
    targets
}

/// Read the compiled runtime topology plan for a store from the global DB.
///
/// Returns `Ok(None)` when the store has no runtime plan (legacy path).
///
/// # Errors
///
/// Returns [`KitchenError::Validation`] when `store_id` is blank,
/// padded or invisible-only — it names no store, so the lookup would miss and report
/// the legacy no-plan path, creating untargeted tickets visible to
/// every instance instead of honouring the store's routing (or its
/// deliberate routing-disabled plan) — [`KitchenError::Core`] on DB
/// errors and [`KitchenError::Internal`] when the stored JSON cannot
/// be parsed.
pub fn resolve_runtime_kds_plan(
    conn: &rusqlite::Connection,
    store_id: &str,
) -> Result<Option<Value>, KitchenError> {
    // Invisible-only supplement: a zero-width store id passes the
    // identity gate, misses the settings lookup and would report
    // the legacy no-plan path instead of refusing.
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
    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{store_id}");
    let Some(json) = kasirmu_core::Settings::get(conn, &key)? else {
        return Ok(None);
    };
    let plan: Value = serde_json::from_str(&json)
        .map_err(|e| KitchenError::Internal(format!("parse topology runtime plan: {e}")))?;
    Ok(Some(plan))
}

/// Return whether a scoped runtime plan should create KDS tickets.
///
/// A missing runtime plan is the legacy compatibility path. Once a runtime
/// plan exists, an empty POS -> KDS target list means routing is intentionally
/// disabled and must not create an untargeted ticket.
pub fn should_create_kds_tickets(runtime_targets: Option<&[String]>) -> bool {
    runtime_targets.is_none_or(|targets| !targets.is_empty())
}

/// One kitchen chit to print: an order routed at a KDS endpoint through a
/// specific hardware printer node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdsChitJob {
    /// KDS order the chit belongs to.
    pub order_id: String,
    /// KDS workspace instance that received the ticket.
    pub kds_instance_id: String,
    /// Hardware instance (registry printer id) to print it on.
    pub hardware_instance_id: String,
}

/// Find the hardware endpoints attached to each selected KDS instance.
pub fn runtime_kds_hardware_targets(
    plan: &Value,
    kds_instance_ids: &[String],
) -> Vec<(String, String)> {
    let mut targets = Vec::new();
    let Some(routes) = plan.get("routes").and_then(Value::as_array) else {
        return targets;
    };
    for route in routes {
        let Some(source) = route.get("source_instance_id").and_then(Value::as_str) else {
            continue;
        };
        // Twin of the operation-route kind gate: ticket-routing
        // ends at a hardware node only, and the compiler annotates
        // that target_node_kind="hardware". An annotated
        // non-hardware target is not a printer endpoint; a legacy
        // route without the annotation keeps selecting as before.
        let target_is_hardware = match route.get("target_node_kind") {
            None => true,
            Some(kind) => kind.as_str() == Some("hardware"),
        };
        let is_ticket_route = kds_instance_ids.iter().any(|id| id == source)
            && route.get("from_port_id").and_then(Value::as_str) == Some("ticket-out")
            && route.get("to_port_id").and_then(Value::as_str) == Some("ticket-in")
            && route.get("relationship_type").and_then(Value::as_str) == Some("ticket-routing")
            && target_is_hardware;
        if !is_ticket_route {
            continue;
        }
        let Some(hardware) = route.get("target_instance_id").and_then(Value::as_str) else {
            continue;
        };
        // Same non-route rule as target selection: a blank hardware
        // id would build a chit job no printer can ever claim.
        if foundation::identity::classify_identity(hardware).is_err()
            || foundation::identity::is_blank_identity(hardware)
        {
            continue;
        }
        let pair = (source.to_owned(), hardware.to_owned());
        if !targets.iter().any(|existing| existing == &pair) {
            targets.push(pair);
        }
    }
    targets
}

/// Cross every order with every KDS-to-hardware route, deduplicated
/// per (order, hardware endpoint): two KDS instances routed to the
/// same printer build one job for a ticket, not two identical chits
/// on that printer (the chit names no station or instance, so a
/// second copy reads as a second order to cook). The first routed
/// instance is kept on the surviving job.
pub fn build_kds_chit_jobs(
    orders: &[KdsOrder],
    kds_instance_ids: &[String],
    plan: &Value,
) -> Vec<KdsChitJob> {
    let hardware_targets = runtime_kds_hardware_targets(plan, kds_instance_ids);
    let mut seen = std::collections::HashSet::with_capacity(orders.len() * hardware_targets.len());
    let mut jobs = Vec::with_capacity(orders.len() * hardware_targets.len());
    for order in orders {
        for (kds_instance_id, hardware_instance_id) in &hardware_targets {
            if seen.insert((order.id.as_str(), hardware_instance_id.as_str())) {
                jobs.push(KdsChitJob {
                    order_id: order.id.clone(),
                    kds_instance_id: kds_instance_id.clone(),
                    hardware_instance_id: hardware_instance_id.clone(),
                });
            }
        }
    }
    jobs
}

#[cfg(test)]
#[path = "runtime_plan_tests.rs"]
mod tests;
