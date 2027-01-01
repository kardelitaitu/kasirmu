//! Ledger payload contract + materializers (journal, account, mapping,
//! period) for the sync push path, split out of `super` when the combined
//! sale/location/ledger file crossed its per-file size exception. The
//! public surface is re-exported from `super`, so callers keep naming
//! `materialize::…`; behaviour is unchanged by the move.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// One immutable ledger journal and its balanced lines carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerJournalPayload {
    pub(crate) id: String,
    pub(crate) source_type: String,
    pub(crate) source_id: String,
    pub(crate) description: String,
    pub(crate) currency: String,
    pub(crate) lines: Vec<LedgerJournalLinePayload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerJournalLinePayload {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) direction: String,
    pub(crate) amount_minor: i64,
    pub(crate) currency: String,
}

/// Parse a ledger journal action; malformed journal payloads are row verdicts.
pub(crate) fn parse_ledger_journal_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerJournalPayload, String>> {
    if action != "ledger.journal.upsert" {
        return None;
    }
    Some(serde_json::from_str(payload).map_err(|e| format!("ledger journal payload rejected: {e}")))
}

pub(super) fn validate_ledger_period(p: &LedgerPeriodPayload) -> Result<String, String> {
    use chrono::NaiveDate;
    let currency = p.currency.trim().to_ascii_uppercase();
    let start = NaiveDate::parse_from_str(p.starts_on.trim(), "%Y-%m-%d")
        .map_err(|_| "invalid ledger period start date")?;
    let end = NaiveDate::parse_from_str(p.ends_on.trim(), "%Y-%m-%d")
        .map_err(|_| "invalid ledger period end date")?;
    if p.id.trim().is_empty() || currency.is_empty() || start > end {
        return Err("invalid ledger period".into());
    }
    if p.closed_at.is_none() && p.closed_by.as_ref().is_some_and(|v| !v.trim().is_empty()) {
        return Err("open ledger period cannot name a closer".into());
    }
    if p.closed_by.as_ref().is_some_and(|v| v.trim().is_empty()) {
        return Err("invalid ledger period closer".into());
    }
    if p.closed_at
        .as_ref()
        .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_err())
    {
        return Err("invalid ledger period close timestamp".into());
    }
    Ok(currency)
}

pub(super) fn validate_ledger_journal(journal: &LedgerJournalPayload) -> Result<String, String> {
    if journal.id.trim().is_empty()
        || journal.source_type.trim().is_empty()
        || journal.source_id.trim().is_empty()
        || journal.lines.len() < 2
    {
        return Err("invalid ledger journal identity or line count".into());
    }
    let currency = journal.currency.trim().to_ascii_uppercase();
    if currency.is_empty() {
        return Err("ledger journal currency is required".into());
    }
    let mut debit = 0_i64;
    let mut credit = 0_i64;
    let mut line_ids = std::collections::HashSet::with_capacity(journal.lines.len());
    for line in &journal.lines {
        if !line_ids.insert(line.id.as_str()) {
            return Err("duplicate ledger line id".into());
        }
        if line.id.trim().is_empty()
            || line.account_id.trim().is_empty()
            || line.amount_minor <= 0
            || (line.direction != "debit" && line.direction != "credit")
            || line.currency.trim().to_ascii_uppercase() != currency
        {
            return Err("invalid ledger line".into());
        }
        let total = if line.direction == "debit" {
            &mut debit
        } else {
            &mut credit
        };
        *total = total
            .checked_add(line.amount_minor)
            .ok_or_else(|| "ledger total overflow".to_string())?;
    }
    if debit != credit {
        return Err(format!("unbalanced ledger journal: {debit} != {credit}"));
    }
    Ok(currency)
}

/// Validate and materialize a ledger journal atomically in SQLite.
pub(crate) fn materialize_ledger_journal_sqlite(
    conn: &Connection,
    tenant_id: &str,
    journal: &LedgerJournalPayload,
) -> Result<(), rusqlite::Error> {
    let currency =
        validate_ledger_journal(journal).map_err(rusqlite::Error::InvalidParameterName)?;
    let journal_owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_journals WHERE id = ?1",
            params![journal.id],
            |r| r.get(0),
        )
        .optional()?;
    if journal_owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger journal ID belongs to another tenant".into(),
        ));
    }
    let existing: Option<(String, String, String, String)> = conn.query_row("SELECT source_type, source_id, description, currency FROM ledger_journals WHERE id = ?1 AND tenant_id = ?2", params![journal.id, tenant_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
    if let Some((source_type, source_id, description, existing_currency)) = existing {
        if source_type == journal.source_type
            && source_id == journal.source_id
            && description == journal.description
            && existing_currency == currency
        {
            let existing_lines: Vec<(String, String, String, i64, String)> = conn
                .prepare("SELECT id, account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = ?1 ORDER BY id")?
                .query_map(params![journal.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<Result<_, _>>()?;
            // Lines are a set keyed by id: the stored side is read
            // ORDER BY id, so sort the incoming side the same way or
            // an identical replay whose lines arrive in another order
            // (debit before credit) reads as a payload mismatch.
            let mut incoming_lines: Vec<(String, String, String, i64, String)> = journal
                .lines
                .iter()
                .map(|line| {
                    (
                        line.id.clone(),
                        line.account_id.clone(),
                        line.direction.clone(),
                        line.amount_minor,
                        currency.clone(),
                    )
                })
                .collect();
            incoming_lines.sort();
            if existing_lines == incoming_lines {
                return Ok(());
            }
        }
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger journal payload mismatch".into(),
        ));
    }
    for line in &journal.lines {
        let account_ok: Option<i64> = conn.query_row("SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3 AND active = 1", params![line.account_id, tenant_id, currency], |r| r.get(0)).optional()?;
        if account_ok.is_none() {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger account missing or mismatched".into(),
            ));
        }
    }
    let source_owner: Option<String> = conn.query_row("SELECT id FROM ledger_journals WHERE tenant_id = ?1 AND source_type = ?2 AND source_id = ?3", params![tenant_id, journal.source_type, journal.source_id], |r| r.get(0)).optional()?;
    if source_owner.is_some_and(|existing| existing != journal.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger journal source already belongs to another ID".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![journal.id, tenant_id, journal.source_type, journal.source_id, journal.description, currency])?;
    for line in &journal.lines {
        let line_owner: Option<String> = conn.query_row("SELECT j.tenant_id FROM ledger_lines l JOIN ledger_journals j ON j.id = l.journal_id WHERE l.id = ?1", params![line.id], |r| r.get(0)).optional()?;
        if line_owner.is_some_and(|existing| existing != tenant_id) {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger line ID belongs to another tenant".into(),
            ));
        }
        conn.execute("INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![line.id, journal.id, line.account_id, line.direction, line.amount_minor, currency])?;
    }
    Ok(())
}

/// One ledger account carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerAccountPayload {
    pub(crate) id: String,
    pub(crate) code: String,
    pub(crate) name: String,
    pub(crate) account_type: String,
    pub(crate) currency: String,
    pub(crate) parent_id: Option<String>,
    pub(crate) active: bool,
}

/// One ledger account mapping carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerMappingPayload {
    pub(crate) id: String,
    pub(crate) currency: String,
    pub(crate) purpose: String,
    pub(crate) method: String,
    pub(crate) account_id: String,
    pub(crate) active: bool,
}

/// One accounting period carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerPeriodPayload {
    pub(crate) id: String,
    pub(crate) currency: String,
    pub(crate) starts_on: String,
    pub(crate) ends_on: String,
    pub(crate) closed_at: Option<String>,
    pub(crate) closed_by: Option<String>,
}

pub(crate) fn parse_ledger_account_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerAccountPayload, String>> {
    if action == "ledger.account.upsert" {
        Some(
            serde_json::from_str(payload)
                .map_err(|e| format!("ledger account payload rejected: {e}")),
        )
    } else {
        None
    }
}
pub(crate) fn parse_ledger_mapping_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerMappingPayload, String>> {
    if action == "ledger.mapping.upsert" {
        Some(
            serde_json::from_str(payload)
                .map_err(|e| format!("ledger mapping payload rejected: {e}")),
        )
    } else {
        None
    }
}
pub(crate) fn parse_ledger_period_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerPeriodPayload, String>> {
    if action == "ledger.period.upsert" {
        Some(
            serde_json::from_str(payload)
                .map_err(|e| format!("ledger period payload rejected: {e}")),
        )
    } else {
        None
    }
}

pub(super) fn validate_ledger_mapping(p: &LedgerMappingPayload) -> Result<String, &'static str> {
    if p.id.trim().is_empty()
        || p.currency.trim().is_empty()
        || p.purpose.trim().is_empty()
        || p.account_id.trim().is_empty()
    {
        return Err("invalid ledger mapping");
    }
    let supported = matches!(
        p.purpose.as_str(),
        "revenue"
            | "returns"
            | "tender"
            | "expense"
            | "cash"
            | "receivable"
            | "payable"
            | "cogs"
            | "inventory"
            | "tax"
    );
    if !supported {
        return Err("invalid ledger mapping purpose");
    }
    if p.purpose != "tender" && !p.method.trim().is_empty() {
        return Err("invalid ledger mapping method");
    }
    if p.purpose == "tender" && p.method.trim().is_empty() {
        return Err("invalid ledger mapping method");
    }
    Ok(p.currency.trim().to_ascii_uppercase())
}

fn validate_ledger_account(p: &LedgerAccountPayload) -> Result<String, &'static str> {
    if p.id.trim().is_empty()
        || p.code.trim().is_empty()
        || p.name.trim().is_empty()
        || p.currency.trim().is_empty()
    {
        return Err("invalid ledger account");
    }
    if !matches!(
        p.account_type.as_str(),
        "asset" | "liability" | "equity" | "revenue" | "cost_of_goods_sold" | "expense"
    ) {
        return Err("invalid ledger account type");
    }
    Ok(p.currency.trim().to_ascii_uppercase())
}

pub(crate) fn materialize_ledger_account_sqlite(
    conn: &Connection,
    tenant_id: &str,
    p: &LedgerAccountPayload,
) -> Result<(), rusqlite::Error> {
    let currency =
        validate_ledger_account(p).map_err(|e| rusqlite::Error::InvalidParameterName(e.into()))?;
    let owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_accounts WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .optional()?;
    if owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger account ID belongs to another tenant".into(),
        ));
    }
    if p.parent_id.as_deref() == Some(p.id.as_str()) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger account cannot parent itself".into(),
        ));
    }
    if let Some(parent_id) = &p.parent_id {
        let parent_ok: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3",
                params![parent_id, tenant_id, currency],
                |r| r.get(0),
            )
            .optional()?;
        if parent_ok.is_none() {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger parent missing or mismatched".into(),
            ));
        }
        let cycle: Option<i64> = conn
            .query_row(
                "WITH RECURSIVE ancestors(id) AS (SELECT ?1 UNION ALL SELECT parent_id FROM ledger_accounts JOIN ancestors ON ledger_accounts.id = ancestors.id WHERE ledger_accounts.tenant_id = ?2 AND ledger_accounts.currency = ?3 AND parent_id IS NOT NULL) SELECT 1 FROM ancestors WHERE id = ?4 LIMIT 1",
                params![parent_id, tenant_id, currency, p.id],
                |r| r.get(0),
            )
            .optional()?;
        if cycle.is_some() {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger account hierarchy cycle".into(),
            ));
        }
    }
    let code_owner: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_accounts WHERE tenant_id = ?1 AND code = ?2",
            params![tenant_id, p.code],
            |r| r.get(0),
        )
        .optional()?;
    if code_owner.is_some_and(|existing| existing != p.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger account code already belongs to another ID".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency, parent_id, active) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET code=excluded.code,name=excluded.name,account_type=excluded.account_type,currency=excluded.currency,parent_id=excluded.parent_id,active=excluded.active WHERE ledger_accounts.tenant_id=excluded.tenant_id", params![p.id, tenant_id, p.code, p.name, p.account_type, currency, p.parent_id, p.active as i64])?;
    Ok(())
}

pub(crate) fn materialize_ledger_mapping_sqlite(
    conn: &Connection,
    tenant_id: &str,
    p: &LedgerMappingPayload,
) -> Result<(), rusqlite::Error> {
    let currency =
        validate_ledger_mapping(p).map_err(|e| rusqlite::Error::InvalidParameterName(e.into()))?;
    let mapping_owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_account_mappings WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .optional()?;
    if mapping_owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger mapping ID belongs to another tenant".into(),
        ));
    }
    let method = p.method.trim().to_ascii_lowercase();
    let key_owner: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_account_mappings WHERE tenant_id = ?1 AND currency = ?2 AND purpose = ?3 AND method = ?4",
            params![tenant_id, currency, p.purpose, method],
            |r| r.get(0),
        )
        .optional()?;
    if key_owner.is_some_and(|existing| existing != p.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger mapping key already belongs to another ID".into(),
        ));
    }
    let account_ok: Option<i64> = conn.query_row("SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3 AND active = 1", params![p.account_id, tenant_id, currency], |r| r.get(0)).optional()?;
    if account_ok.is_none() {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger mapping account missing or mismatched".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_account_mappings (id,tenant_id,currency,purpose,method,account_id,active) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(tenant_id,currency,purpose,method) DO UPDATE SET id=excluded.id,account_id=excluded.account_id,active=excluded.active", params![p.id, tenant_id, currency, p.purpose, method, p.account_id, p.active as i64])?;
    Ok(())
}

pub(crate) fn materialize_ledger_period_sqlite(
    conn: &Connection,
    tenant_id: &str,
    p: &LedgerPeriodPayload,
) -> Result<(), rusqlite::Error> {
    let currency = validate_ledger_period(p).map_err(rusqlite::Error::InvalidParameterName)?;
    let period_owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_periods WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .optional()?;
    if period_owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger period ID belongs to another tenant".into(),
        ));
    }
    let window_owner: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_periods WHERE tenant_id = ?1 AND currency = ?2 AND starts_on = ?3",
            params![tenant_id, currency, p.starts_on],
            |r| r.get(0),
        )
        .optional()?;
    if window_owner.is_some_and(|existing| existing != p.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger period window already belongs to another ID".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_periods (id,tenant_id,currency,starts_on,ends_on,closed_at,closed_by) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET ends_on=excluded.ends_on,closed_at=excluded.closed_at,closed_by=excluded.closed_by WHERE ledger_periods.tenant_id=excluded.tenant_id", params![p.id, tenant_id, currency, p.starts_on, p.ends_on, p.closed_at, p.closed_by])?;
    Ok(())
}

pub(crate) async fn materialize_ledger_account_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    p: &LedgerAccountPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_account(p) {
        Ok(currency) => currency,
        Err(message) => {
            return tx
                .execute("SELECT CAST($1::text AS integer)", &[&message])
                .await
                .map(|_| ());
        }
    };
    let owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_accounts WHERE id = $1",
            &[&p.id],
        )
        .await?;
    if owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger account ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    if p.parent_id.as_deref() == Some(p.id.as_str()) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger account cannot parent itself"],
            )
            .await
            .map(|_| ());
    }
    if let Some(parent_id) = &p.parent_id {
        let parent = tx
            .query_opt(
                "SELECT 1 FROM ledger_accounts WHERE id = $1 AND tenant_id = $2 AND currency = $3",
                &[parent_id, &tenant_id, &currency],
            )
            .await?;
        if parent.is_none() {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger parent missing or mismatched"],
                )
                .await
                .map(|_| ());
        }
        let cycle = tx
            .query_opt(
                "WITH RECURSIVE ancestors(id) AS (SELECT $1::text UNION ALL SELECT parent_id FROM ledger_accounts JOIN ancestors ON ledger_accounts.id = ancestors.id WHERE ledger_accounts.tenant_id = $2 AND ledger_accounts.currency = $3 AND parent_id IS NOT NULL) SELECT 1 FROM ancestors WHERE id = $4 LIMIT 1",
                &[parent_id, &tenant_id, &currency, &p.id],
            )
            .await?;
        if cycle.is_some() {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger account hierarchy cycle"],
                )
                .await
                .map(|_| ());
        }
    }
    let code_owner = tx
        .query_opt(
            "SELECT id FROM ledger_accounts WHERE tenant_id = $1 AND code = $2",
            &[&tenant_id, &p.code],
        )
        .await?;
    if code_owner.is_some_and(|row| row.get::<_, String>(0) != p.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger account code already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency,parent_id,active) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(id) DO UPDATE SET code=EXCLUDED.code,name=EXCLUDED.name,account_type=EXCLUDED.account_type,currency=EXCLUDED.currency,parent_id=EXCLUDED.parent_id,active=EXCLUDED.active WHERE ledger_accounts.tenant_id=EXCLUDED.tenant_id", &[&p.id,&tenant_id,&p.code,&p.name,&p.account_type,&currency,&p.parent_id,&(p.active as i64)]).await.map(|_| ())
}
pub(crate) async fn materialize_ledger_mapping_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    p: &LedgerMappingPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_mapping(p) {
        Ok(currency) => currency,
        Err(message) => {
            return tx
                .execute("SELECT CAST($1::text AS integer)", &[&message])
                .await
                .map(|_| ());
        }
    };
    let mapping_owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_account_mappings WHERE id = $1",
            &[&p.id],
        )
        .await?;
    if mapping_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger mapping ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    let method = p.method.trim().to_ascii_lowercase();
    let key_owner = tx
        .query_opt(
            "SELECT id FROM ledger_account_mappings WHERE tenant_id = $1 AND currency = $2 AND purpose = $3 AND method = $4",
            &[&tenant_id, &currency, &p.purpose, &method],
        )
        .await?;
    if key_owner.is_some_and(|row| row.get::<_, String>(0) != p.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger mapping key already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    let account = tx.query_opt("SELECT 1 FROM ledger_accounts WHERE id = $1 AND tenant_id = $2 AND currency = $3 AND active = 1", &[&p.account_id, &tenant_id, &currency]).await?;
    if account.is_none() {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger mapping account missing or mismatched"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_account_mappings (id,tenant_id,currency,purpose,method,account_id,active) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(tenant_id,currency,purpose,method) DO UPDATE SET id=EXCLUDED.id,account_id=EXCLUDED.account_id,active=EXCLUDED.active", &[&p.id,&tenant_id,&currency,&p.purpose,&method,&p.account_id,&(p.active as i64)]).await.map(|_| ())
}
pub(crate) async fn materialize_ledger_period_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    p: &LedgerPeriodPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_period(p) {
        Ok(currency) => currency,
        Err(_) => {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"invalid ledger period"],
                )
                .await
                .map(|_| ());
        }
    };
    let period_owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_periods WHERE id = $1",
            &[&p.id],
        )
        .await?;
    if period_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger period ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    let window_owner = tx
        .query_opt(
            "SELECT id FROM ledger_periods WHERE tenant_id = $1 AND currency = $2 AND starts_on = $3",
            &[&tenant_id, &currency, &p.starts_on],
        )
        .await?;
    if window_owner.is_some_and(|row| row.get::<_, String>(0) != p.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger period window already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_periods (id,tenant_id,currency,starts_on,ends_on,closed_at,closed_by) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO UPDATE SET ends_on=EXCLUDED.ends_on,closed_at=EXCLUDED.closed_at,closed_by=EXCLUDED.closed_by WHERE ledger_periods.tenant_id=EXCLUDED.tenant_id", &[&p.id,&tenant_id,&currency,&p.starts_on,&p.ends_on,&p.closed_at,&p.closed_by]).await.map(|_| ())
}

/// Materialize a ledger journal inside a PostgreSQL push transaction.
pub(crate) async fn materialize_ledger_journal_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    journal: &LedgerJournalPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_journal(journal) {
        Ok(currency) => currency,
        Err(_) => {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"invalid ledger journal"],
                )
                .await
                .map(|_| ());
        }
    };
    let journal_owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_journals WHERE id = $1",
            &[&journal.id],
        )
        .await?;
    if journal_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger journal ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    let existing = tx.query_opt("SELECT source_type, source_id, description, currency FROM ledger_journals WHERE id = $1 AND tenant_id = $2", &[&journal.id, &tenant_id]).await?;
    if let Some(row) = existing {
        let matches = row.get::<_, String>(0) == journal.source_type
            && row.get::<_, String>(1) == journal.source_id
            && row.get::<_, String>(2) == journal.description
            && row.get::<_, String>(3) == currency;
        if matches {
            let existing_lines = tx.query("SELECT id, account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = $1 ORDER BY id", &[&journal.id]).await?;
            // Lines are a set keyed by id (stored side is ORDER BY
            // id): sort the incoming side before comparing, or an
            // identical replay in another line order (debit before
            // credit) reads as a payload mismatch.
            let mut incoming_lines: Vec<(&String, &String, &String, i64)> = journal
                .lines
                .iter()
                .map(|line| {
                    (
                        &line.id,
                        &line.account_id,
                        &line.direction,
                        line.amount_minor,
                    )
                })
                .collect();
            incoming_lines.sort();
            let same_lines = existing_lines.len() == incoming_lines.len()
                && existing_lines.iter().zip(&incoming_lines).all(
                    |(row, (id, account_id, direction, amount_minor))| {
                        row.get::<_, String>(0) == **id
                            && row.get::<_, String>(1) == **account_id
                            && row.get::<_, String>(2) == **direction
                            && row.get::<_, i64>(3) == *amount_minor
                            && row.get::<_, String>(4) == currency
                    },
                );
            if same_lines {
                return Ok(());
            }
        }
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger journal payload mismatch"],
            )
            .await
            .map(|_| ());
    }
    for line in &journal.lines {
        let row = tx.query_opt("SELECT 1 FROM ledger_accounts WHERE id = $1 AND tenant_id = $2 AND currency = $3 AND active = 1", &[&line.account_id, &tenant_id, &currency]).await?;
        if row.is_none() {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger account missing or mismatched"],
                )
                .await
                .map(|_| ());
        }
    }
    let source_owner = tx.query_opt("SELECT id FROM ledger_journals WHERE tenant_id = $1 AND source_type = $2 AND source_id = $3", &[&tenant_id, &journal.source_type, &journal.source_id]).await?;
    if source_owner.is_some_and(|row| row.get::<_, String>(0) != journal.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger journal source already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES ($1,$2,$3,$4,$5,$6)", &[&journal.id, &tenant_id, &journal.source_type, &journal.source_id, &journal.description, &currency]).await?;
    for line in &journal.lines {
        let line_owner = tx.query_opt("SELECT j.tenant_id FROM ledger_lines l JOIN ledger_journals j ON j.id = l.journal_id WHERE l.id = $1", &[&line.id]).await?;
        if line_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger line ID belongs to another tenant"],
                )
                .await
                .map(|_| ());
        }
        tx.execute("INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES ($1,$2,$3,$4,$5,$6)", &[&line.id, &journal.id, &line.account_id, &line.direction, &line.amount_minor, &currency]).await?;
    }
    Ok(())
}
