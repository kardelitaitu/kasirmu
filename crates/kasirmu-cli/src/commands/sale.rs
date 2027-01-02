//! Sale inspection commands.
//!
//! `run_sale` dispatches the clap sale actions (list / get / update
//! status) onto the `Store` facade. Money is formatted through
//! `format_money_with_code` — i64 minor units, never floats.

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::db::Store;
use kasirmu_core::{CoreError, Sale, SaleStatus};

use crate::cli::{SaleAction, SaleArgs};
use crate::commands::format_money_with_code;
use crate::error::CliError;

/// Dispatch a sale subcommand.
pub(crate) fn run_sale(conn: &Connection, args: SaleArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        SaleAction::List { limit, offset } => {
            run_sale_list(&store, limit, offset, crate::output::format().as_str())
        }
        SaleAction::Get { id } => run_sale_get(&store, &id, crate::output::format().as_str()),
        SaleAction::UpdateStatus { id, status } => run_sale_update_status(&store, &id, &status),
    }
}

/// List sales.
///
/// CLI-SALE-LIST-FORMAT-01: the README documented `kasir sale list|get
/// [--format text|json]`, but `sale list` had no `--format` flag at all: the
/// flag was rejected by clap with exit 2, so scripts had no machine-readable
/// listing even though `sale get --format json` existed. Add the same flag —
/// `text` stays the default and its output is unchanged; `json` prints the
/// sale headers as one JSON array (empty store: `[]`, never `No sales
/// found.`), and any other value is refused before touching the store, as
/// `sale get` does.
pub(crate) fn run_sale_list(
    store: &Store<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
    format: &str,
) -> Result<()> {
    check_sale_format(format, "list")?;
    let (limit, offset) = crate::commands::page_bounds(limit, offset)?;
    // Probe one extra row for the truncation note instead of a second COUNT.
    // `limit < 0` keeps the unbounded default. The bounded query always ties
    // equal `created_at` values by id, so a page is a partition of the order
    // the unpaged query renders.
    let probe = if limit < 0 {
        None
    } else {
        Some((limit + 1) as u64)
    };
    let page_offset = (offset > 0).then_some(offset as u64);
    let (mut sales, _) = store
        .list_sales_with_history_cap_bounded(None, probe, page_offset)
        .context("listing sales")?;
    if limit >= 0 && sales.len() as i64 > limit {
        sales.truncate(limit as usize);
        crate::output::status_line(format_args!(
            "truncated to {limit} row(s); pass --offset {} to continue",
            offset + limit
        ));
    }
    println!("{}", render_sale_list(&sales, format)?);
    Ok(())
}

/// Refuse a format `sale list`/`sale get` cannot emit before any store read.
fn check_sale_format(format: &str, verb: &str) -> Result<()> {
    if format != "text" && format != "json" {
        anyhow::bail!("unknown format '{format}' for sale {verb}; expected one of: text, json");
    }
    Ok(())
}

/// Render the sale list as the text table or the JSON array.
///
/// `text` is the exact table `run_sale_list` printed before `--format`
/// existed; `json` mirrors `sale get --format json` (same serialized `Sale`
/// fields, one array for the whole listing).
///
/// CLI-SALE-LIST-JSON-LINES-01: the list query loads sale HEADERS only and
/// leaves `lines` empty, while the JSON shape of `Sale` always carries
/// `lines: []`. Emitting that verbatim said a sale with `line_count: 3` had
/// zero line items — data the CLI never read. Each list entry therefore
/// drops the `lines` key (the header fields, including `line_count`, are
/// complete); `sale get --format json` is the surface that includes lines.
pub(crate) fn render_sale_list(sales: &[Sale], format: &str) -> Result<String> {
    check_sale_format(format, "list")?;
    if format == "json" {
        let mut value = serde_json::to_value(sales).context("serializing sales to JSON")?;
        if let Some(entries) = value.as_array_mut() {
            for entry in entries {
                if let Some(obj) = entry.as_object_mut() {
                    obj.remove("lines");
                }
            }
        }
        return serde_json::to_string_pretty(&value).context("serializing sales to JSON");
    }
    if sales.is_empty() {
        return Ok("No sales found.".to_string());
    }
    let mut out = String::default();
    out.push_str(&format!(
        "{:<40} {:>14} {:>6}  {:>10}  Date\n",
        "ID", "Total", "Items", "Status"
    ));
    out.push_str(&format!(
        "{:-<40} {:->14} {:->6}  {:->10}  {:-<4}\n",
        "", "", "", "", ""
    ));
    for s in sales {
        let total_str = format_money_with_code(s.total.minor_units, s.total.currency);
        let status_str = sale_status_word(s.status);
        let date_str = sale_date_prefix(s.created_at.as_str());
        out.push_str(&format!(
            "{:<40} {:>14} {:>6}  {:>10}  {}\n",
            s.id, total_str, s.line_count, status_str, date_str
        ));
    }
    // The table's last line already ends in '\n'; trim it so the caller's
    // `println!` adds the single final newline.
    Ok(out.trim_end_matches('\n').to_string())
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
    check_sale_format(format, "get")?;
    match store.get_sale(id).context("looking up sale")? {
        Some(sale) => {
            println!("{}", render_sale_get(&sale, format)?);
        }
        None => {
            return Err(CliError::not_found("sale", id).into());
        }
    }

    Ok(())
}

/// Render one sale for `sale get` in `text` or `json`.
///
/// The text body is hand-assembled because the line table is a fixed-width
/// summary, not the serialized `Sale`. Extracted from [`run_sale_get`] so the
/// rendered text can be asserted directly — this crate cannot capture stdout
/// in tests.
///
/// CLI-SALE-GET-LINE-CURRENCY-01: the `Unit` column printed
/// `format_minor(...)` alone (`4000`) while the `Total:` line on the same
/// screen printed `62500 IDR` and `sale list` rows carry their code — two
/// amounts in one view, only one naming its currency. Every money column of
/// the text view now carries the code (`format_money_with_code`).
///
/// CLI-SALE-GET-LINE-CURRENCY-MIXED-01: the code is the LINE's own
/// `unit_price.currency`, not the sale's. A legacy or imported row can carry
/// a line priced in another currency (sale USD, line EUR); labelling the line
/// with the sale's code printed a converted amount that was never computed.
/// The `Total:` line stays the sale's currency, as does the `Currency:` row.
pub(crate) fn render_sale_get(sale: &Sale, format: &str) -> Result<String> {
    check_sale_format(format, "get")?;
    if format == "json" {
        return serde_json::to_string_pretty(sale).context("serializing sale to JSON");
    }
    let mut out = String::default();
    let total_str = format_money_with_code(sale.total.minor_units, sale.currency);
    out.push_str(&format!("ID:           {}\n", sale.id));
    out.push_str(&format!(
        "Status:       {}\n",
        sale_status_word(sale.status)
    ));
    out.push_str(&format!("Total:        {total_str}\n"));
    out.push_str(&format!("Line count:   {}\n", sale.line_count));
    out.push_str(&format!(
        "Currency:     {}\n",
        std::str::from_utf8(&sale.currency.0).unwrap_or("???")
    ));
    out.push_str(&format!("Created:      {}\n", sale.created_at));
    out.push_str(&format!("Updated:      {}\n", sale.updated_at));

    if !sale.lines.is_empty() {
        out.push('\n');
        out.push_str(&format!(
            "{:<4} {:<24} {:>6} {:>10}\n",
            "#", "SKU", "Qty", "Unit"
        ));
        out.push_str(&format!("{:-<4} {:-<24} {:->6} {:->10}\n", "", "", "", ""));
        for line in &sale.lines {
            let unit_str =
                format_money_with_code(line.unit_price.minor_units, line.unit_price.currency);
            out.push_str(&format!(
                "{:<4} {:<24} {:>6} {:>10}\n",
                line.line_position, line.sku, line.qty, unit_str
            ));
        }
    }
    Ok(out.trim_end_matches('\n').to_string())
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
    let to = SaleStatus::from_stored_str(normalized).ok_or_else(|| CliError::Validation {
        field: "status",
        message: format!(
            "invalid status '{status_str}'; expected one of: pending, active, completed (or done), voided"
        ),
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
        CoreError::NotFound { .. } => CliError::not_found("sale", id),
        _ => CliError::from_core(&e),
    })?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "id": id,
        "status": sale_status_word(sale.status),
    }))? {
        println!(
            "Sale {id} status updated to {}",
            sale_status_word(sale.status)
        );
    }
    Ok(())
}
