//! Customer commands.
//!
//! `run_customer` dispatches the clap customer actions onto the `Store`
//! facade; create validates optional email/phone through the `foundation`
//! value types before writing.

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::Customer;
use kasirmu_core::db::Store;

use crate::cli::{CustomerAction, CustomerArgs};
use crate::error::CliError;

/// Dispatch a customer subcommand.
pub(crate) fn run_customer(conn: &Connection, args: CustomerArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        CustomerAction::List { limit, offset } => run_customer_list(&store, limit, offset),
        CustomerAction::Get { id } => run_customer_get(&store, &id),
        CustomerAction::Create {
            name,
            email,
            phone,
            notes,
        } => run_customer_create(
            &store,
            &name,
            email.as_deref(),
            phone.as_deref(),
            notes.as_deref(),
        ),
    }
}

/// List customers.
pub(crate) fn run_customer_list(
    store: &Store<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<()> {
    let (limit, offset) = crate::commands::page_bounds(limit, offset)?;
    // Probe one extra row so a full page can say it was cut, without a
    // second COUNT query. `limit < 0` keeps the unpaged default.
    let probe = if limit < 0 { -1 } else { limit + 1 };
    let mut rows = store
        .list_customers_bounded(probe, offset)
        .context("listing customers")?;
    let truncated = limit >= 0 && rows.len() as i64 > limit;
    if truncated {
        rows.truncate(limit as usize);
        crate::output::status_line(format_args!(
            "truncated to {limit} row(s); pass --offset {} to continue",
            offset + limit
        ));
    }

    println!(
        "{}",
        render_customer_list(&rows, crate::output::format().as_str())?
    );
    Ok(())
}

/// Refuse a format the customer renderers cannot emit.
///
/// The global `--format` flag only ever yields `text`/`json`, so this is
/// unreachable from the command line today; it keeps the render seam's
/// vocabulary explicit (the `sale` renderers' shape) instead of silently
/// treating an unknown spelling as text.
fn check_customer_format(format: &str, verb: &str) -> Result<()> {
    if format != "text" && format != "json" {
        anyhow::bail!("unknown format '{format}' for customer {verb}; expected one of: text, json");
    }
    Ok(())
}

/// Render the customer list as the text table or the JSON array.
///
/// Split out of `run_customer_list` (the `render_sale_list` shape): the
/// process-wide output mode is set once from `--format`, so the JSON branch
/// was unreachable from unit tests and only the black-box lane pinned it.
/// `text` is byte-for-byte the table the command printed before; `json` is
/// the same pretty array `output::json` emitted (empty store: `[]`, never
/// the text sentence).
pub(crate) fn render_customer_list(customers: &[Customer], format: &str) -> Result<String> {
    check_customer_format(format, "list")?;
    if format == "json" {
        return serde_json::to_string_pretty(customers).context("serializing customers to JSON");
    }
    if customers.is_empty() {
        return Ok("No customers found.".to_string());
    }
    let mut out = format!(
        "{:<40} {:<24} {:<30} {:<16}\n",
        "ID", "Name", "Email", "Phone"
    );
    out.push_str(&format!(
        "{:-<40} {:-<24} {:-<30} {:-<16}\n",
        "", "", "", ""
    ));
    for c in customers {
        let email = c.email.as_ref().map(|e| e.as_str()).unwrap_or("-");
        let phone = c.phone.as_ref().map(|p| p.as_str()).unwrap_or("-");
        out.push_str(&format!(
            "{:<40} {:<24} {:<30} {:<16}\n",
            c.id, c.name, email, phone
        ));
    }
    // The table's last line already ends in '\n'; trim it so the caller's
    // `println!` adds the single final newline.
    Ok(out.trim_end_matches('\n').to_string())
}

/// Print one customer.
pub(crate) fn run_customer_get(store: &Store<'_>, id: &str) -> Result<()> {
    match store.get_customer(id).context("looking up customer")? {
        Some(c) => {
            println!(
                "{}",
                render_customer_get(&c, crate::output::format().as_str())?
            );
        }
        None => {
            return Err(CliError::not_found("customer", id).into());
        }
    }
    Ok(())
}

/// Render one customer for `customer get` in `text` or `json`.
///
/// The text body is byte-for-byte the lines `run_customer_get` printed
/// before (absent contacts as `(none)`, lifetime spend through
/// `format_customer_spent`); `json` is the same pretty document
/// `output::json` emitted. See `render_customer_list` for why the seam
/// exists.
pub(crate) fn render_customer_get(customer: &Customer, format: &str) -> Result<String> {
    check_customer_format(format, "get")?;
    if format == "json" {
        return serde_json::to_string_pretty(customer).context("serializing customer to JSON");
    }
    Ok([
        format!("ID:      {}", customer.id),
        format!("Name:    {}", customer.name),
        format!(
            "Email:   {}",
            customer
                .email
                .as_ref()
                .map(|e| e.as_str())
                .unwrap_or("(none)")
        ),
        format!(
            "Phone:   {}",
            customer
                .phone
                .as_ref()
                .map(|p| p.as_str())
                .unwrap_or("(none)")
        ),
        format!("Points:  {}", customer.loyalty_points),
        format!(
            "Spent:   {}",
            format_customer_spent(customer.total_spent_minor, &customer.currency)
        ),
        format!("Notes:   {}", customer.notes),
        format!("Created: {}", customer.created_at),
        format!("Updated: {}", customer.updated_at),
    ]
    .join("\n"))
}

/// Render a customer's lifetime spend for display.
///
/// `total_spent_minor` is an `i64` count of MINOR units; the retired line
/// printed the raw integer next to the currency (`Spent:   12345 USD` for
/// $123.45), contradicting the crate's own minor-units rule and every other
/// money readout (`format_minor` in product/sale). The stored currency is a
/// free-form column, so parse it and fall back to a plain `"<minor> <code>"`
/// when it is not a valid ISO-4217 code — never panic on stored data.
pub(crate) fn format_customer_spent(total_spent_minor: i64, currency: &str) -> String {
    match std::str::FromStr::from_str(currency) {
        Ok(code) => format!(
            "{} {}",
            kasirmu_core::format_minor(total_spent_minor, code),
            currency
        ),
        Err(_) => format!("{total_spent_minor} {currency}"),
    }
}

/// Create a customer.
pub(crate) fn run_customer_create(
    store: &Store<'_>,
    name: &str,
    email: Option<&str>,
    phone: Option<&str>,
    notes: Option<&str>,
) -> Result<()> {
    if let Some(e) = email {
        foundation::Email::new(e).map_err(|e| CliError::Validation {
            field: "email",
            message: e.message,
        })?;
    }
    if let Some(p) = phone {
        foundation::Phone::new(p).map_err(|e| CliError::Validation {
            field: "phone",
            message: e.message,
        })?;
    }

    let c = store
        .create_customer(name, email, phone, notes)
        .map_err(|e| CliError::from_core(&e))?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "id": c.id,
        "name": c.name,
    }))? {
        println!("Created customer: {} ({})", c.name, c.id);
    }
    Ok(())
}
