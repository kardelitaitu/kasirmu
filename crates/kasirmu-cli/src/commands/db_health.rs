//! `kasir db` diagnostics: status, integrity checks and vacuum.
//!
//! `status` is a read-only summary (path, file and WAL size, journal mode,
//! applied/pending migrations, store identity). `check` runs SQLite's own
//! `integrity_check`/`quick_check` plus `foreign_key_check` and reports every
//! finding; `vacuum` is a dry-run unless `--confirm` is passed. All three open
//! the database the lane already opened, so they never create a file.

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;

use crate::cli::{DbAction, DbArgs};
use crate::error::CliError;

/// Dispatch a `kasir db` action.
pub(crate) fn run_db(conn: &Connection, args: &DbArgs) -> Result<()> {
    match &args.action {
        DbAction::Status => run_status(conn),
        DbAction::Check { quick } => run_check(conn, *quick),
        DbAction::Vacuum { confirm } => run_vacuum(conn, *confirm),
    }
}

/// Report path, size, WAL size, journal mode, migration state and store identity.
fn run_status(conn: &Connection) -> Result<()> {
    let store = Store::new(conn);
    let path = conn.path().unwrap_or_default().to_string();
    let size_bytes = file_size(&path);
    let wal_bytes = file_size(&format!("{path}-wal"));
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap_or_else(|_| "unknown".to_string());
    let pending = pending_migration_ids(conn)?;
    let total = migrations::ALL.len() as i64;
    // CLI-DB-STATUS-APPLIED-EXCEEDS-TOTAL-01: applied is registry-minus-
    // pending, exactly as `migrate --check` counts it. The raw ledger row
    // count includes ids a newer build applied that this registry does
    // not know, so status reported applied > total (89 of 88) with zero
    // pending, and the two diagnostics disagreed on the same store.
    let applied = total - pending.len() as i64;
    let store_name = store.get_setting("store.name").ok().flatten();
    let currency = store.get_setting("currency.default").ok().flatten();

    let document = serde_json::json!({
        "database": path,
        "size_bytes": size_bytes,
        "wal_bytes": wal_bytes,
        "journal_mode": journal,
        "migrations": {
            "applied": applied,
            "pending": pending.len(),
            "total": total,
        },
        "store_name": store_name,
        "currency": currency,
    });

    if crate::output::is_json() {
        crate::output::json(&document)?;
    } else {
        println!("database:      {path}");
        println!("size:          {size_bytes} bytes");
        println!("wal:           {wal_bytes} bytes");
        println!("journal mode:  {journal}");
        println!(
            "migrations:    {applied} applied, {} pending ({total} total)",
            pending.len()
        );
        println!(
            "store name:    {}",
            store_name.as_deref().unwrap_or("(unset)")
        );
        println!(
            "currency:      {}",
            currency.as_deref().unwrap_or("(unset)")
        );
    }
    Ok(())
}

/// Run the SQLite integrity and foreign-key checks.
fn run_check(conn: &Connection, quick: bool) -> Result<()> {
    let findings = integrity_findings(conn, quick)?;

    if crate::output::is_json() {
        crate::output::json(&findings)?;
    } else if findings.is_empty() {
        println!(
            "ok: no {} integrity or foreign-key problems",
            if quick { "quick" } else { "full" }
        );
    } else {
        for finding in &findings {
            println!(
                "{}: {}",
                finding["check"].as_str().unwrap_or("check"),
                finding["detail"]
            );
        }
    }

    if findings.is_empty() {
        Ok(())
    } else {
        Err(CliError::Finding(format!(
            "database check found {} problem(s)",
            findings.len()
        ))
        .into())
    }
}

/// Dry-run the space `VACUUM` would reclaim, or run it with `--confirm`.
fn run_vacuum(conn: &Connection, confirm: bool) -> Result<()> {
    let path = conn.path().unwrap_or_default().to_string();
    let page_count: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    let freelist: i64 = conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))?;
    let page_size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let size_bytes = page_count.saturating_mul(page_size);
    let reclaimable_bytes = freelist.saturating_mul(page_size);

    if !confirm {
        let document = serde_json::json!({
            "database": path,
            "size_bytes": size_bytes,
            "reclaimable_bytes": reclaimable_bytes,
            "confirmed": false,
        });
        if crate::output::is_json() {
            crate::output::json(&document)?;
        } else {
            println!("database:          {path}");
            println!("size:              {size_bytes} bytes");
            println!("reclaimable:       {reclaimable_bytes} bytes ({freelist} free page(s))");
            println!("dry run — pass --confirm to run VACUUM and truncate the WAL");
        }
        return Ok(());
    }

    conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
        .context("running VACUUM and truncating the WAL")?;
    let after_bytes = file_size(&path);

    let document = serde_json::json!({
        "database": path,
        "size_before_bytes": size_bytes,
        "size_after_bytes": after_bytes,
        "reclaimed_bytes": size_bytes.saturating_sub(after_bytes),
        "confirmed": true,
    });
    if crate::output::is_json() {
        crate::output::json(&document)?;
    } else {
        println!("vacuumed {path}: {size_bytes} -> {after_bytes} bytes");
    }
    Ok(())
}

/// Registry migration ids that the database has not applied yet.
fn pending_migration_ids(conn: &Connection) -> Result<Vec<&'static str>> {
    let has_ledger: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
        [],
        |row| row.get(0),
    )?;
    let applied: Vec<String> = if has_ledger == 0 {
        Vec::new()
    } else {
        let mut stmt = conn.prepare("SELECT id FROM schema_migrations")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    Ok(migrations::ALL
        .iter()
        .map(|migration| migration.id)
        .filter(|id| !applied.iter().any(|applied_id| applied_id == id))
        .collect())
}

/// Integrity and foreign-key findings as JSON objects.
fn integrity_findings(conn: &Connection, quick: bool) -> Result<Vec<serde_json::Value>> {
    let mut findings = Vec::new();
    let pragma = if quick {
        "PRAGMA quick_check"
    } else {
        "PRAGMA integrity_check"
    };
    let mut stmt = conn.prepare(pragma)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    for row in rows {
        match row {
            Ok(detail) if detail != "ok" => {
                findings.push(serde_json::json!({"check": "integrity", "detail": detail}));
            }
            Ok(_) => {}
            // A damaged page can stop the pragma mid-scan. That IS a finding:
            // returning Err here would discard everything already reported and
            // print a bare runtime error instead of a findings array.
            Err(error) => {
                findings.push(serde_json::json!({
                    "check": "integrity",
                    "detail": format!("integrity check stopped early: {error}"),
                }));
                break;
            }
        }
    }

    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    for row in rows {
        let (table, rowid, parent, fk) = match row {
            Ok(found) => found,
            Err(error) => {
                findings.push(serde_json::json!({
                    "check": "foreign_key",
                    "detail": format!("foreign-key check stopped early: {error}"),
                }));
                break;
            }
        };
        findings.push(serde_json::json!({
            "check": "foreign_key",
            "detail": format!(
                "table '{table}' row {} references missing '{parent}' (fk {fk})",
                rowid.map(|id| id.to_string()).unwrap_or_else(|| "?".to_string())
            ),
        }));
    }
    Ok(findings)
}

/// Size of a file in bytes, or 0 when it does not exist.
fn file_size(path: &str) -> i64 {
    Path::new(path)
        .metadata()
        .map(|metadata| metadata.len() as i64)
        .unwrap_or(0)
}
