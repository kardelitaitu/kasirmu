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

/// Dispatch a category subcommand.
pub(crate) fn run_category(conn: &Connection, args: CategoryArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        CategoryAction::List => run_category_list(&store),
        CategoryAction::Get { id } => run_category_get(&store, &id),
        CategoryAction::Create { id, name, colour } => {
            run_category_create(&store, &id, &name, &colour)
        }
        CategoryAction::Delete { id } => run_category_delete(&store, &id),
    }
}

/// List all categories.
pub(crate) fn run_category_list(store: &Store<'_>) -> Result<()> {
    let categories = store.list_categories().context("listing categories")?;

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
            println!("ID:     {}", c.id);
            println!("Name:   {}", c.name);
            println!("Colour: {}", c.colour);
        }
        None => {
            println!("Category not found: {id}");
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
        .map_err(|e| match &e {
            CoreError::Validation { message, .. } => anyhow::anyhow!("Validation error: {message}"),
            CoreError::Conflict { entity, field } => {
                anyhow::anyhow!("Conflict: {entity} already exists ({field})")
            }
            _ => anyhow::anyhow!("Error: {e}"),
        })?;

    println!("Created category: {} ({})", cat.name, cat.id);
    Ok(())
}

/// Delete a category.
pub(crate) fn run_category_delete(store: &Store<'_>, id: &str) -> Result<()> {
    store.delete_category(id).map_err(|e| match &e {
        CoreError::NotFound { .. } => anyhow::anyhow!("Category not found: {id}"),
        _ => anyhow::anyhow!("Error: {e}"),
    })?;

    println!("Deleted category: {id}");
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
            let qty = p.stock_qty.unwrap_or(0);
            println!("SKU:    {}", p.product.sku.as_str());
            println!("Name:   {}", p.product.name);
            println!("Stock:  {qty}");
        }
        None => {
            println!("Product not found: {sku}");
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
        anyhow::bail!(
            "inventory adjust needs a non-zero delta for {sku} (positive restocks, negative removes); got 0 — nothing was changed"
        );
    }
    let new_qty = store
        .adjust_stock_with_reason(sku, delta, Some(CLI_ADJUST_REASON), None, Some("system"))
        .map_err(|e| match &e {
            CoreError::NotFound { .. } => anyhow::anyhow!("Product not found: {sku}"),
            CoreError::Validation { message, .. } => anyhow::anyhow!("Validation error: {message}"),
            _ => anyhow::anyhow!("Error: {e}"),
        })?;

    let verb = if delta >= 0 { "restocked" } else { "sold" };
    println!("Stock {verb} for {sku} (delta: {delta:+}) — new qty: {new_qty}");
    Ok(())
}
