/*
last audited 25-07-26 by RSA-Agent (kasirmu-cli slice A: commands deep read; CLI-1 + CLI-2 + CLI-3 + CLI-4 FIXED, CLI-5 FIXED 25-07-26 via this split)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: CLI-1 FIXED — run_import_kasirpkg sale imports now use the new tx-aware Store::create_sale_in_tx (the previous store.create_sale opened a nested transaction inside the import transaction and failed with cannot-start-a-transaction-within-a-transaction, rolling back sale imports). CLI-2 FIXED — init-db seeds the admin user with a real argon2 hash of the documented default PIN 1234 (never-verifying hashed_pin_placeholder locked the first-run admin out) and prints a change-it-now warning. CLI-3 FIXED — run_user_create validates the --pin-hash argument as an argon2 PHC string (argon2 PHC parse + algorithm check, new argon2 workspace dep; placeholder/garbage/foreign-algorithm values are rejected up front). CLI-4 FIXED — run_restore checkpoints the WAL (TRUNCATE) then deletes stale -wal/-shm sidecars before the backup copy (simulated-crash test; hot sidecars would otherwise win the next open and resurrect pre-restore data). CLI-5 FIXED — the 1,290-line commands.rs is split into per-command-family modules under commands/ (db, backup, catalog, product, sale, customer, user, kasirpkg), each well under the 600-line guideline; behavior is unchanged and commands_tests.rs keeps exercising every family through the mod.rs re-exports. Otherwise clean: parameterized SQL, single-tx import for other types, recoverable currency UTF-8 handling per RUST-07, Argon2id + AES-256-GCM export path, dry-run support
next: none | perf: N/A
*/
//! Command implementations for the `kasir` CLI.
//!
//! Subcommand handlers live in per-family modules (`db`, `backup`,
//! `catalog`, `product`, `sale`, `customer`, `user`, `kasirpkg`,
//! `credential_deltas`, `credential_settings`, `stock_variance`, `rekey`); this
//! module owns database opening, the clap dispatch entry point, and the
//! re-exports that keep the sibling `commands/tests/` tree family-wide.

#![allow(clippy::items_after_test_module)]

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser};
use rusqlite::OpenFlags;

use crate::cli::*;
use crate::error::CliError;
use crate::seed_demo::run_seed_demo;

pub(crate) mod audit;
pub(crate) mod backup;
pub(crate) mod catalog;
pub(crate) mod completions;
pub(crate) mod credential_deltas;
pub(crate) mod credential_settings;
pub(crate) mod customer;
pub(crate) mod db;
pub(crate) mod db_health;
pub(crate) mod kasirpkg;
pub(crate) mod product;
pub(crate) mod rekey;
pub(crate) mod report;
pub(crate) mod sale;
pub(crate) mod settings;
pub(crate) mod stock_variance;
pub(crate) mod user;

// Family re-exports: the dispatch below and `commands/tests/` (which
// uses `use super::*`) address handlers through this module. Globs keep
// every family handler visible without enumerating them here.
//
// `credential_settings` is deliberately NOT globbed here. It is the read-only
// half of `credential-deltas` and is re-exported by its sibling
// `credential_deltas` (see the `pub(crate) use` there), which is what keeps
// `credential_deltas_tests.rs` — a child of `credential_deltas` — able to reach
// the census symbols through its own `use super::*`. Globbing it here as well
// is redundant and trips `unused_imports`.
pub(crate) use backup::*;
pub(crate) use catalog::*;
pub(crate) use credential_deltas::*;
pub(crate) use customer::*;
pub(crate) use db::*;
pub(crate) use kasirpkg::*;
pub(crate) use product::*;
pub(crate) use rekey::*;
pub(crate) use sale::*;
pub(crate) use stock_variance::*;
pub(crate) use user::*;

// Re-exported in turn by the `use super::*` in `commands/tests/`.
use kasirmu_core::Currency;
#[cfg(test)]
use kasirmu_core::db::Store;
#[cfg(test)]
use kasirmu_core::{CoreError, Money, SaleStatus};
use rusqlite::Connection;
#[cfg(test)]
use std::str::FromStr;

/// Render a minor-unit amount together with its currency code for the list
/// views (`product list` Price, `sale list` Total).
///
/// CLI-LIST-CURRENCY-CODE-01: both lists printed `format_minor(...)` alone —
/// `12.00` for a USD product and `1200` for an IDR one — while `product get`
/// and `sale get` print the code (`12.00 USD`, `1200 IDR`) and the CLI accepts
/// mixed-currency stores (`product create --currency`). Two rows with the same
/// printed number could be 100× apart and nothing on the list said which unit
/// it was. Append the code on every row, matching `customer get`'s
/// `format_customer_spent` shape.
pub(crate) fn format_money_with_code(minor_units: i64, currency: Currency) -> String {
    format!(
        "{} {}",
        kasirmu_core::format_minor(minor_units, currency),
        currency
    )
}

/// Percent-decode a SQLite `file:` URI component (`%XX` escapes).
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2]))
        {
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One hexadecimal digit of a `%XX` escape.
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Split a SQLite `file:` URI into its decoded filesystem path and decoded
/// query `key=value` pairs (fragment dropped). `None` for a plain path.
fn sqlite_file_uri(path: &str) -> Option<(String, Vec<(String, String)>)> {
    let rest = path.strip_prefix("file:")?;
    let before_fragment = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (raw_path, query) = before_fragment
        .split_once('?')
        .unwrap_or((before_fragment, ""));
    let decoded_path = percent_decode(raw_path);
    let mut pairs = Vec::new();
    if !query.is_empty() {
        for part in query.split('&') {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            pairs.push((percent_decode(key), percent_decode(value)));
        }
    }
    Some((decoded_path, pairs))
}

/// Whether a plain or decoded `--db` path is blank: empty, whitespace
/// only, or a whitespace-only final component (`var/   `). A blank name
/// provisions a database file the operator cannot find in a listing.
fn db_path_is_blank(path: &str) -> bool {
    path.trim().is_empty()
        || std::path::Path::new(path)
            .file_name()
            .is_some_and(|name| name.to_string_lossy().trim().is_empty())
}

/// Whether a `--db` value names a private temporary/in-memory SQLite database
/// rather than a file an operator can reopen.
///
/// Covers the plain spellings (`""`, `:memory:`) and the `file:` URI forms:
/// a URI whose path component is empty or `:memory:`, or whose query carries
/// `mode=memory` (SQLite decodes URI query values, so `mem%6fry` and
/// `%3Amemory%3A` are caught too). [`open_db`] additionally checks
/// `PRAGMA database_list` after opening, which catches any spelling SQLite
/// accepts as in-memory that this parser does not know about.
fn db_path_names_no_file(path: &str) -> bool {
    if db_path_is_blank(path) || path.eq_ignore_ascii_case(":memory:") {
        return true;
    }
    let Some((decoded_path, query)) = sqlite_file_uri(path) else {
        return false;
    };
    if db_path_is_blank(&decoded_path) || decoded_path.eq_ignore_ascii_case(":memory:") {
        return true;
    }
    query
        .iter()
        .any(|(key, value)| key == "mode" && value == "memory")
}

/// Open the store database with the CLI's standard pragmas.
pub(crate) fn open_db(path: &str) -> Result<Connection> {
    // CLI-DB-EMPTY-PATH-01: SQLite treats an empty filename as a private
    // temporary database and `:memory:` as an in-memory one. Neither can be
    // reopened, so `--db '' migrate` printed "migrations up to date" and
    // `--db '' init-db` printed "database initialised successfully" while
    // leaving NO file behind — success reported against a store that vanished
    // when the process exited. Refuse both spellings (and the `file:` URI
    // forms that name the same two databases) before any lane runs.
    //
    // CLI-DB-URI-MEMORY-01: `file:x.db?mode=memory`,
    // `file::memory:?cache=shared` and `file:?cache=shared` are the same
    // vanishing store under SQLite's URI syntax — the guard only matched the
    // bare `file::memory:` spelling, so these exited 0 with
    // "applied 84 migration(s)" and no file on disk. `file:` URIs are parsed
    // (percent-decoded) so `mode=memory`, an empty path and `:memory:` are
    // refused like their plain spellings.
    if db_path_names_no_file(path) {
        anyhow::bail!(
            "kasir cannot use {path:?} as --db: an empty database path, a blank (whitespace-only) database path, `:memory:`, a `file:` URI with no file, or a `file:` URI carrying mode=memory all name a private temporary/in-memory SQLite database that vanishes when the process exits, so a provisioning lane would report success against a store no one can reopen. Nothing was created, migrated or written. Pass a real file path (the default is var/kasir.db), e.g. --db var/kasir.db."
        );
    }
    // The default --db path is var/kasir.db, and rusqlite will not create a
    // missing parent. Without this, a fresh clone fails the matrix's migration
    // step on the first run, which is the only place the default is opened.
    //
    // CLI-DB-URI-PARENT-01: for a `file:` URI, `Path::new(path)` starts with
    // the literal "file:" component, so `create_dir_all` created a directory
    // named `file:` in the current working directory instead of the database's
    // real parent (`file:/abs/newdir/app.db` failed to open while leaving a
    // spurious `file:/abs/...` tree in the cwd). Create the parent of the
    // decoded URI path for a URI, and of the path itself otherwise.
    let directory_target: Option<std::path::PathBuf> = match sqlite_file_uri(path) {
        Some((decoded_path, _)) => std::path::Path::new(&decoded_path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf),
        None => std::path::Path::new(path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf),
    };
    if let Some(parent) = directory_target {
        std::fs::create_dir_all(&parent)
            .with_context(|| format!("creating database directory {parent:?}"))?;
    }
    let conn = Connection::open(path).with_context(|| format!("opening database at {path}"))?;
    // Authoritative check for every form SQLite itself treats as in-memory or
    // temporary: `PRAGMA database_list` reports the main database's file path
    // as an empty string for those, whatever the URI spelling. Runs before any
    // pragma that would write to a file, and before the schema probe below.
    let main_file = {
        let mut stmt = conn
            .prepare("PRAGMA database_list")
            .context("reading the database file list")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })
            .context("reading the database file list")?;
        let mut main = None;
        for pair in rows {
            let (name, file) = pair?;
            if name == "main" {
                main = Some(file);
                break;
            }
        }
        main
    };
    if main_file.as_deref().is_some_and(str::is_empty) {
        anyhow::bail!(
            "kasir cannot use {path:?} as --db: SQLite opened it as a private temporary/in-memory database rather than a file on disk, so it vanishes when the process exits. Nothing was migrated or written. Pass a real file path (the default is var/kasir.db), e.g. --db var/kasir.db."
        );
    }
    // CLI-READ-UNMIGRATED-LANE-SCHEMA-01: a file that is not a SQLite database
    // at all used to fail at `enabling WAL` with the raw rusqlite chain
    // "file is not a database / Error code 26". Name the file and the real
    // problem instead. A brand-new or empty file passes this probe.
    if let Err(e) = conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    }) {
        if matches!(
            &e,
            rusqlite::Error::SqliteFailure(inner, _)
                if inner.code == rusqlite::ErrorCode::NotADatabase
        ) {
            anyhow::bail!(
                "the file at {path} is not a SQLite database ({e}), so it is not a kasir.mu store and cannot be read or migrated as one. Point --db at a kasir.mu store (or a backup copy), or at a new file path to provision. Nothing was created, read, written or migrated."
            );
        }
        return Err(e).with_context(|| format!("reading the schema of the database at {path}"));
    }
    conn.pragma_update(None, "foreign_keys", "ON")
        .context("enabling foreign_keys")?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .context("enabling WAL")?;
    Ok(conn)
}

/// Open the store for `credential-deltas` ONLY, refusing a `--db` path that this
/// command would have to CREATE before `open_db` gets the chance to do it.
///
/// The footgun, measured rather than assumed: `--db` defaults to var/kasir.db
/// (relative to the working directory) and `Connection::open` CREATES a missing path, so a
/// mistyped database opened an empty file, every count came back zero, and the
/// command reported nothing-to-delete about a file it had just made — and left
/// the ghost and its sidecars behind even though it deleted nothing.
///
/// Scoped to this one subcommand on purpose. `migrate`, `init-db` and `restore`
/// legitimately PROVISION a database on first run, so pushing this check into the
/// shared `open_db` would convert a one-command footgun into a first-run outage
/// for the rest of the tool, which is a worse bug than the one being fixed.
///
/// This is the FIRST line of defence and it is about the PATH.
/// `credential_deltas::require_store_database` stays the SECOND and is about the
/// CONTENTS: a file that exists but holds no settings table is a distinct failure
/// from a file that does not exist, and the two messages say which of the two they
/// are.
pub(crate) fn open_store_for_credential_deltas(path: &str) -> Result<Connection> {
    if !std::path::Path::new(path).is_file() {
        anyhow::bail!(
            "kasir credential-deltas never opens a store it would have to create: no database exists at {path}. --db defaults to var/kasir.db relative to the working directory, so a mistyped or relative path lands here as a file that is not there, and this command inspects an existing store rather than provisioning one (unlike migrate / init-db / restore, which do create). If you meant to inspect a live store, take a copy first and run against the copy: kasir backup --output <copy.db>, then kasir credential-deltas --db <copy.db>. Nothing was created, read, or deleted."
        );
    }
    open_db(path)
}

/// Open the store for `rekey` ONLY, refusing a `--db` path this command would
/// have to CREATE before `open_db` gets the chance to do it.
///
/// The same footgun as `credential-deltas`, with a sharper edge: `--db` defaults
/// to var/kasir.db relative to the working directory and `Connection::open` CREATES a
/// missing path, so a mistyped database would be opened as an empty file, the
/// rotation would find nothing to sweep, and the command would report a
/// successful rotation of a store it had just made. A rotation is a write, so
/// there is no "merely misleading report" version of this failure.
///
/// Scoped to this one subcommand for the same reason it is scoped there:
/// `migrate`, `init-db` and `restore` legitimately PROVISION a database on first
/// run, so pushing this check into the shared `open_db` would convert a
/// one-command footgun into a first-run outage for the rest of the tool.
pub(crate) fn open_store_for_rekey(path: &str) -> Result<Connection> {
    if !std::path::Path::new(path).is_file() {
        anyhow::bail!(
            "kasir rekey never opens a store it would have to create: no database exists at \
             {path}. --db defaults to var/kasir.db relative to the working directory, so a mistyped or \
             relative path lands here as a file that is not there, and rotating a store that was \
             just created would report success against nothing. If you meant to rotate a live \
             store, take a copy first and run against the copy: kasir backup --output <copy.db>, \
             then kasir rekey --db <copy.db> --confirm. Nothing was created, read, or rotated."
        );
    }
    open_db(path)
}
/// Open an EXISTING store for a lane that never provisions one.
///
/// `--db` defaults to `var/kasir.db`, and `Connection::open` CREATES a missing
/// path. Every read/inspection lane — and `backup`, whose source has to exist —
/// therefore used to open a ghost database, create its `-wal`/`-shm` sidecars,
/// then fail later with `no such table: products` about a file the command
/// itself had just made (measured: `product list`, `backup`, `export`,
/// `export-csv`, `sale get`, `customer get`, `user get`, `inventory get` each
/// left a 4 KiB empty `typo.db` behind and `backup` exited 0 with a 4 KiB
/// "backup" of it). Refuse BEFORE the open so there is no ghost, no sidecar
/// and nothing to misread.
///
/// Provisioning lanes (`migrate`, `init-db`, `seed-demo`, `restore`) call
/// [`open_db`] directly and are unaffected.
pub(crate) fn open_store_existing(path: &str, lane: &str) -> Result<Connection> {
    let conn = open_existing_path(path, lane)?;
    // CLI-READ-UNMIGRATED-LANE-SCHEMA-01: the path guard above is about the
    // PATH. An existing SQLite file that is not a kasir.mu store passes it,
    // and every read lane then failed on the first table it touched with a
    // raw `no such table: products` chain — the same failure import already
    // refuses with a named remedy (CLI-IMPORT-UNMIGRATED-STORE-01). Check
    // `settings` (present in every migrated store, absent from an empty or
    // foreign SQLite file) BEFORE the lane runs, so the operator is told what
    // the file is, what to run, and that nothing was read or written.
    require_migrated_schema(&conn, lane, path)?;
    Ok(conn)
}

/// The PATH half of [`open_store_existing`]: refuse a `--db` path the lane
/// would have to CREATE, then open it. Split out so `import --dry-run` (which
/// only reads the package, never the target schema) can pass the path guard
/// without the schema check — the README promises dry-run stays available on
/// an unmigrated file.
fn require_existing_path(path: &str, lane: &str) -> Result<()> {
    if !std::path::Path::new(path).is_file() {
        let hint = if lane == "backup" {
            "Point --db at the live database file."
        } else {
            "Check the path, or take a copy of a live store first: kasir backup --output <copy.db>, then rerun with --db <copy.db>."
        };
        anyhow::bail!(
            "kasir {lane} reads an existing store and never creates one: no database exists at {path}. --db defaults to var/kasir.db; opening a missing path would create an empty database, and the command would then report on a file it had just made. {hint} Nothing was created, read, or written."
        );
    }
    Ok(())
}

/// Open an existing store through [`require_existing_path`], then writable.
fn open_existing_path(path: &str, lane: &str) -> Result<Connection> {
    require_existing_path(path, lane)?;
    open_db(path)
}

/// Open an existing store read-only for diagnostics that must not mutate it.
///
/// `db status` and `db check` only read; a writable open sets WAL and would
/// fail outright on a damaged file, turning a diagnosable finding into
/// `database disk image is malformed` with no report. Unreadable pages still
/// surface as findings (see `integrity_findings`), never as a silent pass.
fn open_existing_read_only(path: &str, lane: &str) -> Result<Connection> {
    require_existing_path(path, lane)?;
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("opening {path} read-only"))
}

/// Core tables every migrated kasir.mu store carries (all created by the
/// initial migration `20260813_init.sql`). A SQLite file that lacks any of
/// them is not a kasir.mu store, whatever else it contains — notably an
/// unrelated application's `settings` table passes a settings-only check.
const CORE_STORE_TABLES: &[&str] = &[
    "settings",
    "products",
    "categories",
    "sales",
    "customers",
    "users",
    "roles",
    "stock_movements",
    "setting_updated",
];

/// The core store tables absent from `conn`, in declaration order.
pub(crate) fn missing_core_store_tables(
    conn: &Connection,
    path: &str,
) -> Result<Vec<&'static str>> {
    let mut stmt = conn
        .prepare("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1")
        .with_context(|| format!("inspecting the schema of the database at {path}"))?;
    let mut missing = Vec::new();
    for table in CORE_STORE_TABLES {
        let present: i64 = stmt
            .query_row([table], |row| row.get(0))
            .with_context(|| format!("inspecting the schema of the database at {path}"))?;
        if present == 0 {
            missing.push(*table);
        }
    }
    Ok(missing)
}

/// The parenthetical describing what a non-kasir file is missing. Keeps the
/// long-standing `no settings table` wording whenever `settings` is absent.
pub(crate) fn missing_core_tables_note(missing: &[&str]) -> String {
    if missing.contains(&"settings") {
        format!(
            "no settings table; missing core table(s): {}",
            missing.join(", ")
        )
    } else {
        format!("missing core table(s): {}", missing.join(", "))
    }
}

/// Refuse an existing SQLite file that carries no kasir.mu schema at all.
///
/// CLI-FOREIGN-SETTINGS-TABLE-01: this used to check only for a `settings`
/// table. Any other application's SQLite file with a table named `settings`
/// (a common name) passed, and the lane then died with a raw `no such table:
/// products` (or `sales`, `stock_movements`, `roles` …) chain — the exact
/// defect CLI-READ-UNMIGRATED-LANE-SCHEMA-01 set out to remove, reduced to
/// one table by the narrow probe. The check now requires every core store
/// table created by the initial migration, so a foreign file is refused
/// whatever tables it happens to carry.
///
/// `credential-deltas` and `rekey` carry their own, stricter contents checks
/// (`require_store_database` / `require_rekey_database`); the stock-variance
/// report and every lane routed through [`open_store_existing`] land here.
pub(crate) fn require_migrated_schema(conn: &Connection, lane: &str, path: &str) -> Result<()> {
    let missing = missing_core_store_tables(conn, path)?;
    if missing.is_empty() {
        return Ok(());
    }
    let note = missing_core_tables_note(&missing);
    anyhow::bail!(
        "kasir {lane} reads an existing kasir.mu store, but the database at {path} is not a migrated kasir.mu store ({note}); the lane would fail on the first table it touches with `no such table: ...`. Run `kasir migrate --db {path}` to apply this build's schema (or `kasir init-db --db {path}` to apply it and also seed the built-in roles and admin user), or point --db at a real store. Nothing was read or written. Note that --db defaults to var/kasir.db relative to the working directory and opening a MISSING path CREATES one, so this file may have been made by the very command meant to read it."
    );
}

/// The lane name used in the refusal message of [`open_store_existing`].
fn lane_name(command: &Command) -> &'static str {
    match command {
        Command::Migrate(_) => "migrate",
        Command::Db(_) => "db",
        Command::InitDb(_) => "init-db",
        Command::Product(_) => "product",
        Command::Backup { .. } => "backup",
        Command::ExportCsv { .. } => "export-csv",
        Command::Category(_) => "category",
        Command::Inventory(_) => "inventory",
        Command::Sale(_) => "sale",
        Command::Customer(_) => "customer",
        Command::User(_) => "user",
        Command::Settings(_) => "settings",
        Command::Audit(_) => "audit",
        Command::Restore { .. } => "restore",
        Command::Export { .. } => "export",
        Command::Import { .. } => "import",
        Command::SeedDemo(_) => "seed-demo",
        Command::CredentialDeltas(_) => "credential-deltas",
        Command::StockVariance(_) => "stock-variance",
        Command::Rekey(_) => "rekey",
        Command::Report(_) => "report",
        Command::Completions { .. } => "completions",
        Command::Man => "man",
    }
}

/// Open the store a subcommand needs, applying each lane's path guard.
///
/// The guard is per-command because `migrate`, `init-db`, `restore` and
/// `seed-demo` legitimately PROVISION a database on first run, while every
/// read/inspection lane — and `backup`, whose source must already exist —
/// refuses a `--db` path it would have to create. Pulled out of [`run`] so the
/// dispatch decision itself is testable without parsing argv.
pub(crate) fn open_for_command(command: &Command, path: &str) -> Result<Connection> {
    match command {
        // CLI-SEED-DEMO-NO-SLICE-01: validate the slice BEFORE opening so a
        // bare `seed-demo --db typo.db` creates neither the database nor its
        // WAL sidecars. `run_seed_demo` keeps the same check as a second line
        // of defence for direct callers.
        Command::SeedDemo(args) if !args.all && !args.retail && !args.restaurant => {
            Err(crate::error::CliError::Validation {
                field: "slice",
                message: "seed-demo needs a slice: pass --retail, --restaurant or --all (a bare seed-demo selected nothing, yet it still migrated the database and wrote the demo opening-stock ledger before reporting success). Nothing was created, migrated or written.".to_string(),
            }
            .into())
        }
        // CLI-SEED-DEMO-ZERO-DAYS-01 + CLI-SEED-DEMO-DAYS-OVERFLOW-01: validate
        // the history window BEFORE opening so `--days 0` or a huge `--days`
        // creates neither the database nor its WAL sidecars. `run_seed_demo`
        // keeps the same check as a second line of defence for direct callers.
        Command::SeedDemo(args) if crate::seed_demo::validate_seed_days(args.days).is_err() => {
            crate::seed_demo::validate_seed_days(args.days)?;
            unreachable!("guard matched an invalid day count")
        }
        // CLI-RESTORE-GHOST-DB-01: restore legitimately provisions the
        // destination database, but only for a VALID backup. `open_db` ran
        // first, so `restore --input /tmp/no-such-backup.db` left a fresh
        // 4 KiB ghost database on disk even though the candidate was rejected
        // as "not a readable file". Validate the candidate read-only BEFORE
        // opening (and therefore creating) the destination; `restore_from`
        // repeats the validation as its own line of defence.
        Command::Restore { input } => {
            let candidate = std::path::Path::new(input);
            kasirmu_core::db::validate_candidate(candidate)
                .into_result(candidate)
                .map_err(anyhow::Error::from)?;
            open_db(path)
        }
        // CLI-INITDB-PRESET-DRIFT-01: validate the preset BEFORE opening so a
        // mistyped `--preset resturant` creates neither the database nor its
        // WAL sidecars and runs no migrations — the refusal in `run_init_db`
        // is a second line of defence for direct callers.
        Command::InitDb(args)
            if kasirmu_core::features::preset_registry(&args.preset).is_none() =>
        {
            Err(crate::error::CliError::Validation {
                field: "preset",
                message: format!(
                    "unknown preset '{}'; expected one of: simple-retail, restaurant, full-store, cafe, franchise, custom. Nothing was created, migrated or written.",
                    args.preset
                ),
            }
            .into())
        }
        Command::Migrate(_) | Command::InitDb(_) | Command::SeedDemo(_) => open_db(path),
        // Diagnostics split: vacuum writes, status/check must not. A corrupt
        // file cannot be opened read-write at all (setting WAL fails), so a
        // writable open hid the very findings `db check` exists to report.
        Command::Db(args) => match &args.action {
            DbAction::Vacuum { .. } => open_existing_path(path, lane_name(command)),
            DbAction::Status | DbAction::Check { .. } => {
                open_existing_read_only(path, lane_name(command))
            }
        },
        Command::CredentialDeltas(_) => open_store_for_credential_deltas(path),
        // A variance report over a file the command just created would read as a
        // clean ledger. Same footgun, same guard — see open_store_for_stock_variance.
        Command::StockVariance(_) => open_store_for_stock_variance(path),
        // A rotation is a WRITE: rotating a file this command just created would
        // report success against nothing. Same footgun, same guard — see
        // open_store_for_rekey.
        Command::Rekey(_) => open_store_for_rekey(path),
        // CLI-READ-UNMIGRATED-LANE-SCHEMA-01: `import` keeps its own
        // preflight (`require_migrated_store` / `require_import_roles_resolvable`
        // in kasirpkg.rs), which names the `init-db` remedy, and `--dry-run`
        // reads the PACKAGE, not the target schema (README: "dry-run stays
        // available on an unmigrated file"). So import takes the path guard
        // only, not the read-lane schema check.
        Command::Import { .. } => open_existing_path(path, lane_name(command)),
        other => open_store_existing(path, lane_name(other)),
    }
}

/// Validate and normalize the `--limit`/`--offset` pair shared by the list lanes.
///
/// `limit = -1` means "every row" (SQLite's own spelling). An explicit limit
/// outside `1..=1000` or a negative offset is a validation error (exit 4), not
/// a silent clamp.
pub(crate) fn page_bounds(
    limit: Option<i64>,
    offset: Option<i64>,
) -> std::result::Result<(i64, i64), CliError> {
    let offset = offset.unwrap_or(0);
    if offset < 0 {
        return Err(CliError::Validation {
            field: "offset",
            message: format!("--offset must be >= 0; got {offset}"),
        });
    }
    match limit {
        None => Ok((-1, offset)),
        Some(limit) if (1..=1000).contains(&limit) => Ok((limit, offset)),
        Some(limit) => Err(CliError::Validation {
            field: "limit",
            message: format!("--limit must be in 1..=1000; got {limit}"),
        }),
    }
}

/// Parse CLI arguments and dispatch to the matching subcommand.
pub fn run() -> std::result::Result<(), CliError> {
    // Parse with `try_parse_from` rather than `parse`: clap's own error path
    // prints human text and exits, which would leave `--format json` consumers
    // without the single JSON error document every other failure emits. Help
    // and version keep clap's rendering on stdout and exit 0.
    let argv: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let wants_json = argv.iter().enumerate().any(|(index, arg)| {
        arg == "--format=json"
            || (arg == "--format" && argv.get(index + 1).is_some_and(|v| v == "json"))
    });
    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(error) => {
            use clap::error::ErrorKind;
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) {
                let _ = error.print();
                return Ok(());
            }
            // The parsed `Cli` never existed, so record the output mode from
            // argv: `report` must know a JSON consumer is waiting.
            if wants_json {
                crate::output::set(crate::output::OutputFormat::Json, false);
            }
            let message = error.to_string().trim_end().to_string();
            return Err(CliError::Usage(message));
        }
    };
    crate::output::set(cli.format, cli.quiet);

    // No subcommand means "show usage". Do it BEFORE opening anything: the
    // old order opened the database first, so a bare `kasir` created
    // var/kasir.db just to print help.
    let Some(command) = cli.command else {
        let mut cmd = Cli::command();
        cmd.print_help().context("printing help")?;
        println!();
        return Ok(());
    };

    // Renderers never open a database: completions and the man page must
    // work on a machine that has never run the store.
    match &command {
        Command::Completions { shell } => {
            return completions::run_completions(shell).map_err(CliError::classify);
        }
        Command::Man => return completions::run_man().map_err(CliError::classify),
        _ => {}
    }

    // `migrate --check` must not create the file it inspects, so it runs
    // before any lane opens (and therefore before `open_db` could create it).
    if let Command::Migrate(args) = &command
        && args.check
    {
        return crate::commands::db::run_migrate_check(&cli.db).map_err(CliError::classify);
    }

    // Each lane opens through the helper that applies its path guard, WAL
    // pragma and all. See open_for_command.
    // `?` here would run `From<anyhow::Error> for CliError`, which maps to
    // Runtime and erases a typed refusal raised by the pre-open guards (for
    // example an unknown `init-db --preset`, exit 4). Classify the chain
    // instead, the same way handler errors are classified below.
    let mut conn = open_for_command(&command, &cli.db).map_err(CliError::classify)?;

    let result: Result<()> = match command {
        Command::Migrate(_) => run_migrate(conn),
        Command::Db(args) => crate::commands::db_health::run_db(&conn, &args),
        Command::InitDb(args) => run_init_db(&mut conn, &args),
        Command::Product(args) => run_product(&conn, args),
        Command::Backup { output, verify } => run_backup(&conn, &output, verify),
        Command::ExportCsv {
            kind,
            from,
            to,
            output,
        } => backup::run_export_window(
            &conn,
            &kind,
            from.as_deref(),
            to.as_deref(),
            output.as_deref(),
        ),
        Command::Category(args) => run_category(&conn, args),
        Command::Inventory(args) => run_inventory(&conn, args),
        Command::Sale(args) => run_sale(&conn, args),
        Command::Customer(args) => run_customer(&conn, args),
        Command::User(args) => run_user(&conn, args),
        Command::Settings(args) => {
            settings::run_settings(&kasirmu_core::db::Store::new(&conn), args)
        }
        Command::Audit(args) => audit::run_audit(&kasirmu_core::db::Store::new(&conn), args),
        Command::Restore { input } => run_restore(conn, &input).map(|_| ()),
        Command::Export {
            output,
            types,
            password,
        } => run_export_kasirpkg(&conn, &output, &types, &password),
        Command::Import {
            input,
            password,
            dry_run,
            allow_owner_import,
        } => run_import_kasirpkg_with_owner_flag(
            &conn,
            &input,
            &password,
            dry_run,
            allow_owner_import,
        )
        .map(|_| ()),
        Command::SeedDemo(args) => run_seed_demo(&conn, &args),
        Command::CredentialDeltas(args) => run_credential_deltas(&conn, &args),
        Command::StockVariance(args) => run_stock_variance(&conn, &args),
        Command::Rekey(args) => run_rekey(&conn, &args),
        Command::Report(args) => report::run_report(&conn, &args),
        // Handled before any store is opened, above.
        Command::Completions { .. } | Command::Man => {
            unreachable!("completions and man render without a database")
        }
    };
    result.map_err(CliError::classify)
}

#[cfg(test)]
mod tests;
