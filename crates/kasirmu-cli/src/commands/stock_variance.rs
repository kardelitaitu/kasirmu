//! Stock variance report — `kasir stock-variance`.
//!
//! Wires the existing read-only core report
//! ([`kasirmu_core::db::Store::stock_variance_report`], checklist item C12) to
//! an operator surface. The report itself is finished and verified; this module
//! adds no logic to it — it opens the store, calls the report, and renders what
//! comes back.
//!
//! WHY A CLI SUBCOMMAND, and not a desktop or tablet panel: the CLI already
//! owns the read-only maintenance surface (`kasir backup`, `kasir restore`,
//! `kasir export`, `kasir credential-deltas`), so this reuses an existing surface
//! instead of inventing one, and it drags no UI gate (vitest, bundle budget,
//! locale strings) behind it. It is the shape the neighbouring read-only
//! operations already use.
//!
//! WHY TEXT AND NOT CSV: `kasir export` writes CSV because it dumps BULK data.
//! This is a bounded triage view of at most
//! [`STOCK_VARIANCE_MAX_ROWS`] rows, which is the same shape as `kasir sale get`
//! (a fixed-width table). The core row type carries no `Serialize`, and core is
//! out of scope here, so JSON mode uses a small CLI-side DTO
//! ([`StockVarianceJson`]) whose key set a black-box test freezes; the text
//! table remains the default and the only human-shaped output.
//!
//! READ-ONLY IN CONTENT, NOT BYTE-FOR-BYTE: the report issues one `SELECT` and
//! writes no row, but [`crate::commands::open_db`] sets `PRAGMA
//! journal_mode=WAL` on every CLI path, so a run persists WAL in the file header
//! and creates `<db>-wal` / `<db>-shm` beside it. See
//! [`HELP_BYTES_NOT_CONTENT`].

/// JSON mirror of one [`StockVarianceRow`] for `--format json`.
///
/// The core row type deliberately carries no `Serialize` (it is a database
/// report, not a wire type), so the CLI owns this projection. The key set is
/// frozen by `tests/cli_black_box.rs`; a rename here is a CLI contract change.
#[derive(serde::Serialize)]
struct StockVarianceJson {
    item_id: String,
    location_id: String,
    stored_qty: i64,
    ledger_qty: i64,
    difference: i64,
}

impl From<&kasirmu_core::stock_variance::StockVarianceRow> for StockVarianceJson {
    fn from(row: &kasirmu_core::stock_variance::StockVarianceRow) -> Self {
        Self {
            item_id: row.item_id.clone(),
            location_id: row.location_id.clone(),
            stored_qty: row.stored_qty,
            ledger_qty: row.ledger_qty,
            difference: row.difference,
        }
    }
}

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::db::Store;
use kasirmu_core::stock_variance::{STOCK_VARIANCE_MAX_ROWS, StockVarianceRow};

use crate::cli::StockVarianceArgs;

/// Why the numbers can disagree at all, so the output is actionable.
pub(crate) const HELP_WHY: &str = concat!(
    "A divergence normally means a terminal re-applied a sale it had already pushed: the same\n",
    "deduction landed twice in the ledger (or once in the summary), and the two tables drifted\n",
    "apart per (item, location). A pair with movement history but NO summary row is reported with\n",
    "stored_qty = 0 rather than omitted — the ledger drives the join, so an unwritten summary row\n",
    "is visible drift, not a missing report line."
);

/// The byte-level caveat, in the help rather than discovered by an operator.
pub(crate) const HELP_BYTES_NOT_CONTENT: &str = concat!(
    "READ-ONLY IN CONTENT, NOT BYTE-FOR-BYTE: no row is written, but the CLI opens the database\n",
    "with PRAGMA journal_mode=WAL, which persists WAL in the file header and creates <db>-wal and\n",
    "<db>-shm beside it for the duration of the run, so the bytes and the mtime DO change. A clean\n",
    "close checkpoints the sidecars away, so their absence afterwards is NOT evidence the file was\n",
    "untouched. This command refuses a --db path it would have to create (unlike migrate / init-db\n",
    "/ restore, which provision on purpose), because a report computed against a freshly created\n",
    "empty file is not a clean database — it is a lie about one."
);

/// The whole long help, assembled from the same constants the run prints.
pub(crate) const LONG_HELP: &str = concat!(
    "Report stock_summary vs the stock_movements ledger, read-only.\n\n",
    "WHAT IT REPORTS. Every (item_id, location_id) whose materialised stock_summary.qty disagrees\n",
    "with SUM(stock_movements.delta) — the ledger. The report is a READ-ONLY diagnostic: it never\n",
    "rewrites history, because a blind qty = SUM(delta) repair would destroy legitimate manual\n",
    "adjustments. The operator decides what to correct. Rows are ordered by absolute difference\n",
    "descending, so the worst disagreement is first.\n\n",
    "WHY THE NUMBERS CAN DISAGREE. A divergence normally means a terminal re-applied a sale it had\n",
    "already pushed: the same deduction landed twice in the ledger (or once in the summary), and the\n",
    "two tables drifted apart per (item, location). A pair with movement history but NO summary row\n",
    "is reported with stored_qty = 0 rather than omitted — the ledger drives the join, so an\n",
    "unwritten summary row is visible drift, not a missing report line.\n\n",
    "READ-ONLY IN CONTENT, NOT BYTE-FOR-BYTE. No row is written, but the CLI opens the database with\n",
    "PRAGMA journal_mode=WAL, which persists WAL in the file header and creates <db>-wal and\n",
    "<db>-shm beside it for the duration of the run, so the bytes and the mtime DO change. This\n",
    "command refuses a --db path it would have to create, because a report computed against a\n",
    "freshly created empty file is not a clean database — it is a lie about one."
);

/// Open the store for `stock-variance` ONLY, refusing a `--db` path this
/// command would have to CREATE before `open_db` gets the chance to do it.
///
/// The footgun is the same one `open_store_for_credential_deltas` documents, and
/// it is worse for a report: `--db` defaults to `var/kasir.db` relative
/// to the working directory and `Connection::open` CREATES a missing path, so a mistyped
/// database would open as an empty file, every variance count would come back
/// zero, and the operator would read that as "the ledger reconciles" — a clean
/// bill of health about a file the command itself had just made.
///
/// Scoped to this subcommand on purpose, exactly as the credential-deltas guard
/// is: `migrate`, `init-db` and `restore` legitimately PROVISION a database on
/// first run, so pushing this check into the shared `open_db` would convert a
/// one-command footgun into a first-run outage for the rest of the tool.
pub(crate) fn open_store_for_stock_variance(path: &str) -> Result<Connection> {
    if !Path::new(path).is_file() {
        anyhow::bail!(
            "kasir stock-variance reads an existing store and never creates one: no database exists at {path}. --db defaults to var/kasir.db relative to the working directory, so a mistyped or relative path lands here as a file that is not there, and a variance report over an empty file would read as a clean ledger rather than as a missing database. Take a copy of a live store and run against the copy: kasir backup --output <copy.db>, then kasir stock-variance --db <copy.db>. Nothing was created, read, or written."
        );
    }
    let conn = crate::commands::open_db(path)?;
    // CLI-READ-UNMIGRATED-LANE-SCHEMA-01: an existing SQLite file without the
    // kasir schema passed the path guard and then died on `no such table:
    // stock_movements` — a report over a foreign file must be refused as a
    // foreign file, not as a missing-table SQL chain.
    crate::commands::require_migrated_schema(&conn, "stock-variance", path)?;
    Ok(conn)
}

/// Render the report as fixed-width text lines, header first.
///
/// Pure and separate from the runner for the same reason
/// `credential_deltas::format_delta_counts` is: stdout is not captured in this
/// crate's tests, so the rendering is asserted directly and the runner only
/// prints it. Ids are NOT truncated — a UUID is 36 characters and an elided id
/// is an id the operator cannot act on.
pub(crate) fn format_variance_rows(rows: &[StockVarianceRow]) -> Vec<String> {
    let mut lines = Vec::with_capacity(rows.len() + 2);
    lines.push(format!(
        "{:<38} {:<38} {:>8} {:>8} {:>8}",
        "ITEM_ID", "LOCATION_ID", "STORED", "LEDGER", "DIFF"
    ));
    lines.push(format!(
        "{:-<38} {:-<38} {:->8} {:->8} {:->8}",
        "", "", "", "", ""
    ));
    for r in rows {
        lines.push(format!(
            "{:<38} {:<38} {:>8} {:>8} {:>8}",
            r.item_id, r.location_id, r.stored_qty, r.ledger_qty, r.difference
        ));
    }
    lines
}

/// The line printed above the report table.
///
/// CLI-STOCK-VARIANCE-HEADER-01: the header called EVERY returned row
/// "divergent", but `--min-difference 0` is documented to also return
/// consistent pairs (difference 0). A reconciling store therefore printed
/// "35 divergent (item, location) pair(s)" with every DIFF column reading 0 —
/// the first line an operator reads contradicted the table under it. Count
/// divergent (non-zero difference) and consistent (zero difference) rows
/// separately, and only add the consistent clause when such rows are present
/// (at the default threshold 1 none are, so the wording is unchanged there).
pub(crate) fn format_report_header(rows: &[StockVarianceRow], min_difference: i64) -> String {
    let divergent = rows.iter().filter(|r| r.difference != 0).count();
    let consistent = rows.len() - divergent;
    if consistent == 0 {
        format!(
            "Stock variance — stock_summary vs stock_movements, {divergent} divergent (item, location) pair(s), ordered by absolute difference:"
        )
    } else {
        format!(
            "Stock variance — stock_summary vs stock_movements, {divergent} divergent and {consistent} consistent (item, location) pair(s) at --min-difference {min_difference}, ordered by absolute difference:"
        )
    }
}

/// The line that keeps a capped report honest, or `None` when it was not capped.
///
/// A truncated list the operator cannot detect reads as "this is everything",
/// which is the one failure mode a reconciliation report must not have. When the
/// returned count reaches the requested `limit` the report MAY have more rows
/// behind it, and this says so.
///
/// CLI-STOCK-VARIANCE-BOUND-01: the note used to say "further DIVERGENT pairs
/// may exist" unconditionally. At `--min-difference 0` a reconciling store
/// returns only difference-0 rows, so `--limit 3` printed "0 divergent and 3
/// consistent" in the header with "further divergent pairs may exist" right
/// below it — and because rows are ordered by absolute difference descending,
/// a returned set with no divergent row means no divergent row exists behind
/// the cap at all. Name the kind the cap can actually hide.
pub(crate) fn bound_note(rows: &[StockVarianceRow], limit: i64) -> Option<String> {
    let returned = rows.len();
    if returned as i64 >= limit {
        let any_divergent = rows.iter().any(|r| r.difference != 0);
        let hidden = if any_divergent {
            "so further divergent (item, location) pairs may exist"
        } else {
            "so further consistent (item, location) pairs may exist, and no divergent pair is hidden behind them (rows are ordered by absolute difference descending and every returned row is consistent)"
        };
        // CLI-STOCK-VARIANCE-LIMIT-CEILING-01: the advice used to say
        // "Re-run with a higher --limit (the report's hard ceiling is 1000)"
        // even when --limit was ALREADY 1000. A next step that cannot be
        // followed is not a next step: core refuses anything above the
        // ceiling (`limit must be in 1..=1000`), so at the ceiling the only
        // way to see what the cap hides is a higher --min-difference.
        let advice = if limit >= STOCK_VARIANCE_MAX_ROWS {
            format!(
                "The report is already at its hard ceiling of {STOCK_VARIANCE_MAX_ROWS} rows, so no higher --limit is accepted: narrow with a higher --min-difference to see the remaining pairs."
            )
        } else {
            format!(
                "Re-run with a higher --limit (the report's hard ceiling is {STOCK_VARIANCE_MAX_ROWS}) or narrow with a higher --min-difference."
            )
        };
        Some(format!(
            "ROW BOUND REACHED: {returned} row(s) returned, exactly the --limit of {limit}. This report is CAPPED, {hidden}. {advice}"
        ))
    } else {
        None
    }
}

/// The line printed when the report returned no rows.
///
/// A clean store and a store with nothing to compare are different facts. With
/// at least one `(item, location)` pair carrying movement history and no row
/// above the threshold, the ledger agrees; with zero pairs the report compared
/// nothing and must not present that as reconciliation
/// (CLI-STOCK-VARIANCE-VACUOUS-EMPTY-01).
pub(crate) fn empty_report_line(min_difference: i64, pairs_with_history: i64) -> String {
    if pairs_with_history == 0 {
        format!(
            "No stock variance is checkable at --min-difference {min_difference}: no (item, location) pair has stock movement history, so there is nothing to compare. Every divergence this report can find is a disagreement between stock_summary and the stock_movements ledger, and an empty ledger proves neither agreement nor disagreement."
        )
    } else {
        format!(
            "No stock variance at --min-difference {min_difference}. Every (item, location) pair with movement history ({pairs_with_history} pair(s)) has stock_summary.qty agreeing with SUM(stock_movements.delta) at or above this threshold."
        )
    }
}

/// `kasir stock-variance` — report `stock_summary` vs the `stock_movements` ledger.
///
/// Read-only: the only statement issued is the report's own `SELECT`. Validation
/// errors from the report (`--min-difference` negative, `--limit` outside
/// `1..=STOCK_VARIANCE_MAX_ROWS`) are PROPAGATED, never swallowed — the operator
/// gets a field-named refusal and a non-zero exit rather than a silently
/// unfiltered or silently truncated table.
pub(crate) fn run_stock_variance(conn: &Connection, args: &StockVarianceArgs) -> Result<()> {
    let store = Store::new(conn);
    let rows = store
        .stock_variance_report(args.min_difference, args.limit)
        .with_context(|| {
            format!(
                "stock variance report (--min-difference {}, --limit {}; the report accepts --min-difference >= 0 and --limit in 1..={STOCK_VARIANCE_MAX_ROWS})",
                args.min_difference, args.limit
            )
        })?;

    if crate::output::is_json() {
        let document: Vec<StockVarianceJson> = rows.iter().map(StockVarianceJson::from).collect();
        crate::output::json(&document)?;
        return Ok(());
    }

    if rows.is_empty() {
        // CLI-STOCK-VARIANCE-VACUOUS-EMPTY-01: the empty line asserted
        // agreement ("Every (item, location) with movement history has
        // stock_summary.qty agreeing with SUM(stock_movements.delta)") even
        // when there is NO movement history at all — a migrated store with
        // zero stock_movements rows printed that as a clean bill of health,
        // the vacuous truth the report's own help warns about for a missing
        // file. Count the pairs the report could compare: with none, say
        // there is nothing to verify instead of claiming agreement.
        let pairs_with_history: i64 = conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM stock_movements GROUP BY item_id, location_id)",
            [],
            |row| row.get(0),
        )?;
        println!(
            "{}",
            empty_report_line(args.min_difference, pairs_with_history)
        );
        return Ok(());
    }

    println!("{}", format_report_header(&rows, args.min_difference));
    for line in format_variance_rows(&rows) {
        println!("{line}");
    }
    if let Some(note) = bound_note(&rows, args.limit) {
        println!();
        println!("{note}");
    }
    println!();
    println!("{HELP_WHY}");
    println!();
    println!("{HELP_BYTES_NOT_CONTENT}");
    Ok(())
}

#[cfg(test)]
#[path = "stock_variance_tests.rs"]
mod tests;
