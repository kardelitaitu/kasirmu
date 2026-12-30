//! Sale-deduction result types (ADR-19 §2).
//!
//! When [`Store::complete_sale`](crate::db::Store) runs with multi-location
//! inventory it ALWAYS returns [`CompleteSaleResult`] — the sale is never
//! blocked by stock levels. When one or more lines had insufficient stock at
//! the resolved primary location, the `stock_warnings` field is populated so
//! the cashier UI can show a warning toast without preventing the transaction.
//!
//! [`PartialStockResult`] is kept for the retail split-fulfillment path
//! (`complete_sale_with_resolved_shortfalls`) where the cashier explicitly
//! chooses alternative locations. It is no longer returned by the primary
//! checkout path.
//!
//! These types belong in `kasirmu-core` because both the desktop-client and
//! mobile-tauri Tauri command layers deserialize and forward them to the
//! front-end without further transformation.

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::inventory::LocationId;
use crate::inventory_transaction::InventoryTransactionId;
use foundation::SaleStatus;

/// A cashier's resolution for a single shortfall — which location(s) to
/// draw from to fulfill the deficit.
///
/// Sent by the front-end Stock Shortfall dialog after the cashier picks
/// alternative locations or enters split-fulfillment quantities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedShortfall {
    /// SKU that was short (must match a Shortfall from PartialStockResult).
    pub sku: String,
    /// Per-location allocation of the quantity to deduct from each location.
    /// Sum of `qty` across all entries MUST equal the original `requested_qty`.
    pub allocations: Vec<LocationAllocation>,
}

/// A per-location quantity allocation chosen by the cashier for split fulfillment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocationAllocation {
    /// Which inventory location to deduct from.
    pub location_id: LocationId,
    /// How many units to deduct from this location (must be ≥ 0).
    pub qty: i64,
}

/// Stock availability at a specific inventory location.
///
/// Returned inside [`Shortfall::alternatives`] so the cashier UI can render
/// a per-location choice (e.g. "Warehouse A — 250 available").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationStock {
    /// FK to `inventory_locations.id`.
    pub location_id: LocationId,
    /// Human-readable location name for the cashier UI dropdown.
    pub location_name: String,
    /// Live stock on hand at this location for the relevant SKU.
    pub qty_available: i64,
}

/// A single SKU that could not be fulfilled from the resolved primary location.
///
/// Aggregated into [`PartialStockResult::shortfalls`] so the cashier sees
/// every affected line item in a single dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortfall {
    /// Product SKU that is short.
    pub sku: String,
    /// Product display name (denormalised from the cart line).
    pub product_name: String,
    /// Quantity the customer requested.
    pub requested_qty: i64,
    /// Quantity currently available at the primary location.
    pub primary_qty_available: i64,
    /// Shortfall = requested_qty - primary_qty_available (≥ 1).
    pub deficit: i64,
    /// The primary location where stock was checked.
    pub primary_location_id: LocationId,
    /// Alternative locations where this SKU has available stock.
    /// Suggested fallback sources for the cashier to choose from.
    /// Empty if no alternative location has stock.
    pub alternatives: Vec<LocationStock>,
}

/// A slim stock warning for a sale line that had insufficient stock at the
/// primary location. The sale still proceeds — stock is deducted up to the
/// available quantity and any deficit is noted here for the cashier UI.
///
/// Carried in [`CompleteSaleResult::stock_warnings`]. Never blocks a sale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StockWarning {
    /// Product SKU that had insufficient stock.
    pub sku: String,
    /// Product display name (denormalised from the cart line / BOM ingredient).
    pub product_name: String,
    /// Quantity the customer requested (or the full BOM requirement).
    pub requested_qty: i64,
    /// Quantity actually available at the primary location at checkout time.
    pub qty_available: i64,
    /// Shortfall = requested_qty − qty_available (≥ 1).
    pub deficit: i64,
}

/// Returned when the sale is committed. The cart is cleared.
///
/// The sale always completes regardless of stock levels. When one or more
/// lines had insufficient stock the `stock_warnings` field is non-empty and
/// the cashier UI should show a warning toast listing the affected SKUs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteSaleResult {
    /// The newly-created sale's primary key.
    pub sale_id: String,
    /// Always `completed`.
    pub status: SaleStatus,
    /// Human-readable receipt number for the cashier UI.
    pub receipt_number: String,
    /// The statutory document number claimed inside the sale transaction
    /// (regional slice 5), or `None` when the selling entity has no
    /// configured `document_number_sequences` series for the document kind
    /// (unconfigured deployments keep today's behavior).
    pub statutory_number: Option<String>,
    /// FK to `inventory_transactions.id` — the audit session that groups
    /// all `stock_movements` rows produced by this deduction.
    pub deduct_tx_id: InventoryTransactionId,
    /// Non-empty when one or more sale lines (or BOM ingredients) had
    /// insufficient stock at the primary location. The sale is committed
    /// regardless — this field is informational only.
    #[serde(default)]
    pub stock_warnings: Vec<StockWarning>,
}

/// Returned only by the retail split-fulfillment retry path
/// (`complete_sale_with_resolved_shortfalls`). The primary checkout
/// path no longer returns this — sales always proceed with stock
/// warnings instead of blocking.
///
/// The cashier must resolve each shortfall via the Stock Shortfall dialog
/// and retry with `complete_sale_with_resolved_shortfalls`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialStockResult {
    /// Always `true` — sentinel for the front-end to render the shortfall
    /// panel instead of the receipt screen.
    pub requires_resolution: bool,
    /// Every line item that had insufficient stock at the primary location.
    /// May be a subset of the cart's lines (some lines may have sufficed,
    /// but since the transaction is rolled back atomically, ALL lines must
    /// be re-deducted on the retry — lines that sufficed on the first pass
    /// are NOT listed here because they don't need cashier resolution).
    pub shortfalls: Vec<Shortfall>,
}

/// A single deduction to execute atomically inside a batch operation.
///
/// Used by [`Store::adjust_stock_batch`](crate::db::Store) for split-fulfillment
/// where one line item is deducted from 2+ locations simultaneously (ADR-19 §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockDeduction {
    /// Product SKU to deduct from.
    pub sku: String,
    /// FK to `inventory_locations.id` — where the stock is deducted.
    pub location_id: LocationId,
    /// Signed quantity: negative for deduction, positive for credit.
    pub delta: i64,
}

impl PartialStockResult {
    /// Convenience constructor for a single-shortfall response.
    #[must_use]
    pub fn single(shortfall: Shortfall) -> Self {
        Self {
            requires_resolution: true,
            shortfalls: vec![shortfall],
        }
    }

    /// Convenience constructor for a multi-shortfall response.
    #[must_use]
    pub fn multiple(shortfalls: Vec<Shortfall>) -> Self {
        Self {
            requires_resolution: true,
            shortfalls,
        }
    }
}

/// Allocate a requested quantity across topology-selected locations in their
/// declared route order. The first location is preferred, then later routes
/// fill the remaining quantity. `None` means the configured routes cannot
/// fulfill the request and no partial allocation should be committed.
#[must_use]
pub fn allocate_stock_in_route_order(
    requested_qty: i64,
    locations: &[LocationStock],
) -> Option<Vec<LocationAllocation>> {
    if requested_qty < 0 {
        return None;
    }

    let mut remaining = requested_qty;
    let mut allocations = Vec::new();
    for location in locations {
        if remaining == 0 {
            break;
        }
        if location.qty_available <= 0 {
            continue;
        }
        let allocated = remaining.min(location.qty_available);
        allocations.push(LocationAllocation {
            location_id: location.location_id.clone(),
            qty: allocated,
        });
        remaining = remaining.checked_sub(allocated)?;
    }

    (remaining == 0).then_some(allocations)
}

/// Plan the per-location deductions for one cashier-resolved shortfall (P5.2).
///
/// Pure: validates the allocation sum (in `i128`, so an overflowing sum
/// cannot wrap into a match), refuses any negative entry — it would be
/// skipped below, laundering extra deduction past the sum check, e.g.
/// `[10, -5]` against a request of 5 deducting 10 — skips zero entries,
/// and refuses with
/// [`CoreError::InsufficientStockAtLocation`] when a location cannot cover its share and
/// negative stock is not allowed there. The two closures supply the DB reads, so the
/// decision logic is unit-testable without a connection.
pub fn plan_resolution_deductions<A, N>(
    sku: &str,
    requested_qty: i64,
    resolution: &ResolvedShortfall,
    mut available_at: A,
    mut allow_negative_at: N,
) -> Result<Vec<StockDeduction>, CoreError>
where
    A: FnMut(&LocationId) -> Result<i64, CoreError>,
    N: FnMut(&LocationId) -> Result<bool, CoreError>,
{
    let allocs = &resolution.allocations;
    let alloc_sum: i128 = allocs.iter().map(|a| i128::from(a.qty)).sum();
    if alloc_sum != i128::from(requested_qty) || allocs.iter().any(|a| a.qty < 0) {
        return Err(CoreError::Validation {
            field: "resolutions",
            message: format!(
                "SKU {sku}: non-negative allocation sum {alloc_sum} does not match requested qty {requested_qty}"
            ),
        });
    }

    let mut deductions = Vec::new();
    for alloc in allocs.iter().filter(|a| a.qty > 0) {
        let available = available_at(&alloc.location_id)?;
        if available < alloc.qty && !allow_negative_at(&alloc.location_id)? {
            return Err(CoreError::InsufficientStockAtLocation {
                sku: sku.to_owned(),
                location_id: alloc.location_id.clone(),
                requested_delta: alloc.qty,
                available_qty: available,
            });
        }
        deductions.push(StockDeduction {
            sku: sku.to_owned(),
            location_id: alloc.location_id.clone(),
            delta: -alloc.qty,
        });
    }
    Ok(deductions)
}

#[cfg(test)]
#[path = "sale_deduction_tests.rs"]
mod tests;
