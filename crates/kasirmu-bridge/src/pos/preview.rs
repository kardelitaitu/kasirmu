//! Promotion-preview commands for the POS bridge.
//!
//! These answer "what would this cart cost with these promotions?" without
//! committing anything: they rebuild a preview cart, apply the promotions and
//! return the reduced payable plus a per-promotion breakdown. The checkout half
//! (`complete_sale_*`, in [`super`]) consumes [`checkout_discount_percent`] to
//! turn the previewed percentage into the minor-unit discount it persists, so
//! the two halves agree by construction rather than by duplicated arithmetic.
//!
//! Main entry points: [`preview_promoted_total_scoped`],
//! [`preview_promoted_total_from_lines_scoped`], [`checkout_discount_percent`].

use serde::{Deserialize, Serialize};

use kasirmu_core::CartId;
use kasirmu_core::db::Store;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

use super::checkout::{lua_calc_line_overrides, resolve_plugin_discount, validate_plugin_order};
use super::tax_scope_now;

/// Arguments for previewing the promotion-reduced payable of a cart.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPromotedTotalArgs {
    /// ID of the associated cart.
    pub cart_id: CartId,
    /// Promotions to preview, in application order (they stack).
    pub promotion_ids: Vec<String>,
    /// Tip the customer is about to leave, in minor units.
    ///
    /// PREVIEW-OMITS-TIP-AND-SERVICE-01: checkout adds tip + service to the
    /// collectible total (`db/sales_tax.rs:377-386`), and the preview omitted them,
    /// so the payable the operator confirmed was short by exactly the charges. They
    /// are now part of the previewed total; promotions still price the goods only.
    #[serde(default)]
    pub tip_minor: Option<i64>,
    /// Service charge applied to the bill, in minor units.
    #[serde(default)]
    pub service_charge_minor: Option<i64>,
}

/// One promotion's discount in the preview result.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPromotionDiscount {
    /// Promotion that was applied.
    pub promotion_id: String,
    /// Discount in minor units.
    pub discount_minor: i64,
    /// Human-readable description (name + amount).
    pub description: String,
}

/// Result of previewing the promotion-reduced payable.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPromotedTotalResult {
    /// Cart total after cart discount + tax, before promotions.
    pub base_total_minor: i64,
    /// Final payable after promotions — what payment splits must cover.
    pub total_minor: i64,
    /// Per-promotion discounts in application order.
    pub discounts: Vec<PreviewPromotionDiscount>,
}

/// Lock the preview's store connection, naming a poisoned lock Internal.
///
/// One helper for all three preview lock sites: the cart door locks twice
/// (peek, then tax/promotions) with the plugin gates in between, so its
/// second lock can only fault if another thread poisons the mutex while
/// those gates run. Sharing the fault arm means the poisoned-lock pins on
/// the first lock and on the lines door fault the same body the second
/// lock rides on, instead of leaving a race-only arm unpinned.
fn lock_store_db(
    conn: &std::sync::Arc<std::sync::Mutex<rusqlite::Connection>>,
) -> Result<std::sync::MutexGuard<'_, rusqlite::Connection>, BridgeError> {
    conn.lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))
}

/// Apply the plugin's order validation and cart discount to a cart the way
/// `complete_sale_scoped` does, on a cart that is NOT persisted.
///
/// PREVIEW-SKIPS-PLUGIN-DISCOUNT-01 / PREVIEW-SKIPS-ORDER-VALIDATION-01: both
/// preview doors used to skip the plugin entirely — one built its cart from the
/// stored cart and the other from raw lines — so each showed the undiscounted
/// payable and previewed orders the checkout refuses. One function keeps the
/// two doors in step with the checkout, and the queue is SNAPSHOTTED rather than
/// drained: draining from a read-only door would leave the checkout nothing to
/// apply.
async fn apply_plugin_gates_to_cart(
    ctx: &BridgeCtx<'_>,
    session: &kasirmu_core::session::SessionContext,
    cart: &mut kasirmu_core::Cart,
) -> Result<(), BridgeError> {
    let plugin_discount = {
        let plugins = ctx.plugins.lock().await;
        match *plugins {
            Some(ref plugins) => {
                let lines: Vec<kasirmu_lua::CartLineData> = cart
                    .lines()
                    .iter()
                    .map(|cl| kasirmu_lua::CartLineData {
                        sku: cl.sku.as_str().to_owned(),
                        qty: cl.qty,
                        unit_price_minor: cl.unit_price.minor_units,
                        currency: String::from_utf8_lossy(&cl.unit_price.currency.0).into_owned(),
                    })
                    .collect();
                // The checkout refuses an order the plugin's `validate_order`
                // rejects; a preview of a sale that will be refused is a promise
                // the checkout does not keep.
                //
                // The total is priced ONCE and handed to both hooks: the cart
                // does not change between them, so a second pricing could
                // only repeat the same answer (its error arm was dead — the
                // first pricing already refused an unpriceable cart before
                // any hook ran).
                let total_minor = crate::pos::checkout::cart_total_minor_for_plugins(cart)?;
                validate_plugin_order(
                    plugins,
                    &lines,
                    total_minor,
                    &String::from_utf8_lossy(&cart.currency().0),
                )?;
                let hook = plugins
                    .apply_discount(&lines)
                    .map_err(|e| BridgeError::Internal(e.to_string()))?;
                // The checkout fires `sale.before_complete` between the legacy
                // hook and the drain, and only a handler fired THERE can queue a
                // discount (since 59d9415e0 `apply_discount` opens a fresh scope
                // and discards anything queued earlier). The preview therefore
                // fires the same event before it peeks, or it would predict the
                // pre-discount payable the checkout never charges. It still
                // SNAPSHOTS instead of draining: a read-only door that consumed
                // the queue would leave the checkout nothing to apply.
                plugins
                    .fire_sale_before_complete(
                        &lines,
                        total_minor,
                        &String::from_utf8_lossy(&cart.currency().0),
                        &session.user_id,
                    )
                    .map_err(|e| BridgeError::Internal(e.to_string()))?;
                resolve_plugin_discount(hook, plugins.pending_discounts_snapshot())?
            }
            None => None,
        }
    };
    if let Some((percent, label)) = plugin_discount {
        // The checkout refuses to APPLY a plugin discount without SALES_DISCOUNT,
        // so a preview that showed one to a caller lacking it would be predicting
        // a sale the checkout will refuse.
        ctx.require_session_permission(session, kasirmu_core::permissions::SALES_DISCOUNT)
            .await?;
        // SAFETY: `resolve_plugin_discount` validates 0..=100 on both doors.
        cart.set_discount(foundation::Percentage::new(percent).unwrap(), Some(label));
    }
    Ok(())
}

/// Price the tax and promotion discounts on a preview sale, under the
/// store lock, writing nothing.
///
/// Both preview doors end with this exact block; sharing it keeps the
/// cart door and the lines door pricing identically by construction,
/// and means the lock fault arm is the same body on both doors (the
/// cart door's second lock can only fault if the mutex is poisoned
/// while its plugin gates run, so a per-door copy left that arm
/// reachable only by racing the gates).
fn tax_and_promotion_discounts(
    conn: &std::sync::Arc<std::sync::Mutex<rusqlite::Connection>>,
    store_id: &str,
    sale: &mut kasirmu_core::Sale,
    lua_overrides: &[(String, i64, bool)],
    promotion_ids: &[String],
) -> Result<(i64, Vec<PreviewPromotionDiscount>), BridgeError> {
    let db = lock_store_db(conn)?;
    let store = Store::new(&db);
    store.compute_sale_tax_for_location(
        sale,
        lua_overrides,
        kasirmu_core::Settings::get_tax_rounding_mode(&db)?,
        Some(&tax_scope_now(&store, store_id)),
    )?;
    let base_total_minor = sale.total.minor_units;
    let apps = store.compute_checkout_promotions(sale, promotion_ids, chrono::Utc::now())?;
    let discounts = apps
        .into_iter()
        .map(|app| PreviewPromotionDiscount {
            promotion_id: app.promotion_id,
            discount_minor: app.discount_minor,
            description: app.description,
        })
        .collect();
    Ok((base_total_minor, discounts))
}

/// Preview the promotion-reduced payable for a cart without mutating it.
///
/// PROMO-3 checkout integration: the client needs the promoted total
/// BEFORE constructing payment splits (the checkout call validates splits
/// against the reduced total). This runs the same cart → sale → tax →
/// engine sequence as
/// [`complete_sale_scoped`](crate::pos::checkout::complete_sale_scoped) —
/// including plugin tax
/// overrides — but consumes no cart and writes no rows; the authoritative
/// computation still happens inside the checkout call, which re-validates
/// the splits against the freshly computed total.
pub async fn preview_promoted_total_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: PreviewPromotedTotalArgs,
) -> Result<PreviewPromotedTotalResult, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SALES_PROCESS)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    // ── Lock 1: peek the cart (do NOT delete it) ──────────────────
    let mut cart = {
        let db = lock_store_db(&conn)?;
        let store = Store::new(&db);
        store
            .load_active_cart(&args.cart_id)?
            .ok_or_else(|| BridgeError::Invalid(format!("cart not found: {}", args.cart_id)))?
    };

    // Same plugin validation + cart discount the checkout applies.
    apply_plugin_gates_to_cart(ctx, &session, &mut cart).await?;

    let mut sale = kasirmu_core::Sale::from_cart(&cart)
        .ok_or_else(|| BridgeError::Invalid("cart total overflowed i64".into()))?;
    // PREVIEW-OMITS-TIP-AND-SERVICE-01: the checkout door sets the charges and the tax
    // step folds them into the collectible total; the preview must charge the same
    // number or the payable it shows is short by exactly the tip and the service.
    sale.tip_minor = args.tip_minor.unwrap_or(0);
    sale.service_charge_minor = args.service_charge_minor.unwrap_or(0);

    // ── Plugin tax overrides (no DB lock held) ────────────────────
    let lua_overrides = lua_calc_line_overrides(ctx, &cart).await?;

    // ── Lock 2: tax + engine discounts (no writes) ────────────────
    let (base_total_minor, discounts) = tax_and_promotion_discounts(
        &conn,
        &session.store_id,
        &mut sale,
        &lua_overrides,
        &args.promotion_ids,
    )?;

    Ok(PreviewPromotedTotalResult {
        base_total_minor,
        total_minor: sale.total.minor_units,
        discounts,
    })
}

/// One cart line for the lines-based promotion preview.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLineArgs {
    /// Product SKU.
    pub sku: String,
    /// Quantity.
    pub qty: i64,
    /// Unit price in minor units.
    pub unit_price_minor: i64,
    /// ISO-4217 code of the unit price currency.
    pub unit_price_currency: String,
}

/// Arguments for previewing the promotion-reduced payable from raw lines.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPromotedTotalFromLinesArgs {
    /// Cart lines, in cart order (already in cart currency).
    pub lines: Vec<PreviewLineArgs>,
    /// Cart discount percent already applied client-side (0-100).
    pub discount_percent: i64,
    /// Promotions to preview, in application order (they stack).
    pub promotion_ids: Vec<String>,
    /// Tip the customer is about to leave, in minor units.
    #[serde(default)]
    pub tip_minor: Option<i64>,
    /// Service charge applied to the bill, in minor units.
    #[serde(default)]
    pub service_charge_minor: Option<i64>,
}

/// Narrow a wire `discount_percent` (`i64`) to the `Percentage` the cart takes.
///
/// The ONE place this narrowing happens, because the two doors that need it
/// disagreed and the disagreement moved money. `as u8` TRUNCATES rather than
/// clamps — 300 becomes 44, 256 becomes 0 — and `Percentage::new` then accepts
/// the truncated value, so an out-of-range request became a valid-but-wrong
/// discount instead of a refusal. The preview door had always clamped with
/// `.min(100)`; the shortfall checkout door had not, so a cart previewed at
/// 100% was charged at 44%.
///
/// Clamping is the right resolution of the two candidate behaviours: the
/// preview door's `.min(100)` is the one already shipped and already tested,
/// and `Percentage`'s own ceiling is 100, so "everything above the maximum
/// means the maximum" is the reading the type already commits to.
#[must_use]
pub fn checkout_discount_percent(discount_percent: i64) -> i64 {
    discount_percent.clamp(0, 100)
}

/// Build an in-memory cart mirroring the client's displayed cart for the
/// lines-based promotion preview (no persistence, no cart id needed).
pub(in crate::pos) fn build_preview_cart(
    lines: &[PreviewLineArgs],
    discount_percent: i64,
) -> Result<kasirmu_core::Cart, BridgeError> {
    let first = lines
        .first()
        .ok_or_else(|| BridgeError::Invalid("cannot preview an empty cart".into()))?;
    let parse_currency = |code: &str| -> Result<kasirmu_core::Currency, BridgeError> {
        code.parse()
            .map_err(|_| BridgeError::Invalid(format!("invalid currency code: {code}")))
    };
    let mut cart = kasirmu_core::Cart::new(parse_currency(&first.unit_price_currency)?);
    for l in lines {
        // The same caller-line guards the shortfall checkout
        // reconstruction applies: a blank SKU must refuse here
        // instead of panicking in `Sku::new` below (the F08 shape),
        // and a negative unit price must refuse as Invalid at the
        // door instead of previewing a payable below the goods.
        if l.sku.trim().is_empty() {
            return Err(BridgeError::Invalid("sku must not be empty".into()));
        }
        if l.unit_price_minor < 0 {
            return Err(BridgeError::Invalid(format!(
                "unit price must be >= 0, got {}",
                l.unit_price_minor
            )));
        }
        // F08 (round 109): qty is the caller's, and `CartLine::new` asserts it.
        if l.qty <= 0 {
            return Err(BridgeError::Invalid(format!(
                "qty must be positive, got {}",
                l.qty
            )));
        }
        cart.add_line(kasirmu_core::CartLine::new(
            kasirmu_core::Sku::new(l.sku.clone()),
            l.qty,
            kasirmu_core::Money {
                minor_units: l.unit_price_minor,
                currency: parse_currency(&l.unit_price_currency)?,
            },
        ))
        .map_err(|e| BridgeError::Invalid(format!("cart line rejected: {e}")))?;
    }
    if discount_percent > 0
        && let Some(pct) =
            foundation::Percentage::new(checkout_discount_percent(discount_percent) as u8)
    {
        cart.set_discount(pct, None);
    }
    Ok(cart)
}

/// Preview the promotion-reduced payable from raw cart lines.
///
/// PROMO-3 checkout integration: the client materializes its backend cart
/// only at the confirm step, but needs the engine-exact payable BEFORE
/// then — to show the promoted total and let split payments be entered
/// against it. Runs cart → sale → tax → engine on an in-memory cart built
/// from the caller's lines (plugin tax overrides included, so the number
/// matches what the checkout call will charge); the authoritative
/// computation still happens inside the checkout call, which re-validates
/// the splits against the freshly computed total.
pub async fn preview_promoted_total_from_lines_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: PreviewPromotedTotalFromLinesArgs,
) -> Result<PreviewPromotedTotalResult, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SALES_PROCESS)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let mut cart = build_preview_cart(&args.lines, args.discount_percent)?;
    // Same plugin validation + cart discount the checkout applies — and the
    // plugin's percent REPLACES the caller's `discount_percent` here exactly as
    // `cart.set_discount` replaces it on the checkout's persisted cart.
    apply_plugin_gates_to_cart(ctx, &session, &mut cart).await?;

    let mut sale = kasirmu_core::Sale::from_cart(&cart)
        .ok_or_else(|| BridgeError::Invalid("cart total overflowed i64".into()))?;
    // PREVIEW-OMITS-TIP-AND-SERVICE-01: the checkout door sets the charges and the tax
    // step folds them into the collectible total; the preview must charge the same
    // number or the payable it shows is short by exactly the tip and the service.
    sale.tip_minor = args.tip_minor.unwrap_or(0);
    sale.service_charge_minor = args.service_charge_minor.unwrap_or(0);

    // ── Plugin tax overrides (no DB lock held) ────────────────────
    let lua_overrides = lua_calc_line_overrides(ctx, &cart).await?;

    // ── Lock: tax + engine discounts (no writes) ──────────────────
    let (base_total_minor, discounts) = tax_and_promotion_discounts(
        &conn,
        &session.store_id,
        &mut sale,
        &lua_overrides,
        &args.promotion_ids,
    )?;

    Ok(PreviewPromotedTotalResult {
        base_total_minor,
        total_minor: sale.total.minor_units,
        discounts,
    })
}
