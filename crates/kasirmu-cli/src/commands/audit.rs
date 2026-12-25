/*
last audited 25-12-26 by lead (cli audit lane)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: read-only `audit list` over audit_log. Filters (window, actor, action/target/user substring, outcome) are pushed into SQL through the core's shared WHERE builder, so no CLI-side filtering can disagree with the app's audit page. Paging is limit/offset (1..=200 per page) with a truncation note; timestamps are validated as RFC 3339 before the query. `details` is re-emitted as parsed JSON, falling back to the raw string when a row does not hold JSON.
next: none | perf: N/A
*/
//! Audit-log commands: a read-only, filtered listing.

use anyhow::{Context, Result};

use kasirmu_core::AuditEntry;
use kasirmu_core::db::Store;

use crate::cli::{AuditAction, AuditArgs};
use crate::error::CliError;

/// Largest page the audit lane returns; matches the core clamp.
pub(crate) const MAX_PAGE: i64 = 200;

/// The JSON shape of one audit entry.
#[derive(serde::Serialize)]
pub(crate) struct AuditJson {
    pub(crate) id: String,
    pub(crate) user_id: String,
    pub(crate) action: String,
    pub(crate) target_type: Option<String>,
    pub(crate) target_id: Option<String>,
    pub(crate) details: serde_json::Value,
    pub(crate) outcome: String,
    pub(crate) created_at: String,
}

impl From<&AuditEntry> for AuditJson {
    fn from(entry: &AuditEntry) -> Self {
        Self {
            id: entry.id.clone(),
            user_id: entry.user_id.clone(),
            action: entry.action.clone(),
            target_type: entry.target_type.clone(),
            target_id: entry.target_id.clone(),
            // The column is TEXT holding JSON; a hand-edited or corrupt row
            // must still be printable, so a parse failure keeps the raw string.
            details: serde_json::from_str(&entry.details)
                .unwrap_or_else(|_| serde_json::Value::String(entry.details.clone())),
            outcome: entry.outcome.clone(),
            created_at: entry.created_at.clone(),
        }
    }
}

/// Dispatch an audit subcommand.
pub(crate) fn run_audit(store: &Store<'_>, args: AuditArgs) -> Result<()> {
    match args.action {
        AuditAction::List {
            limit,
            offset,
            since,
            until,
            actor,
            action,
            outcome,
        } => run_list(
            store,
            limit,
            offset,
            since.as_deref(),
            until.as_deref(),
            actor.as_deref(),
            action.as_deref(),
            outcome.as_deref(),
        ),
    }
}

/// Print one page of audit entries, newest first.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_list(
    store: &Store<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
    since: Option<&str>,
    until: Option<&str>,
    actor: Option<&str>,
    action: Option<&str>,
    outcome: Option<&str>,
) -> Result<()> {
    let (limit, offset) = page_bounds(limit, offset)?;
    let since = validate_timestamp("since", since)?;
    let until = validate_timestamp("until", until)?;
    let outcome = validate_outcome(outcome)?;

    // Probe one extra row for the truncation note; no second COUNT.
    let probe = (limit + 1) as u64;
    let mut rows = store
        .list_audit_entries_window(
            outcome.as_deref(),
            action,
            actor,
            since.as_deref(),
            until.as_deref(),
            probe,
            offset as u64,
        )
        .context("listing audit entries")?;
    let truncated = rows.len() as i64 > limit;
    if truncated {
        rows.truncate(limit as usize);
        crate::output::status_line(format_args!(
            "truncated to {limit} row(s); pass --offset {} to continue",
            offset + limit
        ));
    }

    if crate::output::is_json() {
        let rows: Vec<AuditJson> = rows.iter().map(AuditJson::from).collect();
        crate::output::json(&rows)?;
        return Ok(());
    }

    if rows.is_empty() {
        println!("No audit entries found.");
        return Ok(());
    }

    println!(
        "{:<24} {:<8} {:<20} {:<28} {:<12} User",
        "Created", "Outcome", "Action", "Target", "ID"
    );
    println!(
        "{:-<24} {:-<8} {:-<20} {:-<28} {:-<12} {:-}",
        "", "", "", "", "", ""
    );
    for entry in &rows {
        let target = match (&entry.target_type, &entry.target_id) {
            (Some(kind), Some(id)) => format!("{kind}:{id}"),
            (Some(kind), None) => kind.clone(),
            (None, Some(id)) => id.clone(),
            (None, None) => "-".to_string(),
        };
        println!(
            "{:<24} {:<8} {:<20} {:<28} {:<12} {}",
            entry.created_at, entry.outcome, entry.action, target, entry.id, entry.user_id
        );
    }
    Ok(())
}

/// Validate the `--limit`/`--offset` pair for this lane's narrower page cap.
fn page_bounds(limit: Option<i64>, offset: Option<i64>) -> Result<(i64, i64)> {
    let limit = limit.unwrap_or(50);
    if !(1..=MAX_PAGE).contains(&limit) {
        return Err(CliError::Validation {
            field: "limit",
            message: format!("limit must be 1..={MAX_PAGE}, got {limit}"),
        }
        .into());
    }
    let offset = offset.unwrap_or(0);
    if offset < 0 {
        return Err(CliError::Validation {
            field: "offset",
            message: format!("offset must be >= 0, got {offset}"),
        }
        .into());
    }
    Ok((limit, offset))
}

/// Require an RFC 3339 timestamp so a mistyped window cannot silently match
/// zero rows (SQLite compares these as TEXT, so "yesterday" is simply less
/// than every stored `2026-…` value).
fn validate_timestamp(field: &'static str, value: Option<&str>) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let parsed =
        chrono::DateTime::parse_from_rfc3339(value).map_err(|error| CliError::Validation {
            field,
            message: format!("{field} must be RFC 3339 (e.g. 2026-12-25T00:00:00Z): {error}"),
        })?;
    // Stored timestamps are `…SS.mmmZ`; SQLite compares them as TEXT, and a
    // bare `…T12:03:00Z` sorts AFTER `…T12:03:00.000Z` ('.' < 'Z'), which
    // would drop a row exactly on the boundary. Normalise to the stored shape.
    Ok(Some(
        parsed
            .with_timezone(&chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    ))
}

/// Restrict `--outcome` to the two values the audit table writes.
fn validate_outcome(value: Option<&str>) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if !matches!(value, "success" | "failure") {
        return Err(CliError::Validation {
            field: "outcome",
            message: format!("outcome must be 'success' or 'failure', got '{value}'"),
        }
        .into());
    }
    Ok(Some(value.to_string()))
}
