//! Backup, restore, and CSV export commands.
//!
//! `run_backup` snapshots the live database; `run_restore` validates the
//! candidate, checkpoints the WAL and hands the swap to
//! `kasirmu_core::db::restore_from` (CLI-4 sidecar handling kept, C8 slice S2
//! adds validation, the pre-restore snapshot and the atomic swap);
//! `run_export` writes CSV reports to stdout.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

use kasirmu_core::db::{Store, pre_restore_snapshot_path, restore_from};

use super::applied_migration_count;

/// Create an online SQLite snapshot of the database.
pub(crate) fn run_backup(conn: &Connection, output: &str, verify: bool) -> Result<()> {
    let store = Store::new(conn);
    // CLI-BACKUP-EXPORT-OUTPUT-PARENT-01: the core snapshot opens its temp
    // file beside the destination, so a missing parent directory surfaced as
    // `internal error: failed to open backup temporary file '…tmp-<uuid>':
    // unable to open database file`. Create the output directory the way
    // `--db` and the GUI export already do.
    ensure_output_parent(output)?;
    crate::output::status_line(format_args!("creating backup -> {output}..."));
    store
        .backup(output)
        .with_context(|| format!("backup to {output}"))?;

    let findings = if verify {
        verify_backup_snapshot(output)?
    } else {
        Vec::new()
    };
    finish_backup(output, verify, findings)
}

/// Reopen a promoted snapshot read-only and collect its integrity findings.
///
/// The core snapshot already verifies itself before promotion, so this is a
/// second belt: it catches damage between promotion and this reopen (and
/// stays honest if the core check ever narrows). Split out of [`run_backup`]
/// because that ordering makes a non-empty findings list unreachable through
/// the command itself, which left the findings report unpinned.
pub(crate) fn verify_backup_snapshot(output: &str) -> Result<Vec<String>> {
    let snapshot = Connection::open_with_flags(output, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("reopening the backup at {output}"))?;
    Ok(match Store::new(&snapshot).check_integrity() {
        Ok(()) => Vec::new(),
        Err(error) => vec![error.to_string()],
    })
}

/// Report a finished backup, turning any verify findings into a
/// [`CliError::Finding`](crate::error::CliError::Finding) (exit 1).
///
/// The file is kept either way: a snapshot that failed verification is
/// evidence an operator may still need, so the error names where it was
/// kept instead of deleting it. Split out of [`run_backup`] with
/// [`verify_backup_snapshot`] so the findings arm is directly pinnable.
pub(crate) fn finish_backup(output: &str, verify: bool, findings: Vec<String>) -> Result<()> {
    if crate::output::is_json() {
        crate::output::json(&serde_json::json!({
            "ok": findings.is_empty(),
            "output": output,
            "verified": verify,
            "findings": findings,
        }))?;
    } else {
        eprintln!("backup complete");
        if verify && findings.is_empty() {
            eprintln!("backup verified: integrity check passed");
        }
        for finding in &findings {
            eprintln!("backup verification finding: {finding}");
        }
    }

    if findings.is_empty() {
        Ok(())
    } else {
        Err(crate::error::CliError::Finding(format!(
            "backup verification found {} problem(s); the file was kept at {output}",
            findings.len()
        ))
        .into())
    }
}

/// Ensure the directory that will hold an output file exists.
///
/// `kasir backup --output backups/2026/live.db` and `kasir export --output
/// dirs/pkg.kasirpkg` used to fail with a raw OS error when the parent
/// directory was missing (`unable to open backup temporary file …` and
/// `writing …: No such file or directory`), while `--db` already creates its
/// missing parent directory and the GUI export creates the output directory
/// too. A bare filename has no non-empty parent component to create.
pub(crate) fn ensure_output_parent(path: &str) -> Result<()> {
    // CLI-BACKUP-OUTPUT-BLANK-NAME-01: a wholly-blank output was refused,
    // but a blank FINAL component (backups/ plus three spaces) created a
    // real file whose name is spaces -- invisible in a listing, the same
    // blank-named file the db-path guard refuses. An output naming an
    // existing directory, or ending in a slash (a directory that may not
    // exist yet), is likewise not a file the operator can reopen, and
    // used to fall through to a raw snapshot/write error. Refuse all of
    // these before creating the parent directory or anything else.
    let names_no_file = path.trim().is_empty()
        || path.ends_with(std::path::MAIN_SEPARATOR)
        || Path::new(path).is_dir()
        || matches!(
            path.rsplit(std::path::MAIN_SEPARATOR).next(),
            Some("." | "..")
        )
        || Path::new(path)
            .file_name()
            .is_none_or(|name| name.to_string_lossy().trim().is_empty());
    if names_no_file {
        return Err(crate::error::CliError::Validation {
            field: "output",
            message: "--output must name a file path".to_string(),
        }
        .into());
    }
    if let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating output directory {}", parent.display()))?;
    }
    Ok(())
}

/// Write a CSV report to stdout for the given kind.
pub(crate) fn run_export(conn: &Connection, kind: &str) -> Result<()> {
    let csv = render_export_csv(conn, kind)?;
    print!("{csv}");
    Ok(())
}

/// Write a CSV report for an optional inclusive date window to stdout or a file.
///
/// With no window this is the old today-only export unchanged. With a window,
/// both bounds are required together (a lone `--from` would silently mean "to
/// today") and the dates are parsed once here; the core queries take the
/// `YYYY-MM-DD` strings. `--output` writes the file atomically enough for a
/// report (single `write`, parent created first) and reports the row count in
/// JSON, because stdout is then empty.
pub(crate) fn run_export_window(
    conn: &Connection,
    kind: &str,
    from: Option<&str>,
    to: Option<&str>,
    output: Option<&str>,
) -> Result<()> {
    let window = match (from, to) {
        (None, None) => None,
        (Some(from), Some(to)) => Some(validate_window(from, to)?),
        _ => {
            return Err(crate::error::CliError::Validation {
                field: "from",
                message: "--from and --to must be given together (a lone bound would silently mean today)".into(),
            }
            .into());
        }
    };

    if window.is_none() && output.is_none() {
        // The historical today-only path, unchanged.
        return run_export(conn, kind);
    }

    let (csv, rows) = match &window {
        Some((from, to)) => render_export_csv_between(conn, kind, from, to)?,
        // No window still writes today's rows; report how many, never a
        // hardcoded zero a reader would take for an empty day.
        None => render_export_csv_counted(conn, kind)?,
    };

    match output {
        Some(output) => {
            ensure_output_parent(output)?;
            std::fs::write(output, &csv)
                .with_context(|| format!("writing the report to {output}"))?;
            if crate::output::is_json() {
                crate::output::json(&serde_json::json!({
                    "ok": true,
                    "kind": kind,
                    "from": window.as_ref().map(|(f, _)| f),
                    "to": window.as_ref().map(|(_, t)| t),
                    "output": output,
                    "rows": rows,
                }))?;
            } else {
                println!("wrote {rows} row(s) to {output}");
            }
        }
        None => print!("{csv}"),
    }
    Ok(())
}

/// Parse and order the `--from`/`--to` pair.
fn validate_window(from: &str, to: &str) -> Result<(String, String)> {
    let from_date =
        chrono::NaiveDate::parse_from_str(from.trim(), "%Y-%m-%d").map_err(|error| {
            crate::error::CliError::Validation {
                field: "from",
                message: format!("--from must be YYYY-MM-DD: {error}"),
            }
        })?;
    let to_date = chrono::NaiveDate::parse_from_str(to.trim(), "%Y-%m-%d").map_err(|error| {
        crate::error::CliError::Validation {
            field: "to",
            message: format!("--to must be YYYY-MM-DD: {error}"),
        }
    })?;
    if from_date > to_date {
        return Err(crate::error::CliError::Validation {
            field: "from",
            message: format!("--from {from_date} is after --to {to_date}"),
        }
        .into());
    }
    Ok((
        from_date.format("%Y-%m-%d").to_string(),
        to_date.format("%Y-%m-%d").to_string(),
    ))
}

/// Render a report bounded to an inclusive `from`/`to` window, with its row count.
pub(crate) fn render_export_csv_between(
    conn: &Connection,
    kind: &str,
    from: &str,
    to: &str,
) -> Result<(String, usize)> {
    let store = Store::new(conn);
    let mut wtr = csv::Writer::from_writer(Vec::new());
    let rows = match kind {
        "daily-summary" => {
            let rows = store.export_daily_summary_between(from, to)?;
            write_report_rows(&mut wtr, &rows, DAILY_SUMMARY_HEADER)?;
            rows.len()
        }
        "sales-by-hour" => {
            let rows = store.export_sales_by_hour_between(from, to)?;
            write_report_rows(&mut wtr, &rows, SALES_BY_HOUR_HEADER)?;
            rows.len()
        }
        other => {
            return Err(crate::error::CliError::Validation {
                field: "kind",
                message: format!(
                    "unknown export kind '{other}'; available kinds: daily-summary, sales-by-hour"
                ),
            }
            .into());
        }
    };
    let bytes = wtr.into_inner().context("reading rendered CSV report")?;
    let csv = String::from_utf8(bytes).context("rendered CSV report is not valid UTF-8")?;
    Ok((csv, rows))
}

/// Render a CSV report to a string for the given kind.
///
/// CLI-EXPORT-CSV-EMPTY-HEADER-01: an empty report used to write ZERO bytes
/// to stdout — `csv::Writer::serialize` only emits the header when it sees
/// its first record, and a store with no completed sales today has none. A
/// consumer parsing the output therefore could not tell an empty-but-valid
/// report from a failed or truncated export: both look like an empty stream.
/// Every report now carries its header line, including when it has no rows.
pub(crate) fn render_export_csv(conn: &Connection, kind: &str) -> Result<String> {
    Ok(render_export_csv_counted(conn, kind)?.0)
}

/// [`render_export_csv`] with its data-row count, for the file report.
fn render_export_csv_counted(conn: &Connection, kind: &str) -> Result<(String, usize)> {
    let store = Store::new(conn);

    let mut wtr = csv::Writer::from_writer(Vec::new());
    let rows = match kind {
        "daily-summary" => {
            let rows = store.export_daily_summary()?;
            write_report_rows(&mut wtr, &rows, DAILY_SUMMARY_HEADER)?;
            rows.len()
        }
        "sales-by-hour" => {
            let rows = store.export_sales_by_hour()?;
            write_report_rows(&mut wtr, &rows, SALES_BY_HOUR_HEADER)?;
            rows.len()
        }
        other => {
            // CLI-EXPORT-CSV-UNKNOWN-KIND-01: the handler printed the
            // refusal itself and then returned an Err the shell also prints,
            // so an unknown kind produced the same sentence twice. Put the
            // available kinds in the error so the shell prints one message
            // that names the typo and the valid choices. Typed validation,
            // exactly like the windowed lane, so the exit code (4) does not
            // depend on whether --from/--to were given.
            return Err(crate::error::CliError::Validation {
                field: "kind",
                message: format!(
                    "unknown export kind '{other}'; available kinds: daily-summary, sales-by-hour"
                ),
            }
            .into());
        }
    };

    let bytes = wtr.into_inner().context("reading rendered CSV report")?;
    let csv = String::from_utf8(bytes).context("rendered CSV report is not valid UTF-8")?;
    Ok((csv, rows))
}

/// The header `daily-summary` emits, matching `DailySummaryRow`'s serialized
/// field names. Kept in one place so the empty-report path and the csv crate's
/// own header cannot disagree.
pub(crate) const DAILY_SUMMARY_HEADER: &[&str] = &[
    "sale_id",
    "total_minor",
    "currency",
    "line_count",
    "status",
    "created_at",
];

/// The header `sales-by-hour` emits, matching `SalesByHourRow`'s serialized
/// field names, for the same reason as [`DAILY_SUMMARY_HEADER`].
pub(crate) const SALES_BY_HOUR_HEADER: &[&str] = &["hour", "currency", "total_minor", "sale_count"];

/// Write one report's rows, or just its header when there are none.
///
/// CLI-EXPORT-CSV-FORMULA-01: the UI CSV escapers neutralise OWASP CSV
/// formula injection (a cell starting with `=`, `+`, `-`, `@`, TAB or CR is
/// prefixed with `'`) since `d146e175a`, but this Rust writer serialized each
/// field raw. A package-imported sale id or currency beginning with `=` then
/// evaluated as a formula in Excel / LibreOffice / Google Sheets. Every cell
/// now goes through [`neutralize_csv_cell`] before it is written, and header
/// names are emitted from the same constants the empty path uses.
fn write_report_rows<T: CsvReportRow>(
    wtr: &mut csv::Writer<Vec<u8>>,
    rows: &[T],
    header: &[&str],
) -> Result<()> {
    wtr.write_record(header)
        .context("writing the CSV report header")?;
    for r in rows {
        let cells: Vec<String> = r
            .cells()
            .into_iter()
            .map(|c| neutralize_csv_cell(&c))
            .collect();
        wtr.write_record(&cells)
            .context("serializing a CSV report row")?;
    }
    wtr.flush().context("flushing the CSV report")?;
    Ok(())
}

/// Neutralise a CSV cell that a spreadsheet would evaluate as a formula.
///
/// The rule matches the UI escapers (`neutralizeFormula` in
/// `ui/src/utils/export-csv.ts` and `ui/src/features/reports/csv.ts`): a cell
/// beginning with `=`, `+`, `-`, `@`, TAB or CR gets a leading `'` so the
/// spreadsheet treats it as text. `-` covers negative numeric-looking text as
/// well, deliberately, so the CLI and the UI cannot disagree about a cell.
///
/// Spreadsheets also trim leading whitespace/control characters before
/// the formula check, so the trigger scan skips that padding (` =2+5`
/// evaluates like `=2+5`) and `|`/`%` triggers are covered too — the
/// same rule the bridge audit export and the export bundle apply.
pub(crate) fn neutralize_csv_cell(s: &str) -> String {
    let formula = s.chars().next().is_some_and(char::is_control)
        || matches!(
            s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
                .chars()
                .next(),
            Some('=' | '+' | '-' | '@' | '|' | '%')
        );
    if formula {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}

/// One CSV report row as display cells, in the order of its report header.
pub(crate) trait CsvReportRow {
    /// The row's cells as strings, before formula neutralisation.
    fn cells(&self) -> Vec<String>;
}

impl CsvReportRow for kasirmu_core::db::DailySummaryRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.sale_id.clone(),
            self.total_minor.to_string(),
            self.currency.clone(),
            self.line_count.to_string(),
            self.status.clone(),
            self.created_at.clone(),
        ]
    }
}

impl CsvReportRow for kasirmu_core::db::SalesByHourRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.hour.to_string(),
            self.currency.clone(),
            self.total_minor.to_string(),
            self.sale_count.to_string(),
        ]
    }
}

/// Whether the destination database holds no user schema at all.
///
/// A destination that `open_db` had to create is an empty WAL-mode file with
/// zero tables; it is not a live store, so a pre-restore snapshot of it
/// preserves nothing.
fn destination_has_no_schema(conn: &Connection) -> Result<bool> {
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )
        .context("inspecting the destination database's schema")?;
    Ok(tables == 0)
}

/// Checkpoint and restore over `db_path`, reporting whether the destination
/// had no schema before the swap.
///
/// Split out of [`run_restore`] so tests can invoke the same path with a
/// connection they still hold — the CLI's own stdout/stderr is not captured in
/// this crate's tests, so the returned flag is the observable.
pub(crate) fn restore_database(
    conn: Connection,
    input: &str,
) -> Result<(kasirmu_core::db::CandidateReport, bool)> {
    // Close the existing connection cleanly, then let core perform the swap.
    let db_path = conn
        .path()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "cannot restore an in-memory or temporary database: the connection has no \
                 database file on disk to replace (open a file-backed database with --db)"
            )
        })?;

    // CLI-RESTORE-FRESH-SNAPSHOT-01: `open_for_command` validates the candidate
    // and then opens the destination, which CREATES an empty file when the
    // path is new. `restore_from` therefore saw a file, took a pre-restore
    // snapshot of that empty just-created database, and the CLI printed
    // `pre-restore snapshot: <db>.pre-restore.db` — presenting a 4 KiB empty
    // file as a recovery point for a store that never existed. Record whether
    // the destination had any schema before the swap; after a successful
    // restore the vacuous snapshot is removed and the message says none was
    // taken, while a real live store keeps its snapshot and its line.
    let destination_was_empty = destination_has_no_schema(&conn)?;

    // Fold any WAL frames back into the main file so nothing live is
    // stranded in the sidecars, then close. Core's pre-restore snapshot reads
    // through the WAL on its own (REC-01), so this is belt and braces rather
    // than the only thing that keeps the snapshot complete.
    if let Err(e) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
        // In-memory or non-WAL databases return an error here; nothing
        // to checkpoint is fine — the swap below is the load-bearing step.
        crate::output::status_line(format_args!("  note: wal_checkpoint skipped ({e})"));
    }
    drop(conn);

    let report = restore_from(Path::new(input), &db_path)
        .with_context(|| format!("restoring from {input}"))?;
    let snapshot = pre_restore_snapshot_path(&db_path);
    if destination_was_empty {
        // The snapshot restore_from took preserves an empty file `open_db`
        // created moments ago; delete it rather than leave a file an operator
        // could mistake for a rollback point, and do not name it as one.
        if let Err(e) = std::fs::remove_file(&snapshot)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            crate::output::status_line(format_args!(
                "  note: could not remove the empty pre-restore snapshot {} ({e})",
                snapshot.display()
            ));
        }
    }
    Ok((report, destination_was_empty))
}

/// Restore the database from a backup file.
///
/// CLI-4 fix: dropping the connection does not remove the `*-wal` /
/// `*-shm` sidecar files — a live process (or a crashed previous one)
/// can leave a hot WAL whose frames would win the next open and silently
/// resurrect pre-restore data over the copied backup (torn restore).
/// The restore therefore checkpoints away the connection's WAL, then
/// hands over to `kasirmu_core::db::restore_from`, which validates the
/// candidate, takes the pre-restore snapshot, deletes both sidecars and
/// performs the atomic swap — the same validator and the same swap the
/// future in-app restore path uses (C8 slice S2).
///
/// A connection that has no file on disk — `Connection::open_in_memory()` or
/// a temporary database — cannot be restored by swapping a file. The retired
/// code passed the empty `conn.path()` straight to `restore_from`, which
/// failed deep in the swap with "failed to move the verified candidate into
/// place at ''" — and its `unwrap_or("kasir.db")` fallback would have swapped
/// a cwd file the caller never opened. Both cases are refused up front with a
/// message that names the real problem.
/// Returns how many migrations were applied to bring the restored
/// database forward, so the count the JSON report carries is observable
/// to tests (a reversed-delta mutation survived when it only reached
/// stdout/stderr).
pub(crate) fn run_restore(conn: Connection, input: &str) -> Result<i64> {
    crate::output::status_line(format_args!("restoring from {input}..."));

    let db_path = conn
        .path()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "cannot restore an in-memory or temporary database: the connection has no \
                 database file on disk to replace (open a file-backed database with --db)"
            )
        })?;

    let (report, destination_was_empty) = restore_database(conn, input)?;
    crate::output::status_line(format_args!("  candidate accepted: {}", report.reason));
    if destination_was_empty {
        crate::output::status_line(format_args!(
            "  pre-restore snapshot: none — the destination held no schema before restore, so there was nothing to preserve"
        ));
    } else {
        crate::output::status_line(format_args!(
            "  pre-restore snapshot: {}",
            pre_restore_snapshot_path(&db_path).display()
        ));
    }
    // CLI-RESTORE-OLDER-CANDIDATE-NOT-MIGRATED-01: `validate_candidate`
    // accepts an older or unmigrated candidate as `OlderButAcceptable` with
    // the reason "migrations re-apply forward" / "brought forward by
    // migrations", and the desktop boot path honours that promise (AppState
    // runs migrations after consume_pending_restore). This CLI lane did not:
    // it swapped the file and returned, so restoring a pre-migration snapshot
    // left the store with zero applied migrations and the next `kasir sale
    // list` (or any read lane) failed with `no such table: sales` until the
    // operator separately discovered `kasir migrate`. Open the restored
    // database and bring it forward now, so a successful `kasir restore`
    // always yields a usable store in the schema this build expects.
    let mut restored = Connection::open(&db_path)
        .with_context(|| format!("reopening the restored database at {}", db_path.display()))?;
    let applied_before = applied_migration_count(&restored)?;
    kasirmu_core::migrations::run(&mut restored)
        .context("bringing the restored database forward to this build's schema")?;
    let applied_after = applied_migration_count(&restored)?;
    let migrated = applied_after - applied_before;
    drop(restored);
    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "input": input,
        "migrated": migrated,
    }))? {
        eprintln!("restore complete — database replaced with backup");
        if migrated > 0 {
            eprintln!("  applied {migrated} migration(s) to bring the restored database forward");
        }
    }
    Ok(migrated)
}
