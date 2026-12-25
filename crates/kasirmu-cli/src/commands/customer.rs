//! Customer commands.
//!
//! `run_customer` dispatches the clap customer actions onto the `Store`
//! facade; create validates optional email/phone through the `foundation`
//! value types before writing.

use anyhow::{Context, Result};
use rusqlite::Connection;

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

    let customers = rows;

    if crate::output::is_json() {
        crate::output::json(&customers)?;
        return Ok(());
    }

    if customers.is_empty() {
        println!("No customers found.");
        return Ok(());
    }

    println!(
        "{:<40} {:<24} {:<30} {:<16}",
        "ID", "Name", "Email", "Phone"
    );
    println!("{:-<40} {:-<24} {:-<30} {:-<16}", "", "", "", "");

    for c in &customers {
        let email = c.email.as_ref().map(|e| e.as_str()).unwrap_or("-");
        let phone = c.phone.as_ref().map(|p| p.as_str()).unwrap_or("-");
        println!("{:<40} {:<24} {:<30} {:<16}", c.id, c.name, email, phone);
    }

    Ok(())
}

/// Print one customer.
pub(crate) fn run_customer_get(store: &Store<'_>, id: &str) -> Result<()> {
    match store.get_customer(id).context("looking up customer")? {
        Some(c) => {
            if crate::output::is_json() {
                crate::output::json(&c)?;
                return Ok(());
            }
            println!("ID:      {}", c.id);
            println!("Name:    {}", c.name);
            println!(
                "Email:   {}",
                c.email.as_ref().map(|e| e.as_str()).unwrap_or("(none)")
            );
            println!(
                "Phone:   {}",
                c.phone.as_ref().map(|p| p.as_str()).unwrap_or("(none)")
            );
            println!("Points:  {}", c.loyalty_points);
            println!(
                "Spent:   {}",
                format_customer_spent(c.total_spent_minor, &c.currency)
            );
            println!("Notes:   {}", c.notes);
            println!("Created: {}", c.created_at);
            println!("Updated: {}", c.updated_at);
        }
        None => {
            return Err(CliError::not_found("customer", id).into());
        }
    }
    Ok(())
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
