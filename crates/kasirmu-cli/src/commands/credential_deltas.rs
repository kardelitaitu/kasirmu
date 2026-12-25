//! Credential delta-ledger hygiene — `kasir credential-deltas`.
//!
//! Deletes rows from the settings delta ledger (`setting_updated`) whose
//! `key` is on the shared credential deny list, prints one row-count per
//! key, and never prints or logs a value.
//!
//! The match is deliberately BY KEY NAME, not by value shape. The ledger's
//! `value` column is bare TEXT with no marker distinguishing ciphertext
//! from plaintext, the only shape predicate in the tree is private, and a
//! 44-character base64 plaintext decoy is indistinguishable from real
//! ciphertext without the key — so anything that decided by looking at a
//! value would get it wrong on real data. The deny list is imported from
//! platform-core (through the `kasirmu-core` re-export, so this lane adds no new
//! dependency edge and no third copy of the list).
//!
//! Bounded operator command by design: it runs only when a person invokes
//! it. No startup hook, no migration, no retention policy for non-credential
//! keys (age-based retention that keeps the newest rows can never remediate
//! credentials — a credential delta IS the newest row for its key).
//! The live `settings` table is READ by the census and reported form by
//! form, but this command NEVER writes or deletes a `settings` row, with or
//! without `--confirm`: a ledger row is a copy nothing reads back, while a
//! settings row IS the value in use. The whole-file backup stays out of scope.
//!
//! The command reports TWO populations, and the module is split along that
//! line: this file owns the DELETABLE half — the `setting_updated` ledger, its
//! count, its purge and the one name resolver both halves match through — while
//! the READ-ONLY half, the live `settings` census and its value classifier, lives
//! in the sibling [`credential_settings`](super::credential_settings) module.
//! The split is the report's own `1 of 2` / `2 of 2` seam, and it is load-bearing
//! rather than cosmetic: with the census in another file, "no flag deletes a
//! settings row" is checkable by reading the one module that mentions `settings`
//! instead of trusting a whole-file read.

use std::sync::LazyLock;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};

use kasirmu_core::settings::keys::{SECRET_KEY_DENY_LIST, credential_base, normalised_candidate};

use crate::cli::CredentialDeltasArgs;

// The read-only half. Re-exported rather than imported one name at a time
// because `credential_deltas_tests.rs` is a CHILD of this module (`#[path]` mod
// tests below), so its `use super::*` sees what this module sees — the tests
// exercise both halves through this one file's test module.
pub(crate) use super::credential_settings::*;

/// The ledger this command reads and prunes.
pub(crate) const LEDGER_TABLE: &str = "setting_updated";

/// Why deletion is safe — date-qualified, because a reader in six months
/// cannot tell whether it is still true without the citation.
pub(crate) const SAFETY_BASIS: &str = concat!(
    "Why deleting is safe AS OF 2026-09-12 (decision review, ",
    "docs/decisions/2026-09-12-adr52-tracked-settings-funnel-refuses-cleartext-credentials.md): ",
    "nothing reads this ledger back — its only two production SELECTs take the version integer ",
    "and neither reads the value, and `get_version`, the function that would have made it a ",
    "concurrency contract, has zero production callers. That is a dated claim, not an invariant: ",
    "re-check it before trusting this line."
);

/// The contract this command knowingly breaks, stated before it writes.
pub(crate) const RESTART_WARNING: &str = concat!(
    "WARNING: deleting a key's rows restarts its version sequence at 1, which violates the ",
    "documented gapless-sequence contract of the ledger (migration 116, ",
    "idx_setting_updated_unique_version). The writer tolerates a restarted sequence; any future ",
    "reader that cached a high version would see it go backwards."
);

/// The sentence that matters most: this command is not a fix.
///
/// Deliberately COUNT-FREE. This sentence used to assert that "nine of the
/// fourteen credential keys sit in plaintext" while the same run printed a
/// deny list of seventeen — and the two numbers were not even measurements of
/// the same population: fourteen is the size of the key fixture in
/// `crates/kasirmu-core/tests/integration/credential_storage_form.rs` (a census of 14 keys chosen
/// because they have setters to walk, not because the deny list has 14 rows),
/// nine is how many of THOSE landed cleartext in that census, and seventeen is
/// `SECRET_KEY_DENY_LIST.len()` today. Restating any of them here rots the day
/// anyone edits either list or that fixture, and a rotting number in a warning
/// line is worse than no number because it reads as measured. The count that is
/// true is the one this run prints from the database in front of the operator.
pub(crate) const HYGIENE_NOT_REMEDIATION: &str = concat!(
    "This is HYGIENE, not remediation. The delta ledger is the SECONDARY carrier; the dominant ",
    "one is the live `settings` table, which the SETTINGS block below counts against THIS database ",
    "on this run (no fixed key count is quoted here, because the last one quoted was a test ",
    "fixture's population and rotted), plus every whole-file page copy (.db / .backup.db), which the ",
    "CLI README already documents as the plaintext carrier. A perfect sweep of this ledger leaves the ",
    "main problem untouched — running this and believing the exposure is closed is worse than ",
    "running nothing."
);

/// What the command does, as the head of the long help.
pub(crate) const HELP_HEAD: &str = concat!(
    "Report (default) or delete (--confirm) rows in the settings delta ledger `setting_updated` whose\n",
    "key is on the credential deny list, AND report the live `settings` table's credential rows in a\n",
    "separate SETTINGS block with their derived storage form. The two populations are counted, printed\n",
    "and totalled SEPARATELY and are never added together: ledger rows are history, settings rows are\n",
    "the value in use. Matching is by KEY NAME only, through the shared platform-core\n",
    "predicate, so every spelling of a listed key matches, not just its canonical one: the value column is\n",
    "bare TEXT,\n",
    "a plaintext secret and a ciphertext blob are indistinguishable without the key, and any\n",
    "value-shape heuristic would be wrong on real data. No value is ever printed or logged. The deny\n",
    "list is imported from platform-core, never copied here. A bare invocation deletes nothing;\n",
    "--confirm deletes from the LEDGER ONLY — no flag ever makes this command delete a settings row."
);

/// What the command deliberately does not do, as the middle of the long help.
pub(crate) const HELP_SCOPE: &str = concat!(
    "Out of scope on purpose: no startup hook, no migration, no retention policy for non-credential\n",
    "keys (age-based retention keeps the newest rows, and a credential delta IS the newest row for its\n",
    "key), DELETING from the live `settings` table (its rows are read and reported, never purged), and\n",
    "the whole-file backup."
);

/// The byte-level caveat, in the help rather than discovered by an operator.
/// `crate::commands::open_db` sets `PRAGMA journal_mode=WAL` on EVERY CLI path
/// (unchanged by this command, deliberately), so even a bare report rewrites the
/// database header and creates `<db>-wal` / `<db>-shm` beside the file. And
/// `--db` defaults to `var/kasir.db` (relative to the working directory), which
/// `Connection::open` will CREATE if it is not there.
pub(crate) const HELP_BYTES_NOT_CONTENT: &str = concat!(
    "READ-ONLY IN CONTENT, NOT BYTE-FOR-BYTE: a bare run updates no row and deletes nothing, but the\n",
    "CLI opens the database with PRAGMA journal_mode=WAL, which persists WAL in the file header\n",
    "(measured: byte 18 of the database header reads 2 after a run) and creates <db>-wal and\n",
    "<db>-shm beside it for the duration of the run, so the bytes and the mtime DO change on a\n",
    "report. A clean close checkpoints the sidecars away, so their absence afterwards is NOT\n",
    "evidence the file was untouched. And --db defaults to var/kasir.db relative to the working directory,\n",
    "where opening a MISSING path creates one. Take a copy first and run the census on the copy:\n",
    "kasir backup --output <copy.db>, then kasir credential-deltas --db <copy.db>. Do not do this to a\n",
    "live store."
);

/// The line that keeps the SETTINGS block honest about what it will not do.
pub(crate) const SETTINGS_REPORT_ONLY: &str = concat!(
    "The settings rows above are REPORTED AND NOT PURGED, with or without --confirm: the delete lane\n",
    "stays on the ledger. That is not timidity, it is that a settings row is the value the app is using\n",
    "right now — deleting settings.sync.auth_token would be INERT (nothing reads that key back, which is\n",
    "why it is on the list), while deleting settings.smtp_config would BREAK A WORKING MAILBOX. Same\n",
    "table, same query, two different consequences, so nothing is deleted from it by this tool."
);

/// Why the ledger total cannot be read as a machine count.
pub(crate) const LEDGER_TOTAL_IS_NOT_A_MACHINE_COUNT: &str = concat!(
    "The LEDGER total is NOT the number of affected machines. One install appends many ledger rows per\n",
    "key (one per tracked write, per terminal), so N rows is a count of historical WRITES, not of\n",
    "installs or of live secrets. The count that answers 'how many machines' is the SETTINGS row count,\n",
    "one row per key per install — which is exactly why the two blocks are printed apart."
);

/// The whole long help, assembled from the SAME constants the completion
/// output prints, so the help text and the run can never disagree.
pub(crate) static LONG_HELP: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{HELP_HEAD}\n\n{SAFETY_BASIS}\n\n{RESTART_WARNING}\n\n{HELP_SCOPE}\n\n{HELP_BYTES_NOT_CONTENT}\n\n{SETTINGS_REPORT_ONLY}\n\n{HYGIENE_NOT_REMEDIATION}"
    )
});

/// One `(key, row count)` pair, only for deny-listed keys that have rows.
pub(crate) type DeltaCounts = Vec<(&'static str, usize)>;

/// Resolve a stored ledger key to the canonical deny-list entry it is one
/// spelling of, or `None` when the shared predicate says it is no credential
/// key at all.
///
/// Membership is `is_secret_setting_key`'s call — the same predicate the write
/// funnel and the raw read-back use — so this tool never develops its own
/// opinion of what a credential key is, and never in a second language: there
/// is deliberately no SQL `LOWER`/`TRIM` here, because the deny list lives in
/// platform-core and the decision must live here too.
///
/// The fold lives in platform-core ([`normalised_candidate`]), so this is the same
/// fold the predicate uses and there is one definition in the tree rather than two
/// that can drift. A label is needed because the deny list is the only thing with a
/// stable spelling to report and delete under, while the ledger stores whatever
/// spelling a writer used.
///
/// It no longer ERRORS. The old version bailed on the first folded name that
/// matched no deny-list entry, on the theory that a silent skip undercounts and an
/// undercount hides cleartext credentials. 4142156ec made that arm unreachable and
/// replaced it with something quieter: is_secret_setting_key is now
/// credential_base().is_some(), and credential_base is suffix-blind by decision
/// (keys_tests::decision_pin_credential_base_is_suffix_blind), so a scoped row like
/// stripe.api_key:tenant-a stopped aborting the walk and started walking straight
/// past it. A tool that goes red in front of a merchant does not get used; a tool
/// that reports zero about rows it cannot see gets trusted. So the walk is TOTAL
/// now: every stored spelling resolves to a CredentialName, and a name that merely
/// resembles a credential is REPORTED rather than skipped or fatal.
pub(crate) fn canonical_credential_key(stored: &str) -> Option<&'static str> {
    match resolve_credential_name(stored) {
        CredentialName::Exact { base } => Some(base),
        _ => None,
    }
}

/// A stored settings key classified by NAME only. Every field is a `&'static str`,
/// either a deny-list entry or a fixed marker, which makes the leak guarantee
/// structural rather than a discipline: a tenant suffix is operator data, and there
/// is nowhere in this type for it to go. It cannot be returned, printed, counted into
/// a label or logged, because no field can hold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CredentialName {
    /// Resolves through [`credential_base`] to a deny-list entry verbatim. The only
    /// arm [`purge_credential_deltas`] acts on.
    Exact { base: &'static str },
    /// Looks like a deny-list entry plus a scope suffix. Reported under the base it
    /// resembles, with a fixed marker standing in for the suffix. Deliberately NOT a
    /// claim that the row IS a credential: credential_base answers None for it, so
    /// today no gate refuses it on read or egress. It is a claim that the NAME is
    /// shaped like one, which is the most a name-only walk can honestly say.
    Resembles {
        base: &'static str,
        marker: &'static str,
    },
    /// Nothing about this name looks like a credential. store.name and
    /// currency.default land here, which is the point: the census does not flag
    /// every dotted key in the table.
    Unrelated,
}

/// What a near-name carries in place of its suffix. Fixed text, so the suffix never
/// has anywhere to be stored or printed.
pub(crate) const SCOPE_MARKER: &str = "+resembles";

/// The separators that make a suffixed name look scoped: the two forms the
/// suffix-blind decision pin enumerates (keys_tests::suffixed_variants), matched to
/// that decision rather than extended with a third. Naming a separator here widens
/// NOTHING — credential_base, is_secret_setting_key and the egress predicate are
/// untouched, so a Resembles row is still not treated as a credential by any gate.
/// This table only decides what the census is willing to say out loud.
const SCOPE_SEPARATORS: &[char] = &[':', '.'];

/// Total function from a stored spelling to a name verdict. Exact wins first, by
/// delegating to [`credential_base`] so identity is still decided in exactly one
/// place; only a name that misses that is tested for a scope suffix.
pub(crate) fn resolve_credential_name(stored: &str) -> CredentialName {
    if let Some(base) = credential_base(stored) {
        return CredentialName::Exact { base };
    }
    let folded = normalised_candidate(stored);
    let resembles = SECRET_KEY_DENY_LIST.iter().find(|entry| {
        folded.len() > entry.len()
            && folded.starts_with(*entry)
            && folded
                .as_bytes()
                .get(entry.len())
                .is_some_and(|byte| SCOPE_SEPARATORS.contains(&(*byte as char)))
    });
    match resembles {
        Some(base) => CredentialName::Resembles {
            base,
            marker: SCOPE_MARKER,
        },
        None => CredentialName::Unrelated,
    }
}

/// Count ledger rows per deny-listed key, in deny-list order.
///
/// Reads only the `key` column and a count — never `value` — so the scan
/// itself cannot echo a credential.
///
/// Membership is decided by the shared `is_secret_setting_key` predicate, not
/// by an exact compare against a deny-list constant: the ledger's `key` column
/// is bare TEXT under SQLite BINARY collation, so a row stored as
/// `STRIPE.API_KEY` or `"stripe.api_key "` is a distinct row that an exact
/// compare silently skips — and a skipped row is a cleartext credential the
/// operator is told is not there. The predicate trims and case-folds, so every
/// spelling of a deny-listed key is counted and reported together under its
/// canonical key, through [`canonical_credential_key`] — the SAME resolver
/// [`purge_credential_deltas`] consults, which is what stops the count and the
/// delete drifting apart again.
pub(crate) fn scan_credential_deltas(conn: &Connection) -> Result<DeltaCounts> {
    let mut totals: DeltaCounts = SECRET_KEY_DENY_LIST
        .iter()
        .map(|key| (*key, 0usize))
        .collect();
    let sql = format!("SELECT key, COUNT(*) FROM {LEDGER_TABLE} GROUP BY key");
    let mut stmt = conn
        .prepare(&sql)
        .with_context(|| format!("reading the {LEDGER_TABLE} ledger"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .with_context(|| format!("reading the {LEDGER_TABLE} ledger"))?;
    for row in rows {
        let (key, count) = row.context("counting ledger rows")?;
        // `Ok(None)` is the only skip, and it means the shared predicate says
        // this key is not a credential at all.
        if let Some(canonical) = canonical_credential_key(&key)
            && let Some(entry) = totals
                .iter_mut()
                .find(|(deny_key, _)| *deny_key == canonical)
        {
            entry.1 += count.max(0) as usize;
        }
    }
    totals.retain(|(_, count)| *count > 0);
    Ok(totals)
}

/// Rows whose NAME resembles a deny-listed credential plus a scope suffix, counted
/// per canonical base and kept in its own bucket. Separate from the exact totals on
/// purpose: an exact row is a credential this tool can delete, a near-name is a
/// decision about what a scoped name means that nobody has authorised yet.
///
/// The map key is the BASE, a `&'static str` from the deny list, never the stored
/// spelling — see CredentialName. The tenant suffix has no representation here at
/// all, so it cannot be returned by this function, printed by the report, or reach a
/// log.
pub(crate) fn scan_resembling_names(conn: &Connection, table: &str) -> Result<ScopedCounts> {
    let mut totals: ScopedCounts = SECRET_KEY_DENY_LIST
        .iter()
        .map(|key| (*key, 0usize))
        .collect();
    let sql = format!("SELECT key, COUNT(*) FROM {table} GROUP BY key");
    let mut stmt = conn
        .prepare(&sql)
        .with_context(|| format!("reading the {table} table"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .with_context(|| format!("reading the {table} table"))?;
    for row in rows {
        let (stored, count) = row.with_context(|| format!("counting {table} rows"))?;
        if let CredentialName::Resembles { base, .. } = resolve_credential_name(&stored)
            && let Some(entry) = totals.iter_mut().find(|(b, _)| *b == base)
        {
            entry.1 += count.max(0) as usize;
        }
    }
    totals.retain(|(_, count)| *count > 0);
    Ok(totals)
}

/// One line per base that has near-names, with the marker instead of the suffix.
pub(crate) fn format_resembling_names(rows: &ScopedCounts) -> Vec<String> {
    rows.iter()
        .map(|(base, count)| {
            format!(
                "{count:>6} row(s)  base = {base}  name = {base}{SCOPE_MARKER} (suffix not shown)"
            )
        })
        .collect()
}

/// Delete every ledger row the shared credential predicate claims, in ONE
/// transaction.
///
/// Enumerates the spellings actually stored, asks [`canonical_credential_key`]
/// (and through it `is_secret_setting_key`) about each, and deletes by bound
/// parameter against the STORED spelling — so every row the scan counted is a
/// row this removes, including `STRIPE.API_KEY` and `"stripe.api_key "`. No SQL
/// `LOWER`/`TRIM` in the `WHERE`: the match happens in Rust, once, through the
/// same resolver the count uses, so the two paths cannot develop separate
/// opinions of what a credential key is.
///
/// Returns the per-canonical-key counts deleted. Error text names canonical
/// keys only — never a value, and never a stored spelling.
pub(crate) fn purge_credential_deltas(conn: &Connection) -> Result<DeltaCounts> {
    let tx = conn
        .unchecked_transaction()
        .context("beginning the ledger purge transaction")?;
    let select = format!("SELECT DISTINCT key FROM {LEDGER_TABLE}");
    let stored: Vec<String> = {
        let mut stmt = tx
            .prepare(&select)
            .with_context(|| format!("reading the {LEDGER_TABLE} ledger"))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .with_context(|| format!("reading the {LEDGER_TABLE} ledger"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .context("listing the stored ledger keys")?
    };
    let delete = format!("DELETE FROM {LEDGER_TABLE} WHERE key = ?1");
    let mut deleted: DeltaCounts = Vec::new();
    for key in &stored {
        let Some(canonical) = canonical_credential_key(key) else {
            continue;
        };
        let n = tx
            .execute(&delete, params![key])
            .with_context(|| format!("deleting {LEDGER_TABLE} rows for key {canonical}"))?;
        if n > 0 {
            match deleted.iter_mut().find(|(k, _)| *k == canonical) {
                Some(entry) => entry.1 += n as usize,
                None => deleted.push((canonical, n as usize)),
            }
        }
    }
    tx.commit().context("committing the ledger purge")?;
    // Report in deny-list order — the order the scan prints in — so a counted
    // line and a deleted line are the same line.
    deleted.sort_by_key(|(canonical, _)| {
        SECRET_KEY_DENY_LIST
            .iter()
            .position(|key| key == canonical)
            .unwrap_or(usize::MAX)
    });
    Ok(deleted)
}

/// Ledger rows whose name only RESEMBLES a credential: base, then row count.
/// Kept apart from [`DeltaCounts`] because the two buckets answer different
/// questions and only one of them may be deleted.
pub(crate) type ScopedCounts = Vec<(&'static str, usize)>;

/// Refuse a database that is not a store database BEFORE reporting a clean zero
/// against it: the in-scope half of the path footgun.
///
/// --db defaults to var/kasir.db relative to the working directory and Connection::open
/// CREATES a missing path, so a mistyped database opened an empty file, every
/// count here returned zero, and the command reported "nothing to delete" about
/// a file it had just made. Checking that both tables exist is the strongest
/// claim available from a borrowed &Connection, and the message names the
/// resolved path so an operator learns where the ghost came from. The CREATE
/// itself now happens upstream for this command: b0242e5e4 added
/// commands::open_store_for_credential_deltas, which refuses a path it would have to
/// create before opening it, while commands::open_db still creates for every other
/// subcommand on purpose because migrate / init-db / restore provisioning a database on
/// first run is legitimate. So arriving here means the file exists and is not a store.
pub(crate) fn require_store_database(conn: &Connection) -> Result<()> {
    let path = conn
        .path()
        .map(|p| p.to_string())
        .unwrap_or_else(|| "<unknown path>".to_string());
    for table in [SETTINGS_TABLE, LEDGER_TABLE] {
        let present: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .with_context(|| format!("looking for the {table} table"))?;
        if present == 0 {
            anyhow::bail!(
                "the database at {path} has no {table} table, so it is not a migrated kasir.mu store and every count below would read zero. Note that --db defaults to var/kasir.db relative to the working directory and opening a MISSING path CREATES one, so this file may have been made by the very command meant to inspect it. Point --db at a real store, or take a copy first with kasir backup --output <copy.db> and run this against the copy."
            );
        }
    }
    Ok(())
}

/// Render `(key, count)` pairs as text. Values are never part of this.
pub(crate) fn format_delta_counts(counts: &DeltaCounts) -> Vec<String> {
    counts
        .iter()
        .map(|(key, count)| format!("{count:>6} row(s)  key = {key}"))
        .collect()
}

/// Total rows across the per-key counts.
pub(crate) fn total_rows(counts: &DeltaCounts) -> usize {
    counts.iter().map(|(_, count)| *count).sum()
}

/// `kasir credential-deltas` — report both populations, delete from the ledger only.
pub(crate) fn run_credential_deltas(conn: &Connection, args: &CredentialDeltasArgs) -> Result<()> {
    require_store_database(conn)?;
    let found = scan_credential_deltas(conn)?;
    let found_total = total_rows(&found);
    let settings = scan_credential_settings(conn)?;
    let settings_total = total_settings_rows(&settings);
    let cleartext_total = total_cleartext_rows(&settings);

    if crate::output::is_json() {
        // The text report is unusually prose-heavy by design (it explains what
        // is and is not safe to delete). JSON consumers get the counts and the
        // exact key names only; near-name suffixes are operator data and stay
        // out of the document, matching the text report, which never shows them.
        let ledger_near = scan_resembling_names(conn, LEDGER_TABLE)?;
        let ledger_near_total: usize = ledger_near.iter().map(|(_, count)| count).sum();
        let settings_near = scan_resembling_names(conn, SETTINGS_TABLE)?;
        let settings_near_total: usize = settings_near.iter().map(|(_, count)| count).sum();
        let mut document = serde_json::json!({
            "ok": true,
            "deny_list_keys": SECRET_KEY_DENY_LIST.len(),
            "ledger": {
                "exact_total": found_total,
                "exact": found
                    .iter()
                    .map(|(key, rows)| serde_json::json!({"key": key, "rows": rows}))
                    .collect::<Vec<_>>(),
                "near_name_total": ledger_near_total,
            },
            "settings": {
                "total": settings_total,
                "cleartext_total": cleartext_total,
                "encrypted_total": total_encrypted_rows(&settings),
                "excluded_total": total_excluded_rows(&settings),
                "untested_total": total_untested_rows(&settings),
                "by_key": settings
                    .iter()
                    .map(|row| serde_json::json!({"key": row.key, "rows": row.rows}))
                    .collect::<Vec<_>>(),
                "near_name_total": settings_near_total,
            },
            "deleted": serde_json::Value::Null,
        });
        if args.confirm {
            let deleted = purge_credential_deltas(conn)?;
            document["deleted"] = serde_json::json!({
                "ledger_rows": total_rows(&deleted),
                "by_key": deleted
                    .iter()
                    .map(|(key, rows)| serde_json::json!({"key": key, "rows": rows}))
                    .collect::<Vec<_>>(),
            });
        }
        crate::output::json(&document)?;
        return Ok(());
    }

    println!("{}", LONG_HELP.as_str());
    println!();
    println!(
        "Deny list: {} keys, imported from platform-core (never copied into this crate).",
        SECRET_KEY_DENY_LIST.len()
    );
    println!();

    println!("---- 1 of 2: LEDGER [{LEDGER_TABLE}] — deletable ----");
    if found_total == 0 {
        println!("Ledger rows for deny-listed keys: 0 — nothing to delete.");
    } else {
        println!(
            "Ledger rows for deny-listed keys: {found_total} across {} key(s):",
            found.len()
        );
        for line in format_delta_counts(&found) {
            println!("  {line}");
        }
    }
    let ledger_near = scan_resembling_names(conn, LEDGER_TABLE)?;
    let ledger_near_total: usize = ledger_near.iter().map(|(_, count)| count).sum();
    if ledger_near_total > 0 {
        println!(
            "NEAR-NAMES (reported, NOT deleted): ledger rows whose name resembles a credential base plus a scope suffix. The suffix is operator data and is never shown:",
        );
        for line in format_resembling_names(&ledger_near) {
            println!("  {line}");
        }
    }
    println!(
        "LEDGER TOTAL: {found_total} row(s) EXACT + {ledger_near_total} row(s) NEAR-NAME; only EXACT rows are ever deleted. {LEDGER_TOTAL_IS_NOT_A_MACHINE_COUNT}"
    );
    println!();

    println!("---- 2 of 2: LIVE SETTINGS [{SETTINGS_TABLE}] — REPORT ONLY, never deleted ----");
    if settings_total == 0 {
        println!("Settings rows for deny-listed keys: 0.");
    } else {
        println!(
            "CLEARTEXT HEADLINE: {cleartext_total} of {settings_total} live settings row(s) hold a deny-listed credential in cleartext. Form per key, as far as the value column can say:"
        );
        for line in format_setting_counts(&settings) {
            println!("  {line}");
        }
        let near = scan_resembling_names(conn, SETTINGS_TABLE)?;
        let near_total: usize = near.iter().map(|(_, count)| count).sum();
        if near_total > 0 {
            println!(
                "NEAR-NAMES (reported, NOT deleted, NOT counted as cleartext either): settings rows whose name resembles a credential base plus a suffix. credential_base is suffix-blind, so these resolve to no base and no gate refuses them today:",
            );
            for line in format_resembling_names(&near) {
                println!("  {line}");
            }
        }
        println!("{LEGACY_PLAINTEXT_NOTE}");
    }
    let encrypted_total = total_encrypted_rows(&settings);
    let excluded_total = total_excluded_rows(&settings);
    let untested_total = total_untested_rows(&settings);
    println!(
        "SETTINGS TOTAL: {settings_total} row(s) — {cleartext_total} positively cleartext, {encrypted_total} resolved encrypted, {excluded_total} EXCLUDED from that headline (INVALID, undeterminable, or machine-bound untested). This total is NEVER added to, or read as, the LEDGER TOTAL above, which counts a different table."
    );
    if excluded_total > 0 {
        println!("{EXCLUDED_ROWS_NOTE}");
    }
    if untested_total > 0 {
        println!(
            "EXCLUDED BECAUSE UNTESTED: {untested_total} row(s) sit on a MACHINE-BOUND family (license.api_key, sealed with the installation machine id), and that count is NOT zero. This tool lists those rows and does not test them: it neither reads the fingerprint to decrypt them nor calls the value cleartext, because a machine-bound row can be either, and the two are indistinguishable from here."
        );
    }
    println!("{SETTINGS_REPORT_ONLY}");
    println!();

    println!("{SAFETY_BASIS}");
    println!("{RESTART_WARNING}");
    println!();

    if !args.confirm {
        println!(
            "NOTHING DELETED — a bare invocation only reports. Re-run with --confirm to delete the LEDGER rows above; --confirm will not delete any SETTINGS row above either."
        );
        println!("{HELP_BYTES_NOT_CONTENT}");
        println!("{HYGIENE_NOT_REMEDIATION}");
        return Ok(());
    }

    let deleted = purge_credential_deltas(conn)?;
    let deleted_total = total_rows(&deleted);
    if deleted_total == 0 {
        println!("Deleted 0 LEDGER rows (nothing matched at delete time).");
    } else {
        println!(
            "Deleted {deleted_total} LEDGER row(s) across {} key(s) in one transaction:",
            deleted.len()
        );
        for line in format_delta_counts(&deleted) {
            println!("  {line}");
        }
    }
    println!(
        "Deleted 0 row(s) from [{SETTINGS_TABLE}]: the settings census is report-only and no flag changes that."
    );
    println!("{HYGIENE_NOT_REMEDIATION}");
    Ok(())
}

#[cfg(test)]
#[path = "credential_deltas_tests.rs"]
mod tests;
