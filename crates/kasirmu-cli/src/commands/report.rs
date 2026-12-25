//! Window reports: per-product margin (`report margin`).
//!
//! The aggregate itself lives in `kasirmu_core` so the CLI, the bridge and the
//! shells can share one store-local date definition (REP-03). This module only
//! validates the two `YYYY-MM-DD` bounds, renders the text table, and keeps the
//! JSON lane to the bare array the other read lanes use.
//!
//! `--from` and `--to` are both required and inclusive; a lone or inverted
//! bound is a field-named validation error (exit 4), never a silent empty
//! report.

use anyhow::Result;
use chrono::NaiveDate;
use kasirmu_core::Currency;

use crate::error::CliError;

/// Run `report <action>`.
pub(crate) fn run_report(conn: &rusqlite::Connection, args: &crate::cli::ReportArgs) -> Result<()> {
    match &args.action {
        crate::cli::ReportAction::Margin { from, to } => run_margin(conn, from, to),
    }
}

/// Print (or emit as JSON) per-product margin for an inclusive window.
fn run_margin(conn: &rusqlite::Connection, from: &str, to: &str) -> Result<()> {
    let (from, to) = window(from, to)?;
    let store = kasirmu_core::db::Store::new(conn);
    let rows = store.product_margins_between(&from, &to)?;

    if crate::output::is_json() {
        crate::output::json(&rows)?;
        return Ok(());
    }

    if rows.is_empty() {
        println!("No completed sale lines between {from} and {to}.");
        return Ok(());
    }

    println!(
        "{:<16} {:<24} {:>6} {:>14} {:>14} {:>14} {:>9}",
        "SKU", "Name", "Qty", "Revenue", "Cost", "Margin", "Margin %"
    );
    for row in &rows {
        let currency = row
            .currency
            .parse::<Currency>()
            .map(|c| super::format_money_with_code(row.revenue_minor, c))
            .unwrap_or_else(|_| format!("{} {}", row.revenue_minor, row.currency));
        let cost = row
            .currency
            .parse::<Currency>()
            .map(|c| super::format_money_with_code(row.cost_minor, c))
            .unwrap_or_else(|_| format!("{} {}", row.cost_minor, row.currency));
        let margin = row
            .currency
            .parse::<Currency>()
            .map(|c| super::format_money_with_code(row.margin_minor, c))
            .unwrap_or_else(|_| format!("{} {}", row.margin_minor, row.currency));
        println!(
            "{:<16} {:<24} {:>6} {:>14} {:>14} {:>14} {:>8.2}%",
            row.sku, row.name, row.qty, currency, cost, margin, row.margin_percent
        );
    }
    Ok(())
}

/// Validate the two bounds and return them as canonical `YYYY-MM-DD`.
fn window(from: &str, to: &str) -> Result<(String, String)> {
    let parse = |field: &'static str, value: &str| -> Result<NaiveDate> {
        NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| {
            CliError::Validation {
                field,
                message: format!(
                    "invalid date '{value}': expected YYYY-MM-DD (for example 2026-12-25)"
                ),
            }
            .into()
        })
    };
    let from = parse("from", from)?;
    let to = parse("to", to)?;
    if from > to {
        return Err(CliError::Validation {
            field: "from",
            message: format!("--from {from} must be on or before --to {to}"),
        }
        .into());
    }
    Ok((
        from.format("%Y-%m-%d").to_string(),
        to.format("%Y-%m-%d").to_string(),
    ))
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
