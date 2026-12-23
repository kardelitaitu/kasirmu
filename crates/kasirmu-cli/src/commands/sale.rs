//! Sale inspection commands.
//!
//! `run_sale` dispatches the clap sale actions (list / get / update
//! status) onto the `Store` facade. Money is formatted through
//! `format_minor` — i64 minor units, never floats.

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::db::Store;
use kasirmu_core::{CoreError, SaleStatus, format_minor};

use crate::cli::{SaleAction, SaleArgs};
use crate::commands::format_money_with_code;

/// Dispatch a sale subcommand.
pub(crate) fn run_sale(conn: &Connection, args: SaleArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        SaleAction::List => run_sale_list(&store),
        SaleAction::Get { id, format } => run_sale_get(&store, &id, &format),
        SaleAction::UpdateStatus { id, status } => run_sale_update_status(&store, &id, &status),
    }
}

/// List sales.
pub(crate) fn run_sale_list(store: &Store<'_>) -> Result<()> {
    let sales = store.list_sales().context("listing sales")?;

    if sales.is_empty() {
        println!("No sales found.");
        return Ok(());
    }

    println!(
        "{:<40} {:>14} {:>6}  {:>10}  Date",
        "ID", "Total", "Items", "Status"
    );
    println!(
        "{:-<40} {:->14} {:->6}  {:->10}  {:-<4}",
        "", "", "", "", ""
    );

    for s in &sales {
        let total_str = format_money_with_code(s.total.minor_units, s.total.currency);
        let status_str = sale_status_word(s.status);
        let date_str = sale_date_prefix(s.created_at.as_str());
        println!(
            "{:<40} {:>14} {:>6}  {:>10}  {}",
            s.id, total_str, s.line_count, status_str, date_str
        );
    }

    Ok(())
}

/// The display prefix of a sale's `created_at` for the list view.
///
/// The column is free-form TEXT (not a constrained timestamp), so `&s[..10]`
/// PANICKED on any row whose tenth BYTE falls inside a multibyte character —
/// `abcdefgh1é9` crashed the whole `sale list` command with exit 101. Take up
/// to ten characters (the same visual width for ASCII RFC-3339 values, and
/// never a mid-codepoint split for the rest).
pub(crate) fn sale_date_prefix(created_at: &str) -> &str {
    match created_at.char_indices().nth(10) {
        Some((byte_idx, _)) => &created_at[..byte_idx],
        None => created_at,
    }
}

/// The canonical status word every CLI surface prints, and the one the
/// stored row, `sale get --format json` and `update-status` use.
///
/// CLI-SALE-STATUS-SPELLINGS-01: the CLI showed three spellings for one
/// state — `sale list` printed `done`, `sale get` printed the Rust Debug
/// `Completed`, `sale update-status` echoed `Completed`, and the stored/JSON
/// value was `completed` — so an operator copying any printed word back into
/// `update-status` got `invalid status 'Completed'` (and `done` only worked
/// because of the round-10 alias). Print the stored canonical spelling
/// everywhere; the historical `done` alias keeps parsing for old scripts.
pub(crate) fn sale_status_word(status: SaleStatus) -> &'static str {
    status.as_stored_str()
}

/// Print one sale (text or JSON).
pub(crate) fn run_sale_get(store: &Store<'_>, id: &str, format: &str) -> Result<()> {
    // CLI-SALE-GET-FORMAT-01: `--format yaml` fell through the `format ==
    // "json"` check to the text renderer and exited 0, so a script asking for
    // an unsupported format silently got text. Refuse before touching the
    // store; the two documented formats are the whole vocabulary.
    if format != "text" && format != "json" {
        anyhow::bail!("unknown format '{format}' for sale get; expected one of: text, json");
    }
    match store.get_sale(id).context("looking up sale")? {
        Some(sale) => {
            if format == "json" {
                let json =
                    serde_json::to_string_pretty(&sale).context("serializing sale to JSON")?;
                println!("{json}");
            } else {
                let total_str = format!(
                    "{} {}",
                    format_minor(sale.total.minor_units, sale.currency),
                    std::str::from_utf8(&sale.currency.0).unwrap_or("???"),
                );
                println!("ID:           {}", sale.id);
                println!("Status:       {}", sale_status_word(sale.status));
                println!("Total:        {total_str}");
                println!("Line count:   {}", sale.line_count);
                println!(
                    "Currency:     {}",
                    std::str::from_utf8(&sale.currency.0).unwrap_or("???")
                );
                println!("Created:      {}", sale.created_at);
                println!("Updated:      {}", sale.updated_at);

                if !sale.lines.is_empty() {
                    println!();
                    println!("{:<4} {:<24} {:>6} {:>10}", "#", "SKU", "Qty", "Unit");
                    println!("{:-<4} {:-<24} {:->6} {:->10}", "", "", "", "");
                    for line in &sale.lines {
                        let unit_str = format_minor(line.unit_price.minor_units, sale.currency);
                        println!(
                            "{:<4} {:<24} {:>6} {:>10}",
                            line.line_position, line.sku, line.qty, unit_str
                        );
                    }
                }
            }
        }
        None => {
            if format == "json" {
                println!("null");
            } else {
                println!("Sale not found: {id}");
            }
        }
    }

    Ok(())
}

/// Update a sale's status.
pub(crate) fn run_sale_update_status(store: &Store<'_>, id: &str, status_str: &str) -> Result<()> {
    // CLI-SALE-STATUS-DONE-ALIAS-01: `sale list` renders Completed as the
    // word `done` (the Status column), but `sale update-status <id> done`
    // rejected it with "invalid status 'done'; expected one of: pending,
    // active, completed, voided" — the status token the list shows for the
    // commonest terminal state could not be fed back to the status verb.
    // Accept `done` as the same status as `completed`; `completed` stays
    // valid, so every existing caller keeps working.
    // CLI-SALE-STATUS-SPELLINGS-01: accept any case (`Completed` is what
    // `sale get` printed before the canonical display change, and a user may
    // type either) and keep the historical `done` alias.
    let lower = status_str.to_ascii_lowercase();
    let normalized = if lower == "done" {
        "completed"
    } else {
        lower.as_str()
    };
    let to = SaleStatus::from_stored_str(normalized).ok_or_else(|| {
        anyhow::anyhow!(
            "invalid status '{status_str}'; expected one of: pending, active, completed (or done), voided"
        )
    })?;

    // CLI-SALE-VOID-LOCAL-ONLY-01: `update_sale_status` is a bare status flip.
    // For a VOID that is the wrong door — the lifecycle's `void_sale` is what
    // writes the `sale.void` audit row, cancels the kitchen tickets, and
    // enqueues the `void_sale` outbox item that carries the void to the other
    // terminals. Going through the status verb produced a sale that looked
    // voided on this till and stayed live everywhere else, with no audit trail.
    // The user/reason pair matches the `system` precedent the store's own
    // reaper path uses for a non-human actor.
    let sale = if to == SaleStatus::Voided {
        store.void_sale(id, "system", "cli status override")
    } else {
        store.update_sale_status(id, to)
    }
    .map_err(|e| match &e {
        CoreError::NotFound { .. } => anyhow::anyhow!("Sale not found: {id}"),
        CoreError::Validation { message, .. } => anyhow::anyhow!("Validation error: {message}"),
        _ => anyhow::anyhow!("{e}"),
    })?;

    println!(
        "Sale {id} status updated to {}",
        sale_status_word(sale.status)
    );
    Ok(())
}
