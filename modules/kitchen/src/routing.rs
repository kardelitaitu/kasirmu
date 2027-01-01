//! KDS order-routing service: resolve which devices receive an
//! order, and manage the per-restaurant routing rule sets, over a
//! caller-opened store connection.
//!
//! Moved from `kasirmu_bridge::kds_routing` (2026-12-30). Resolution
//! is read-only and emits nothing: the caller pushes to the returned
//! device ids itself. CONTRACT — callers must gate: nothing here
//! resolves a session or checks a permission; the bridge doors run
//! `kds:view` / `kds:update` first and resolve the restaurant scope
//! from the session. The pure 3-phase router stays in
//! `kasirmu_core::kds`.

use std::collections::HashMap;

use kasirmu_core::db::Store;
use kasirmu_core::kds::{KdsDevice, KdsRoutingRule, KdsRoutingRuleInput, KdsRuleMatcher};
use rusqlite::Connection;

use crate::error::KitchenError;

/// Resolve which KDS device IDs should receive an order based on its
/// line items, the restaurant's active routing rules, and the
/// registered device station bindings.
///
/// Rules supply the station for the lines they match — highest-ranked
/// active rule wins per line — and everything else falls back to the
/// product `kitchen_zone`. An empty rule set leaves routing identical
/// to the frozen 3-phase algorithm of
/// `kasirmu_core::kds::resolve_kds_targets`:
/// 1. Station-based targeting — match line item -> (rule station | zone) -> device
/// 2. Broadcast fallback — devices with empty station_ids get everything
/// 3. Catch-all — if any station has no claiming device, broadcast to all
///
/// The returned device ids are sorted, so resolving the same order
/// twice yields the identical list.
///
/// # Errors
///
/// Returns [`KitchenError::OrderNotFound`] when the order does not
/// exist, and propagates [`KitchenError::Core`] from the store reads.
pub fn resolve_targets(
    conn: &Connection,
    restaurant_pos_id: &str,
    order_id: &str,
) -> Result<Vec<String>, KitchenError> {
    let store = Store::new(conn);

    // Validate the order exists and get its line items.
    store
        .get_kds_order(order_id)?
        .ok_or_else(|| KitchenError::OrderNotFound(order_id.to_owned()))?;
    let line_items = store.get_kds_order_lines(order_id)?;

    let devices = store.list_kds_devices_for_restaurant(restaurant_pos_id)?;

    // Filter to active only.
    let active_devices: Vec<KdsDevice> = devices.into_iter().filter(|d| d.is_active).collect();

    // Explicit per-line station assignment composed over the zone
    // default. Empty rule set (the common case) keeps the outcome
    // identical to the frozen zone-only routing.
    let rules = store.list_kds_routing_rules(restaurant_pos_id)?;

    // Build a SKU -> kitchen_zone map from the product catalog. The
    // product `kitchen_zone` field serves as the "station" for
    // routing; devices declare which zones they handle via
    // `station_ids`.
    let mut sku_to_station: HashMap<String, Option<String>> = HashMap::new();
    for item in &line_items {
        if !sku_to_station.contains_key(&item.sku) {
            let zone = store.product_kitchen_zone_by_sku(&item.sku)?;
            sku_to_station.insert(item.sku.clone(), zone);
        }
    }

    // The category-matcher's fact source, built only when a live
    // category rule exists — `Tag` rules never match while tags are
    // unmodeled, and `Sku` rules need no catalog lookup at all.
    let needs_categories = rules
        .iter()
        .any(|r| r.is_active && matches!(r.matcher, KdsRuleMatcher::Category));
    let mut sku_to_category: HashMap<String, Option<String>> = HashMap::new();
    if needs_categories {
        for item in &line_items {
            if !sku_to_category.contains_key(&item.sku) {
                let category = store.product_category_id_by_sku(&item.sku)?;
                sku_to_category.insert(item.sku.clone(), category);
            }
        }
    }

    // Use the pure routing function with the real lookups. The pure
    // router collects into a HashSet, so sort here: the same order
    // must resolve to the same device order on every call, or sync
    // payloads churn and consumers diffing two resolutions see
    // phantom changes.
    let mut targets = kasirmu_core::kds::resolve_kds_targets_with_rules(
        &line_items,
        &active_devices,
        &rules,
        |sku| sku_to_station.get(sku).cloned().flatten(),
        |sku| sku_to_category.get(sku).cloned().flatten(),
    );
    targets.sort_unstable();

    Ok(targets)
}

/// List the KDS routing rules of one restaurant, highest priority
/// first (lower number = higher priority).
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn list_rules(
    conn: &Connection,
    restaurant_pos_id: &str,
) -> Result<Vec<KdsRoutingRule>, KitchenError> {
    Ok(Store::new(conn).list_kds_routing_rules(restaurant_pos_id)?)
}

/// Replace the complete KDS routing rule set of one restaurant. The
/// submitted list is the new truth (saving `[]` clears the scope);
/// ids and timestamps are server-assigned and the whole replace runs
/// in one store transaction. Returns the persisted rules as listed
/// afterwards.
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] for a rejected rule (blank
/// matcher value / target station) or a store fault.
pub fn save_rules(
    conn: &Connection,
    restaurant_pos_id: &str,
    rules: &[KdsRoutingRuleInput],
) -> Result<Vec<KdsRoutingRule>, KitchenError> {
    Ok(Store::new(conn).save_kds_routing_rules(restaurant_pos_id, rules)?)
}

#[cfg(test)]
#[path = "routing_tests.rs"]
mod tests;
