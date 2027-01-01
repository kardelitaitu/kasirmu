//! Accounting-period close and reopen.
//!
//! Closing a period is an operational lock, not a report: posting refuses any
//! journal whose date falls inside a closed window, so a closed month cannot
//! change afterwards without an explicit reopen. Periods are keyed by
//! `(tenant, currency, starts_on)` and a closed window is the row whose
//! `closed_at` is set.
//!
//! The lock is enforced in [`crate::ledger_store::post_journal_in_tx`] through
//! [`ensure_period_open`], immediately before the header insert and after the
//! idempotent-retry check, so a retried journal stays idempotent while a new
//! posting into a closed window is refused.

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};

use crate::ledger_store::LedgerStoreError;

/// One accounting period window for a tenant and currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerPeriod {
    /// Stable identifier derived from tenant, currency, and start date.
    pub id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Period currency.
    pub currency: String,
    /// First day included, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last day included, `YYYY-MM-DD`.
    pub ends_on: String,
    /// UTC instant the period was closed, if it is closed.
    pub closed_at: Option<String>,
    /// Operator who closed it, when recorded.
    pub closed_by: Option<String>,
}

fn period_id(tenant_id: &str, currency: &str, starts_on: &str) -> String {
    format!("period:{tenant_id}:{currency}:{starts_on}")
}

fn parse_day(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

/// Close (or re-close) a period window for one tenant and currency.
///
/// The window includes both ends. Re-closing the same `starts_on` updates the
/// end date and the closer instead of inserting a second row.
pub fn close_period(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    starts_on: &str,
    ends_on: &str,
    closed_by: Option<&str>,
) -> Result<LedgerPeriod, LedgerStoreError> {
    let (Some(start), Some(end)) = (parse_day(starts_on), parse_day(ends_on)) else {
        return Err(LedgerStoreError::InvalidPeriodRange {
            starts_on: starts_on.to_string(),
            ends_on: ends_on.to_string(),
        });
    };
    if start > end {
        return Err(LedgerStoreError::InvalidPeriodRange {
            starts_on: starts_on.to_string(),
            ends_on: ends_on.to_string(),
        });
    }
    let start_text = start.format("%Y-%m-%d").to_string();
    let end_text = end.format("%Y-%m-%d").to_string();
    let id = period_id(tenant_id, currency, &start_text);
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO ledger_periods (id, tenant_id, currency, starts_on, ends_on, closed_at, closed_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (tenant_id, currency, starts_on) DO UPDATE SET
             ends_on = excluded.ends_on,
             closed_at = excluded.closed_at,
             closed_by = excluded.closed_by",
        params![
            id,
            tenant_id,
            currency,
            start_text,
            end_text,
            chrono::Utc::now().to_rfc3339(),
            closed_by,
        ],
    )?;
    tx.commit()?;
    let period = read_period(conn, tenant_id, currency, &start_text)?
        .ok_or_else(|| LedgerStoreError::Database(rusqlite::Error::QueryReturnedNoRows))?;
    Ok(period)
}

/// Reopen a closed period by clearing its closed marker.
///
/// Returns whether a closed row was reopened.
pub fn reopen_period(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    starts_on: &str,
) -> Result<bool, LedgerStoreError> {
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE ledger_periods SET closed_at = NULL, closed_by = NULL
         WHERE tenant_id = ?1 AND currency = ?2 AND starts_on = ?3 AND closed_at IS NOT NULL",
        params![tenant_id, currency, starts_on],
    )?;
    tx.commit()?;
    Ok(changed > 0)
}

/// List every period window for one tenant and currency, newest start first.
pub fn list_periods(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
) -> Result<Vec<LedgerPeriod>, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT id, tenant_id, currency, starts_on, ends_on, closed_at, closed_by
         FROM ledger_periods
         WHERE tenant_id = ?1 AND currency = ?2
         ORDER BY starts_on DESC",
    )?;
    let rows = statement.query_map(params![tenant_id, currency], |row| {
        Ok(LedgerPeriod {
            id: row.get(0)?,
            tenant_id: row.get(1)?,
            currency: row.get(2)?,
            starts_on: row.get(3)?,
            ends_on: row.get(4)?,
            closed_at: row.get(5)?,
            closed_by: row.get(6)?,
        })
    })?;
    let periods = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(periods)
}

fn read_period(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    starts_on: &str,
) -> Result<Option<LedgerPeriod>, LedgerStoreError> {
    let period = conn
        .query_row(
            "SELECT id, tenant_id, currency, starts_on, ends_on, closed_at, closed_by
             FROM ledger_periods
             WHERE tenant_id = ?1 AND currency = ?2 AND starts_on = ?3",
            params![tenant_id, currency, starts_on],
            |row| {
                Ok(LedgerPeriod {
                    id: row.get(0)?,
                    tenant_id: row.get(1)?,
                    currency: row.get(2)?,
                    starts_on: row.get(3)?,
                    ends_on: row.get(4)?,
                    closed_at: row.get(5)?,
                    closed_by: row.get(6)?,
                })
            },
        )
        .optional()?;
    Ok(period)
}

/// Refuse a posting whose date falls inside a closed period.
///
/// Called inside the posting transaction. A date with no closed window is
/// always open, so a store that never closes a period is unaffected.
pub fn ensure_period_open(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    posted_on: &str,
    journal_id: &str,
) -> Result<(), LedgerStoreError> {
    let periods_table: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'ledger_periods'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if periods_table.is_none() {
        return Ok(());
    }
    let closed: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_periods
             WHERE tenant_id = ?1 AND currency = ?2
               AND closed_at IS NOT NULL
               AND ?3 BETWEEN starts_on AND ends_on
             LIMIT 1",
            params![tenant_id, currency, posted_on],
            |row| row.get(0),
        )
        .optional()?;
    match closed {
        Some(period_id) => Err(LedgerStoreError::PeriodClosed {
            period_id,
            journal_id: journal_id.to_string(),
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "ledger_periods_tests.rs"]
mod tests;
