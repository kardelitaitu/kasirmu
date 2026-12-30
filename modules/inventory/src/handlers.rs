/*
last audited 25-07-26 by RSA-Agent (modules-inventory slice A: handlers deep read)
crate: modules-inventory | status: SAFE | lint: CLEAN
findings: MSL-3 — InventoryStockHandler deduction is tx-safe (error path drops tx, rollback) and BOM-aware. Pattern (2) FIXED in 0ae9a43bb 'fix(inventory): refuse a sale whose recipe row cannot be read' — the old `ings.flatten()` dropped row-level FromSql errors, so an empty list made the code take the simple-product arm and deduct the COMPOSITE while leaving ingredients untouched; every row must now decode (`ingredients.push(i?)`), so an unreadable recipe row refuses the sale and rolls the deduction back. Pinned by an_undecodable_recipe_row_refuses_the_sale_rather_than_mis_deducting (modules/inventory/src/handlers_tests.rs:39). Pattern (1) was DELIBERATE best-effort .ok() until the canonical-thin cell was measured: a bound canonical row too thin to absorb the sale makes the nonnegative trigger refuse the summary update, and swallowing that settled the sale with inventory deducted and SUM(stock_summary) unmoved. The summary writes now propagate, so that refusal rolls the whole deduction (and its replay receipt) back; a missing canonical row still updates zero rows (branch-only summary stale until rebuild, recorded residual). UPDATE-RETURNING no-row maps to insufficient-stock error (fail-closed, misleading message)
next: none | perf: N/A
*/
//! Event handlers for the Inventory module.
//!
//! These handlers respond to domain events published on the kernel
//! event bus. Each handler holds a reference to the shared database
//! connection so it can perform side effects atomically.

use std::sync::{Arc, Mutex};

use crate::error::InventoryError;
use crate::models::ProductType;
use foundation::contracts::{EventHandler, HandlerType, ModuleResult};
use foundation::events::SaleCompleted;
use rusqlite::Connection;
use tracing::{error, info};

/// Handler that decrements stock when a sale is completed.
///
/// For each line item in the completed sale, this handler first checks
/// if the product has a recipe (Bill of Materials) defined in the
/// `product_recipes` table. If it does, each ingredient's stock is
/// deducted by `qty × quantity_required` instead of deducting the
/// composite item itself. If no recipe exists, the handler falls back
/// to deducting the sold product's own stock directly.
///
/// A product type that does not track finished goods is skipped ONLY when it
/// has no recipe: a `service` has no stock at all, but a `restaurant` product's
/// stock IS its BOM, so a restaurant product with a recipe still deducts its
/// ingredients.
///
/// If a product is not found by SKU, the handler logs a warning
/// and continues (the product may be a non-inventory item).
#[derive(Debug)]
pub struct InventoryStockHandler {
    db: Arc<Mutex<Connection>>,
}

impl InventoryStockHandler {
    /// Create a new handler with a shared database connection.
    pub fn new(db: Arc<Mutex<Connection>>) -> Self {
        Self { db }
    }

    /// Deduct stock for a single line item, respecting BOM recipes.
    ///
    /// If `tx` is provided, all deductions run within that transaction
    /// (the caller is responsible for commit/rollback). If `tx` is None,
    /// each adjust_stock call creates its own transaction internally
    /// (legacy behavior for tests that don't need atomicity).
    ///
    /// If the product has a recipe, deduct each ingredient by
    /// `qty_sold × quantity_required`. That arm runs for EVERY product type,
    /// including `restaurant`, whose stock is its recipe rather than a finished
    /// good. Otherwise, deduct the product itself — unless the product's type
    /// does not track finished goods and it has no recipe, which is the only
    /// combination with nothing to deduct.
    ///
    /// Returns `Ok(())` if the deduction succeeded (or was skipped — an
    /// unknown SKU, or a non-inventory type carrying no recipe).
    /// Returns `Err` if a deduction failed (e.g. insufficient stock),
    /// or if the line itself is incoherent (blank SKU, non-positive
    /// quantity) — those never take the unknown-SKU skip.
    fn handle_line(
        &self,
        tx: &rusqlite::Transaction<'_>,
        sku: &str,
        qty: i64,
    ) -> Result<(), InventoryError> {
        use rusqlite::params;

        // A blank SKU is not a sale line identity: `Sku` is trimmed
        // and non-empty by construction and checkout refuses a blank
        // line SKU at the door, so one arriving here is an incoherent
        // event, not a non-inventory item. Refuse before any lookup
        // rather than taking the unknown-SKU skip below, which would
        // settle the deduction with nothing deducted.
        if sku.trim().is_empty() {
            return Err(InventoryError::validation(
                "sku",
                "sale line SKU must not be empty",
            ));
        }

        // A padded or control-bearing SKU is the same incoherent
        // identity one step on: `Sku` trims on construction and no
        // producer pads or embeds a control in an identity it
        // minted, so such a spelling can never exact-match the
        // stored row and would take the unknown-SKU skip below,
        // settling the deduction with nothing deducted for a
        // product that exists. Refuse rather than trim it into the
        // row it almost names. Interior plain space stays allowed:
        // `Sku` permits it, so a stored SKU carrying one can
        // exact-match and deduct.
        if sku.trim() != sku || sku.chars().any(char::is_control) {
            return Err(InventoryError::validation(
                "sku",
                "sale line SKU must not be whitespace-padded or contain control characters",
            ));
        }

        // A non-positive quantity is not a sale line: deducting it
        // would ADD stock (qty - (-n)) or silently succeed as a
        // no-op. Refuse before any lookup so the whole deduction
        // rolls back.
        if qty <= 0 {
            return Err(InventoryError::validation(
                "qty",
                format!("sale quantity for SKU {sku} must be positive, got {qty}"),
            ));
        }

        // O-M65: Fold product ID and product_type lookups into one query by SKU.
        let mut prod_stmt =
            tx.prepare_cached("SELECT id, product_type FROM products WHERE sku = ?1")?;
        // Only an absent row may skip; an undecodable row refuses.
        let product: Option<(String, Option<String>)> =
            match prod_stmt.query_row(params![sku], |row| Ok((row.get(0)?, row.get(1)?))) {
                Ok(row) => Some(row),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(e.into()),
            };

        let (product_id, ptype_str) = match product {
            Some((pid, pt)) => (pid, pt),
            None => {
                error!(sku, "inventory handler: product not found by SKU");
                return Ok(());
            }
        };

        // INV-BOM-01: `tracks_inventory()` is false for `Restaurant` as well as
        // `Service`, and `foundation/src/inventory.rs:126-132` says why the two
        // are not the same: a restaurant item "is prepared to order in the
        // kitchen and consume[s] stock through [its] BOM recipes (ingredients)
        // rather than pre-stocked finished goods". So the stored type alone may
        // not decide to skip the line — the kitchen holds no finished goods to
        // decrement, and `UPDATE inventory` on a restaurant product would be a
        // write to a row that is not its stock. The skip is therefore decided
        // BELOW the recipe lookup, from the combination that really means
        // "nothing to deduct": no recipe AND a type that does not track
        // finished goods.
        //
        // The unmapped case is unchanged in behaviour and keeps its own
        // warning; `unwrap_or(true)` is that same fail-open diagnostic, now
        // stated once instead of twice.
        let product_type = ptype_str.as_deref().and_then(ProductType::parse_str);
        if product_type.is_none() {
            // Fail-open diagnostic, not a control-flow change: when the stored
            // product_type cannot be mapped, the line falls through and stock is
            // deducted. `stored`
            // is logged in Debug form so NULL, "" and "RETAIL" stay
            // distinguishable — parse_str is case-sensitive and maps all three
            // to None. Whether a mislabelled row should block the deduction
            // instead is a product decision, deliberately not made here; a
            // shared helper cannot cover this site because handling it there
            // would change this control flow.
            tracing::warn!(
                sku = %sku,
                stored = ?ptype_str,
                operation = "InventoryStockHandler::handle_line",
                "unmapped product_type on sale line; stock was deducted anyway because the type could not be mapped"
            );
        }
        let tracks_finished_goods = product_type.is_none_or(|pt| pt.tracks_inventory());

        // Query recipe ingredients with joined product SKU (O-M65).
        let mut stmt = tx.prepare_cached(
            "SELECT r.ingredient_product_id, r.quantity_required, p.sku \
             FROM product_recipes r \
             LEFT JOIN products p ON r.ingredient_product_id = p.id \
             WHERE r.parent_product_id = ?1",
        )?;
        let ings = stmt.query_map(params![product_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;

        // Every row must decode. `ings.flatten()` used to drop row-level
        // `FromSql` errors on the floor, and the consequence was silent stock
        // drift on BOTH sides: an empty list makes the code below take the
        // simple-product arm, so the COMPOSITE item is deducted and its
        // INGREDIENTS are never touched — the opposite of what the recipe
        // says. Measured before the fix: a `CAKE` sale with a recipe row whose
        // `quantity_required` could not decode left the ingredient at full
        // stock and decremented the finished good (cake 5 -> 3, flour 50 -> 50).
        //
        // A row that cannot be read is an infrastructure fact, not evidence
        // that the product has no recipe, so it is refused rather than treated
        // as an absent BOM. Failing here rolls the whole sale deduction back
        // (the handler holds one transaction and `handle` propagates), which is
        // the safe direction: a sale that does not settle can be retried, stock
        // that silently drifted cannot be noticed.
        let mut ingredients = Vec::new();
        for i in ings {
            ingredients.push(i?);
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        if ingredients.is_empty() {
            // INV-BOM-01: the skip moved here from above the recipe lookup, so a
            // restaurant product with a recipe reaches the BOM arm instead of
            // returning before it. A `service` — no finished goods, no recipe —
            // still returns here, unchanged.
            if !tracks_finished_goods {
                info!(
                    sku,
                    "inventory handler: skipping non-inventory product with no recipe — no stock to deduct"
                );
                return Ok(());
            }
            // O-M64: deduction statements come from the connection's prepared-
            // statement cache (`Connection::prepare_cached`) instead of being re-
            // prepared at each site. The cache is keyed by SQL text and lives on the
            // `Connection`; `Transaction` derefs to its `Connection`, so `tx` reaches
            // the same cache the connection keeps across transactions.
            let mut update_stmt = tx.prepare_cached("UPDATE inventory SET qty = qty - ?1, updated_at = ?2 WHERE product_id = ?3 AND qty >= ?1 RETURNING qty")?;
            // The qty guard makes a shortage (or a missing stock row)
            // return no row, so it refuses as insufficient stock below.
            // Unguarded, the schema CHECK (qty >= 0) fired first and the
            // shortage surfaced as a bare database error, leaving the
            // validation arm unreachable for a stocked product. A real
            // database error still surfaces as itself.
            let new_qty: Result<i64, rusqlite::Error> =
                update_stmt.query_row(params![qty, now, &product_id], |r| r.get(0));
            match new_qty {
                Ok(q) if q >= 0 => {
                    // Scope to the canonical default location: the sale
                    // event carries no location, and stock_summary is
                    // keyed by (item_id, location_id), so an item-only
                    // update would deduct from every location row and
                    // break SUM(stock_summary) = inventory. This is the
                    // same location-less rule the sync complete-sale
                    // applier follows. A refused summary update (the
                    // nonnegative trigger on a bound canonical row too
                    // thin to absorb the sale) propagates: swallowing
                    // it settled the sale with inventory deducted and
                    // SUM(stock_summary) unmoved, diverging the two
                    // surfaces by the sold quantity.
                    tx.execute("UPDATE stock_summary SET qty = qty - ?1, updated_at = ?2 WHERE item_id = ?3 AND location_id = ?4", params![qty, now, &product_id, kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID])?;
                    info!(
                        sku,
                        qty = -qty,
                        new_qty = q,
                        "inventory handler: stock decremented for simple product"
                    );
                }
                Ok(_) | Err(rusqlite::Error::QueryReturnedNoRows) => {
                    return Err(InventoryError::validation(
                        "stock",
                        format!("insufficient stock for SKU {sku}"),
                    ));
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            for (ingredient_product_id, quantity_required, ingredient_sku) in ingredients {
                // A blank, padded, or control-bearing ingredient id
                // is a corrupt recipe identity, not a shortage:
                // product ids are minted unpadded with no controls,
                // so such a spelling can never exact-match the
                // ingredient row it almost names. Without this guard
                // the deduction UPDATE finds no inventory row and
                // refuses as insufficient stock naming the PARENT
                // (the LEFT JOIN yields no ingredient SKU), sending
                // the operator to restock the composite while the
                // recipe corruption stays invisible. Name the
                // ingredient identity itself, before any deduction.
                if ingredient_product_id.trim().is_empty()
                    || ingredient_product_id.trim() != ingredient_product_id
                    || ingredient_product_id.chars().any(char::is_control)
                {
                    return Err(InventoryError::validation(
                        "ingredient_product_id",
                        format!(
                            "recipe ingredient_product_id for SKU {sku} must not be empty, whitespace-padded, or contain control characters"
                        ),
                    ));
                }
                // Non-positive would credit stock or deduct nothing.
                if quantity_required <= 0 {
                    return Err(InventoryError::validation(
                        "quantity_required",
                        format!(
                            "recipe quantity for SKU {sku} must be positive, got {quantity_required}"
                        ),
                    ));
                }
                // Checked: an overflowing total wraps to a negative
                // deduction, which would credit the ingredient
                // instead of debiting it.
                let deduct_qty = qty.checked_mul(quantity_required).ok_or_else(|| {
                    InventoryError::validation(
                        "quantity_required",
                        format!(
                            "recipe quantity for SKU {sku} overflows: {qty} x {quantity_required}"
                        ),
                    )
                })?;
                // O-M64: same SQL text as the simple-product arm above, so this takes
                // the already-prepared statement out of the connection's cache instead
                // of preparing it once per ingredient.
                let mut update_stmt = tx.prepare_cached("UPDATE inventory SET qty = qty - ?1, updated_at = ?2 WHERE product_id = ?3 AND qty >= ?1 RETURNING qty")?;
                // Same split as the simple arm: the qty guard routes a
                // short or missing ingredient row to insufficient stock
                // instead of the schema CHECK.
                let new_qty: Result<i64, rusqlite::Error> = update_stmt
                    .query_row(params![deduct_qty, now, &ingredient_product_id], |r| {
                        r.get(0)
                    });
                match new_qty {
                    Ok(q) if q >= 0 => {
                        // Canonical-location scoping as in the simple arm.
                        tx.execute("UPDATE stock_summary SET qty = qty - ?1, updated_at = ?2 WHERE item_id = ?3 AND location_id = ?4", params![deduct_qty, now, &ingredient_product_id, kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID])?;
                        info!(
                            sku = ingredient_sku.as_deref().unwrap_or(""),
                            qty = -deduct_qty,
                            recipe_for = sku,
                            new_qty = q,
                            "inventory handler: BOM ingredient stock decremented"
                        );
                    }
                    Ok(_) | Err(rusqlite::Error::QueryReturnedNoRows) => {
                        return Err(InventoryError::validation(
                            "stock",
                            format!(
                                "insufficient stock for SKU {}",
                                ingredient_sku.as_deref().unwrap_or(sku)
                            ),
                        ));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
}

impl EventHandler<SaleCompleted> for InventoryStockHandler {
    // DEAD / test-only (see scripts/handler-classification.json): this handler is
    // constructed nowhere in production, so it deliberately stays internal_helper
    // rather than claiming a seam category it does not exercise.
    fn handler_type(&self) -> HandlerType {
        HandlerType::InternalHelper
    }

    fn handle(&self, event: &SaleCompleted) -> ModuleResult {
        // The sale_id is the dedupe identity (below), so it must name
        // a sale: blank, padded, or control-bearing ids are minted by
        // no producer, and keying a receipt on one would suppress
        // every later sale sharing that spelling as a redelivery.
        // Refuse like the incoherent line identities in handle_line.
        let sale_id = &event.sale_id;
        if sale_id.trim().is_empty()
            || sale_id.trim() != sale_id
            || sale_id.chars().any(char::is_control)
        {
            return Err(anyhow::anyhow!(
                "inventory handler: sale_id must not be empty, whitespace-padded, or contain control characters"
            ));
        }
        // An empty line list names no deduction: settling it would
        // receipt the sale_id (below) and the real delivery carrying
        // the lines would then read as a replay and deduct nothing,
        // with every delivery reporting success. Refuse before any
        // receipt so the sale_id stays free to settle.
        if event.line_items.is_empty() {
            return Err(anyhow::anyhow!(
                "inventory handler: SaleCompleted for {sale_id} carries no line items"
            ));
        }
        let mut conn = self
            .db
            .lock()
            .map_err(|e| anyhow::anyhow!("inventory handler: db lock failed: {e}"))?;
        let tx = conn.transaction()?;

        // Replay dedupe, before any deduction: SaleCompleted can be
        // delivered more than once (retries/recovery — the loyalty
        // earn path guards the same delivery), and an unguarded
        // second delivery deducts inventory and stock_summary
        // again. The receipt rides the effect-receipt ledger
        // (sync_applied_items.effect_key, UNIQUE) under this
        // handler's own namespace — deliberately NOT the sync
        // applier's `sale:<id>:deduct`, whose suppression would
        // also skip that arm's ledger movements. Inserted inside
        // the deduction transaction, so a refused sale rolls its
        // receipt back with the deduction and a retry can settle,
        // while a committed deduction and its receipt land or
        // vanish together. 0 rows inserted means a receipt already
        // exists for this sale_id; whether it settles as a replay
        // depends on the lines it names (below).
        let effect_key = format!("inventory-handler:sale:{sale_id}:deduct");
        // The receipt names the exact deduction it settled — the
        // total per SKU, length-prefixed so no SKU spelling
        // can alias another line set — in the ledger's action column.
        // A later delivery under the same sale_id is a replay only if
        // it carries the same lines; different lines under one
        // identity are two sales claiming one id (or one sale amended
        // in flight), and settling that as a no-op would silently
        // keep the first deduction and report success for the
        // second, drifting stock by the difference. The sync
        // appliers refuse the same shape as a conflict. Price/tax
        // fields are not part of the deduction, so a redelivery that
        // only reprices still reads as a replay.
        // Canonicalise by per-SKU total before naming the receipt:
        // the deduction a sale settles is its total per SKU, so a
        // redelivery whose lines arrive reordered, or with one SKU
        // split across lines differently (a producer rebuilding the
        // event on retry), is the same deduction and must read as a
        // replay, not as different lines. Totals accumulate in i128
        // so a line set whose per-SKU sum overflows i64 still names
        // itself exactly instead of wrapping into another total.
        let mut totals: std::collections::BTreeMap<&str, i128> = std::collections::BTreeMap::new();
        for line in &event.line_items {
            *totals.entry(line.sku.as_str()).or_insert(0) += i128::from(line.qty);
        }
        let mut receipt_action = String::from("inventory.sale_completed");
        for (sku, total) in totals {
            receipt_action.push_str(&format!("|{}:{}={}", sku.len(), sku, total));
        }
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO sync_applied_items (item_id, action, effect_key) \
             VALUES (?1, ?2, ?1)",
            rusqlite::params![effect_key, receipt_action],
        )?;
        if inserted == 0 {
            let recorded: Option<String> = match tx.query_row(
                "SELECT action FROM sync_applied_items WHERE effect_key = ?1",
                rusqlite::params![effect_key],
                |row| row.get(0),
            ) {
                Ok(action) => Some(action),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(e.into()),
            };
            if recorded.as_deref() == Some(receipt_action.as_str()) {
                info!(
                    sale_id,
                    "inventory handler: SaleCompleted replay ignored — stock already deducted"
                );
                return Ok(());
            }
            // No receipt under this effect key means the INSERT was
            // ignored for some other constraint (e.g. an item_id
            // collision naming a different effect): that is not a
            // replay of this deduction either, so it refuses the
            // same way rather than settling un-deducted.
            return Err(anyhow::anyhow!(
                "inventory handler: SaleCompleted for {sale_id} was already receipted with different lines; refusing to settle a different deduction under the same sale_id"
            ));
        }

        for line in &event.line_items {
            if let Err(e) = self.handle_line(&tx, &line.sku, line.qty) {
                return Err(anyhow::anyhow!(
                    "inventory handler: deduction failed for {}: {e}",
                    line.sku
                ));
            }
        }

        tx.commit()
            .map_err(|e| anyhow::anyhow!("inventory handler: transaction commit failed: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "handlers_tests.rs"]
mod tests;
