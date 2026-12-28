//! POS cart and held-bill bridge module (Wave D / D1a) - the tauri-free half of
//! apps/desktop-tauri/src/commands/pos.rs.
//!
//! Key functions: the session-scoped cart operations, the hold / list /
//! get / delete held-cart plus open-bill group, checkout and the two
//! promotion previews. The pure helpers behind them (`tax_scope_now`,
//! the topology runtime-plan resolvers, `PaymentKind`, price/catalog
//! resolution, split stamping, the preview-cart builder and the
//! open-bill predicate) live in `modules_sales::pos_helpers` (bridge
//! ceiling bank) and are re-exported / delegated to below, so shell
//! imports and wire shapes are unchanged; what stays here is the door
//! wiring: gate order, the explicit Lock 1 / Lock 2 scoping that keeps
//! the rusqlite guard from crossing an await, and every error text,
//! mapped arm-for-arm from `PosHelperError`. Nothing here awaits while
//! a store guard is alive - the shell tauri::command futures must stay
//! Send.

// The moved halves each own their imports (`pos/cart.rs`, `pos/preview.rs`,
// `pos/checkout.rs`). What remains here is what the sibling test module
// still names directly through `use super::*`.
#[cfg(test)]
use crate::ctx::BridgeCtx;
#[cfg(test)]
use kasirmu_core::db::Store;
#[cfg(test)]
use kasirmu_core::{CartId, Currency, LineId, Money, PaymentSplitArg, Sku};

use crate::error::BridgeError;

// The pure POS helpers live in `modules_sales::pos_helpers`; re-exported
// here so shell imports (`kasirmu_bridge::pos::…`) are unchanged. The
// topology setting key keeps exactly one definition, in the module.
pub use modules_sales::pos_helpers::{
    PaymentKind, TOPOLOGY_RUNTIME_SETTING_KEY, runtime_stock_target_instances, tax_scope_now,
};

/// All warehouse target instances for a source POS instance, in
/// runtime-plan (allocation-priority) order. Delegates to
/// [`modules_sales::pos_helpers::resolve_runtime_stock_targets`].
pub fn resolve_runtime_stock_targets(
    conn: &rusqlite::Connection,
    store_id: &str,
    source_instance_id: &str,
) -> Result<Vec<String>, BridgeError> {
    Ok(modules_sales::pos_helpers::resolve_runtime_stock_targets(
        conn,
        store_id,
        source_instance_id,
    )?)
}

/// The preferred warehouse target for a source POS instance, if any.
/// Delegates to [`modules_sales::pos_helpers::resolve_runtime_stock_target`].
pub fn resolve_runtime_stock_target(
    conn: &rusqlite::Connection,
    store_id: &str,
    source_instance_id: &str,
) -> Result<Option<String>, BridgeError> {
    Ok(modules_sales::pos_helpers::resolve_runtime_stock_target(
        conn,
        store_id,
        source_instance_id,
    )?)
}

// ── Discount ─────────────────────────────────────────────────────────

mod cart;
pub use cart::{
    AddLineArgs, AddLineResult, DeductionLocationInfo, OverrideLinePriceArgs,
    OverrideLinePriceScopedArgs, PublishCourseFiredArgs, PublishCourseFiredItem,
    SetCartDiscountArgs, SetCartDiscountScopedArgs, SetLineCourseArgs, StartSaleArgs,
    StartSaleResult, add_line_scoped, catalog_unit_price, compute_cart_tax_scoped,
    get_cart_deduction_location_scoped, line_unit_price, override_cart_deduction_location_scoped,
    override_line_price_scoped, publish_course_fired_scoped, run_override_line_price_unchecked,
    run_set_line_course_unchecked, set_cart_discount_scoped, set_line_course_scoped,
    start_sale_scoped,
};

// ── Hold Orders ──────────────────────────────────────────────────────

mod hold_orders;
pub use hold_orders::{
    BILL_TYPE_OPEN_BILL, HoldCartArgs, HoldCartResult, default_bill_type, delete_held_cart_scoped,
    get_held_cart_scoped, hold_cart_scoped, is_restaurant_pos_workspace, list_held_carts_scoped,
    list_open_bills_scoped,
};

// ── Checkout & preview commands (Wave D / D1b) ──────────────────────────

mod checkout;
pub use checkout::{
    CartLineData, CompleteSaleArgs, CompleteSaleResult, CompleteSaleScopedArgs,
    CompleteSaleWithResolvedShortfallsArgs, SerialNumberArg, complete_sale_scoped,
    complete_sale_with_resolved_shortfalls_scoped, shortfall_line_unit_price,
    stamp_attempt_split_keys,
};
// The replay guard is private to `pos::checkout::replay`, but `pos_tests.rs`
// reaches it through `use super::*` to pin the re-key and validation rules
// directly. Gated to the test build so the library keeps them internal.
#[cfg(test)]
use checkout::replay::{
    ReplayVerdict, count_rekey_settlements, rekey_stem, replay_on_unique_collision, replay_verdict,
    shortfall_basket_key, validated_attempt_id,
};
#[cfg(test)]
use checkout::{invoice_number_best_effort, lock_store_db, resolve_stock_locations};

mod preview;
pub use preview::{
    PreviewLineArgs, PreviewPromotedTotalArgs, PreviewPromotedTotalFromLinesArgs,
    PreviewPromotedTotalResult, PreviewPromotionDiscount, checkout_discount_percent,
    preview_promoted_total_from_lines_scoped, preview_promoted_total_scoped,
};
// `lua_calc_line_overrides` is called by the checkout code, which lives in
// `pos/checkout.rs` and imports it from there; `build_preview_cart` is reached
// only by `pos_tests.rs` through `use super::*`, so it is gated to test builds.
#[cfg(test)]
use preview::build_preview_cart;

#[cfg(test)]
#[path = "pos_tests.rs"]
mod tests;
