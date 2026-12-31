//! Operator reads over committed journals and the reversal correction path.
//!
//! Journals are immutable: correcting one never edits or deletes its lines.
//! [`reverse_journal`] posts the mirrored journal under its own identity, so the
//! original stays readable and the correction carries its own source key. A
//! reversal of a reversal is refused, and the reversal itself can only be
//! posted once per original journal.

use rusqlite::{Connection, OptionalExtension};

use crate::ledger::{EntryDirection, Journal};
use crate::ledger_store::{LedgerStoreError, PostStatus, load_journal, post_journal_in_tx};

/// One journal line resolved against the chart of accounts for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalLineDetail {
    /// Chart-of-accounts identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Account display name.
    pub account_name: String,
    /// Debit or credit.
    pub direction: EntryDirection,
    /// Positive minor-unit amount.
    pub amount_minor: i64,
    /// Line currency.
    pub currency: String,
}

/// One committed journal with its header and account-resolved lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalDetail {
    /// Journal identifier.
    pub id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Source event kind.
    pub source_type: String,
    /// Source event identifier.
    pub source_id: String,
    /// Posting description.
    pub description: String,
    /// Journal currency.
    pub currency: String,
    /// UTC posting timestamp.
    pub posted_at: String,
    /// Lines in insertion order.
    pub lines: Vec<JournalLineDetail>,
}

/// Load one journal with its account codes and names for display.
///
/// Returns `Ok(None)` for an unknown journal. Lines are resolved only for
/// accounts that still exist in the chart; a posted journal always references
/// them, so a missing name is reported as an empty string rather than hiding
/// the line.
pub fn journal_detail(
    conn: &Connection,
    journal_id: &str,
) -> Result<Option<JournalDetail>, LedgerStoreError> {
    let header: Option<(String, String, String, String, String, String, String)> = conn
        .query_row(
            "SELECT id, tenant_id, source_type, source_id, description, currency, posted_at
             FROM ledger_journals WHERE id = ?1",
            [journal_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .optional()?;
    let Some((id, tenant_id, source_type, source_id, description, currency, posted_at)) = header
    else {
        return Ok(None);
    };
    let mut statement = conn.prepare(
        "SELECT l.account_id, COALESCE(a.code, ''), COALESCE(a.name, ''), l.direction,
                l.amount_minor, l.currency
         FROM ledger_lines l
         LEFT JOIN ledger_accounts a ON a.id = l.account_id
         WHERE l.journal_id = ?1
         ORDER BY l.rowid",
    )?;
    let rows = statement.query_map([journal_id], |row| {
        let direction: String = row.get(3)?;
        let direction = match direction.as_str() {
            "debit" => EntryDirection::Debit,
            "credit" => EntryDirection::Credit,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(JournalLineDetail {
            account_id: row.get(0)?,
            account_code: row.get(1)?,
            account_name: row.get(2)?,
            direction,
            amount_minor: row.get(4)?,
            currency: row.get(5)?,
        })
    })?;
    let lines = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(Some(JournalDetail {
        id,
        tenant_id,
        source_type,
        source_id,
        description,
        currency,
        posted_at,
        lines,
    }))
}

/// Post the reversal journal for one committed journal.
///
/// The reversal has the stable identity `reversal:{journal_id}` and the source
/// key `reversal`/`journal_id`, so a retry returns `AlreadyPosted` instead of
/// posting twice. The original journal is loaded and validated first; a
/// reversal whose source is itself a reversal is refused.
pub fn reverse_journal(
    conn: &Connection,
    journal_id: &str,
    reason: Option<&str>,
) -> Result<PostStatus, LedgerStoreError> {
    let original: Journal = load_journal(conn, journal_id)?
        .ok_or_else(|| LedgerStoreError::Database(rusqlite::Error::QueryReturnedNoRows))?;
    if original.source_type == "reversal" {
        return Err(LedgerStoreError::ReversalOfReversal {
            journal_id: original.id.clone(),
        });
    }
    let description = match reason.map(str::trim).filter(|reason| !reason.is_empty()) {
        Some(reason) => format!(
            "Reversal of {} {}: {reason}",
            original.source_type, original.source_id
        ),
        None => format!(
            "Reversal of {} {}",
            original.source_type, original.source_id
        ),
    };
    let reversal = original.reversal(
        format!("reversal:{}", original.id),
        "reversal".to_string(),
        original.id.clone(),
        description,
    )?;
    let tx = conn.unchecked_transaction()?;
    let status = post_journal_in_tx(&tx, &reversal)?;
    tx.commit()?;
    Ok(status)
}

#[cfg(test)]
#[path = "ledger_journals_tests.rs"]
mod tests;
