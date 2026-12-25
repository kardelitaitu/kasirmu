//! Catalog-adjacent commands — category CRUD and stock inspection.
//!
//! `run_category`/`run_inventory` are thin clap-action dispatchers over
//! the `Store` facade; adjustments keep the deprecation allow because
//! the CLI intentionally exposes the legacy adjust door.

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::CoreError;
use kasirmu_core::db::Store;

use crate::cli::{CategoryAction, CategoryArgs, InventoryAction, InventoryArgs};
use crate::error::CliError;

/// Dispatch a category subcommand.
pub(crate) fn run_category(conn: &Connection, args: CategoryArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        CategoryAction::List { limit, offset } => run_category_list(&store, limit, offset),
        CategoryAction::Get { id } => run_category_get(&store, &id),
        CategoryAction::Create { id, name, colour } => {
            run_category_create(&store, &id, &name, &colour)
        }
        CategoryAction::Delete { id } => run_category_delete(&store, &id),
    }
}

/// List all categories.
pub(crate) fn run_category_list(
    store: &Store<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<()> {
    let (limit, offset) = crate::commands::page_bounds(limit, offset)?;
    // Probe one extra row so a full page can say it was cut, without a
    // second COUNT query. `limit < 0` keeps the unpaged default.
    let probe = if limit < 0 { -1 } else { limit + 1 };
    let mut rows = store
        .list_categories_bounded(probe, offset)
        .context("listing categories")?;
    let truncated = limit >= 0 && rows.len() as i64 > limit;
    if truncated {
        rows.truncate(limit as usize);
        crate::output::status_line(format_args!(
            "truncated to {limit} row(s); pass --offset {} to continue",
            offset + limit
        ));
    }

    let categories = rows;

    if crate::output::is_json() {
        crate::output::json(&categories)?;
        return Ok(());
    }

    if categories.is_empty() {
        println!("No categories found.");
        return Ok(());
    }

    println!("{:<24} {:<24}  Colour", "ID", "Name");
    println!("{:-<24} {:-<24}  {:-}", "", "", "");

    for c in &categories {
        println!("{:<24} {:<24}  {}", c.id, c.name, c.colour);
    }

    Ok(())
}

/// Print one category.
pub(crate) fn run_category_get(store: &Store<'_>, id: &str) -> Result<()> {
    match store.get_category(id).context("looking up category")? {
        Some(c) => {
            if crate::output::is_json() {
                crate::output::json(&c)?;
                return Ok(());
            }
            println!("ID:     {}", c.id);
            println!("Name:   {}", c.name);
            println!("Colour: {}", c.colour);
        }
        None => {
            return Err(CliError::not_found("category", id).into());
        }
    }
    Ok(())
}

/// Create a category.
pub(crate) fn run_category_create(
    store: &Store<'_>,
    id: &str,
    name: &str,
    colour: &str,
) -> Result<()> {
    let cat = store
        .create_category(id, name, colour, "")
        .map_err(|e| CliError::from_core(&e))?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "id": cat.id,
        "name": cat.name,
    }))? {
        println!("Created category: {} ({})", cat.name, cat.id);
    }
    Ok(())
}

/// Delete a category.
pub(crate) fn run_category_delete(store: &Store<'_>, id: &str) -> Result<()> {
    store.delete_category(id).map_err(|e| match &e {
        CoreError::NotFound { .. } => CliError::not_found("category", id),
        _ => CliError::from_core(&e),
    })?;

    if !crate::output::mutation(serde_json::json!({"ok": true, "id": id}))? {
        println!("Deleted category: {id}");
    }
    Ok(())
}

/// Dispatch an inventory subcommand.
pub(crate) fn run_inventory(conn: &Connection, args: InventoryArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        InventoryAction::Get { sku } => run_inventory_get(&store, &sku),
        InventoryAction::Adjust { sku, delta } => run_inventory_adjust(&store, &sku, delta),
    }
}

/// Print current stock for one SKU.
pub(crate) fn run_inventory_get(store: &Store<'_>, sku: &str) -> Result<()> {
    let product = store.get_product(sku).context("looking up product")?;

    match product {
        Some(p) => {
            if crate::output::is_json() {
                crate::output::json(&p)?;
                return Ok(());
            }
            println!("SKU:    {}", p.product.sku.as_str());
            println!("Name:   {}", p.product.name);
            // CLI-INVENTORY-GET-NON-RETAIL-01: an untracked product (service,
            // or restaurant menu item) carries no finished-goods stock, and
            // `product get` already says `(no inventory)` for it. Printing
            // `Stock: 0` here read as "sold out" for a product that is
            // orderable by default and that `inventory adjust` now refuses to
            // touch. Say what is true instead.
            if p.product.product_type.tracks_inventory() {
                let qty = p.stock_qty.unwrap_or(0);
                println!("Stock:  {qty}");
            } else {
                println!(
                    "Stock:  (not tracked for product type '{}')",
                    p.product.product_type.as_str()
                );
            }
        }
        None => {
            return Err(CliError::not_found("product", sku).into());
        }
    }

    Ok(())
}

/// The reason a CLI stock adjustment records in the delta ledger. Named, not
/// free text, so an operator can separate a hand adjustment from the register's
/// sales movements with one query.
pub(crate) const CLI_ADJUST_REASON: &str = "cli-inventory-adjust";

/// Adjust stock by `delta`.
///
/// CLI-INVENTORY-ADJUST-UNATTRIBUTED-01: this was the LAST live caller of the
/// deprecated `adjust_stock` wrapper, and it passed neither a reason nor an
/// actor — every CLI adjustment landed in `stock_movements` and the audit log
/// as `reason NULL`, `source_user_id NULL`, user `system`, which is also what a
/// machine reaper looks like. The wrapper still owns the read (its ADR-19 §3.4
/// demotion is a deferred design item, per its own doc comment), but the reason
/// and the actor are free to supply and the ledger is what an operator reads
/// when stock does not match the shelf.
#[allow(deprecated)]
pub(crate) fn run_inventory_adjust(store: &Store<'_>, sku: &str, delta: i64) -> Result<()> {
    // CLI-INVENTORY-ZERO-DELTA-01: a zero delta was accepted, wrote a
    // zero-delta `stock_movements` row and printed "Stock restocked … new
    // qty: N" with exit 0 — a hand adjustment that changes nothing. Refuse
    // before opening a write; a no-op is not an adjustment.
    if delta == 0 {
        return Err(CliError::Validation {
            field: "delta",
            message: format!(
                "inventory adjust needs a non-zero delta for {sku} (positive restocks, negative removes); got 0 — nothing was changed"
            ),
        }
        .into());
    }
    // CLI-INVENTORY-ADJUST-NON-RETAIL-01: a service or restaurant product
    // carries no finished-goods stock (`ProductType::tracks_inventory()` is
    // false; `create_product` writes no inventory row and `product get` prints
    // `(no inventory)`), but the adjust writer never asked the type, so a hand
    // adjustment created a stock_summary/inventory row for it. That row then
    // flipped `is_in_stock()` from its "untracked products are orderable by
    // default" branch into `qty > 0` — one negative adjustment could make a
    // dish or service item read out of stock. Restaurant stock is its recipe
    // ingredients, and those are adjusted by SKU directly; a `service` has no
    // stock at all. Refuse before writing.
    let product = store
        .get_product(sku)
        .context("looking up product")?
        .ok_or_else(|| CliError::not_found("product", sku))?;
    let product_type = product.product.product_type;
    if !product_type.tracks_inventory() {
        return Err(CliError::Validation {
            field: "product_type",
            message: format!(
                "inventory adjust refuses {sku}: its product type '{}' does not track finished-goods stock (only 'retail' does). A restaurant item's stock is its recipe ingredients, and a service has no stock — adjust the ingredient SKU instead. Nothing was changed.",
                product_type.as_str()
            ),
        }
        .into());
    }
    let new_qty = store
        .adjust_stock_with_reason(sku, delta, Some(CLI_ADJUST_REASON), None, Some("system"))
        .map_err(|e| match &e {
            CoreError::NotFound { .. } => CliError::not_found("product", sku),
            _ => CliError::from_core(&e),
        })?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "sku": sku,
        "delta": delta,
        "qty": new_qty,
    }))? {
        let verb = if delta >= 0 { "restocked" } else { "sold" };
        println!("Stock {verb} for {sku} (delta: {delta:+}) — new qty: {new_qty}");
    }
    Ok(())
}
