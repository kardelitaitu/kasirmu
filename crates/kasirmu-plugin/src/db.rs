/*
last audited 25-07-26 by RSA-Agent (kasirmu-plugin slice B: db.rs deep read; PLG-11 FIXED 25-07-26)
crate: kasirmu-plugin | status: SAFE | lint: CLEAN
findings: PLG-11 FIXED — validate_sql now fail-closes on any quote/bracket character outside a single-quoted string literal (ensure_no_quoted_identifiers lexical scan), so the SQLite-legal quoting dialects ("sales", `sales`, [sales]) can no longer bypass the bare-identifier namespace regexes; unterminated string literals are also rejected; 7 new tests cover the bypass shapes and the string-literal escape case (all 180+2 kasirmu-plugin tests pass). Prior verified positives: PLG-01/02/06/08 hardening intact; exec/query/execute all funnel through validate_sql
next: consider sqlite3_set_authorizer as the long-term replacement for the regex layer | perf: scan is O(n) over ASCII bytes
*/
//! Isolated database namespace for plugins.
//!
//! Every SQL statement executed by a plugin is validated to ensure all
//! table references use the `plugin_<id_len>_<plugin_id>_` prefix (see
//! [`PluginDb::new`] for why the length is part of the encoding). This
//! prevents plugins from accidentally or maliciously modifying core tables (e.g.
//! `sales`, `users`, `products`).
//!
//! # Example
//!
//! ```no_run
//! # use kasirmu_plugin::db::PluginDb;
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let conn = rusqlite::Connection::open_in_memory()?;
//! let db = PluginDb::new(conn, "my-plugin");
//! db.exec("CREATE TABLE plugin_9_my_plugin_items (id INTEGER PRIMARY KEY)")?;
//! db.exec("INSERT INTO plugin_9_my_plugin_items VALUES (1)")?;
//! let result = db.query("SELECT * FROM plugin_9_my_plugin_items")?;
//! # Ok(())
//! # }

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use regex::Regex;
use rusqlite::Connection;
use rusqlite::limits::Limit;

use crate::PluginError;

// ── Row ceiling for plugin queries (O-M48) ────────────────────────────────

/// Maximum number of rows a single plugin `query` may return.
///
/// # Why there is a cap at all
///
/// `PluginDb::query` materialises the whole result set into a `Vec<Value>`
/// and then serialises it to a `String`, so peak memory for one call is
/// roughly TWICE the encoded result — the value tree plus the JSON text that
/// is handed back to the plugin. Every other plugin budget in this workspace
/// is a hard number: the Lua VM the plugins run in is capped at 10 MiB
/// (`kasirmu_lua::MEMORY_LIMIT`), a plugin script file at 1 MiB
/// (`loader::MAX_SCRIPT_FILE_SIZE`), and a package entry at 16 MiB
/// (`package::MAX_ENTRY_UNCOMPRESSED_SIZE`). Unbounded SQL was the one budget
/// with no number at all, so `SELECT * FROM plugin_x_events` over a busy
/// merchant's plugin table grew until the process died.
///
/// # Why 10 000
///
/// Tied to the Lua VM cap above, which is the budget the result competes
/// against: the JSON string returned here crosses into the plugin as a Lua
/// string, and a Lua string is allocated by the VM and counted against its
/// 10 MiB. A row of a realistic plugin table (a handful of INTEGER/TEXT
/// columns) encodes to a few hundred bytes, so 10 000 rows is a few MiB —
/// comfortably inside the 10 MiB VM budget, leaving the script's own tables
/// room, and far beyond any legitimate plugin hook (which runs inside a
/// checkout, not a report generator). Exceeding it is a query-shape bug in
/// the plugin, not a capacity limit a real UI would encounter.
///
/// # Why it ERRORS instead of truncating
///
/// This is a sandbox boundary, so it fails explicitly. Returning a silently
/// truncated prefix would hand a plugin wrong data it cannot detect — a
/// discount or tax hook computing over the first 10 000 rows and reporting a
/// total as if it were complete. The error names the ceiling and tells the
/// plugin author to add a `LIMIT`, which is a fix they can apply without
/// host involvement.
///
/// # Who sees this number
///
/// The value is `pub` so a plugin author (and `db_tests`) can address the
/// boundary itself rather than a copy of it. `validate_sql` does NOT reject a
/// plugin `LIMIT` larger than this: the cap is enforced while reading, so a
/// `LIMIT 999999` cannot reach the engine's result set, and rejecting it in
/// the validator would duplicate the check in a second place that could
/// disagree with this one.
pub const MAX_QUERY_ROWS: usize = 10_000;

/// Maximum encoded size, in bytes, of one plugin `query` result.
///
/// The row ceiling alone does not bound memory: a single row can carry a
/// multi-megabyte TEXT/BLOB cell (stored, or generated in the statement
/// itself, e.g. `zeroblob(...)`), and 10 000 such rows would grow the host
/// far past the 10 MiB Lua VM budget the row cap is sized against before
/// the result string ever crossed into the VM. This ceiling is therefore
/// charged on the ENCODED JSON size — escaped text, base64 blobs, keys and
/// punctuation included — cumulatively across every row and cell, and is
/// checked from the borrowed SQLite value BEFORE that cell is copied,
/// base64-expanded, or inserted into the result tree. Like the row cap it
/// errors ([`PluginError::PermissionDenied`]) instead of truncating, so a
/// hook never computes over a silently shortened result. 8 MiB leaves
/// headroom inside the VM budget for the script's own tables while staying
/// far beyond a legitimate hook result. Accounting counts every cell the
/// engine produces, including duplicate column names that later collapse
/// into one JSON key, so no statement shape can under-report its size.
pub const MAX_QUERY_RESULT_BYTES: usize = 8 * 1024 * 1024;

/// Maximum size, in bytes, of any single string/BLOB value (or table
/// row) a plugin statement may materialise, enforced by the engine via
/// `SQLITE_LIMIT_LENGTH` on the plugin connection.
///
/// The query ceilings above only fire while rows are read back, so
/// without this the write side was unbounded: `zeroblob(1000000000)`
/// is a 17-byte statement that stores a gigabyte, and repeated
/// doubling (`SET v = v || v`) fills the merchant disk from inside a
/// hook. The same hole existed on the read side one step earlier than
/// the byte ceiling: `SELECT zeroblob(...)` allocates the cell inside
/// SQLite before the borrowed-value charge can refuse it. Capping the
/// value itself at the query-result ceiling loses nothing legitimate —
/// a cell wider than [`MAX_QUERY_RESULT_BYTES`] could never be read
/// back whole through the byte-capped query door anyway. Exceeding it
/// refuses as [`PluginError::PermissionDenied`], storing nothing.
pub const MAX_VALUE_BYTES: usize = MAX_QUERY_RESULT_BYTES;

/// Maximum SQLite VM operations one plugin statement (or one
/// `execute` batch) may run before the engine aborts it, enforced via
/// the connection progress handler.
///
/// The row/byte ceilings fire only while rows are READ, so a statement
/// that never yields a row ran forever holding the connection lock:
/// an aggregate over an unbounded recursive CTE, or a recursive
/// `INSERT ... SELECT` filling the plugin table (and the disk) until
/// the process died. Ten million operations is far beyond a legitimate
/// hook statement — reading the full 10 000-row query ceiling costs
/// well under a million, and a 100 000-row recursive aggregate about
/// two million — while bounding a runaway statement to a fraction of
/// a second and, for a write, to an atomic abort that stores nothing.
/// Exceeding it refuses as [`PluginError::PermissionDenied`].
pub const MAX_STATEMENT_VM_OPS: u64 = 10_000_000;

/// Maximum columns one plugin statement may name — in a result set,
/// a table definition, or a value row — enforced by the engine via
/// `SQLITE_LIMIT_COLUMN` on the plugin connection.
///
/// The query ceilings above charge encoded bytes per cell, but they
/// fire while rows are read: `query` first materialises a name, an
/// escaped-length entry and a one-entry map per column, so statement
/// width is its own allocation axis, before any charge can refuse
/// it. Width was bounded only by inheritance — the engine's
/// compile-time column maximum happens to be 2000 in the bundled
/// build, and a host connection configured wider (or a future build
/// with a higher maximum) would silently widen every plugin's
/// budget with it, the same inheritance [`MAX_VALUE_BYTES`] refuses
/// for value length. 2000 is that stock maximum, so no statement a
/// default connection accepts today changes; exceeding it refuses
/// as [`PluginError::PermissionDenied`], like every other budget
/// here, instead of surfacing as an internal engine error.
pub const MAX_STATEMENT_COLUMNS: usize = 2000;

/// Maximum parenthesis nesting depth one plugin statement may carry.
/// The comma-join scan recurses per parenthesised table operand, so
/// nesting depth is host call-stack depth: a 40 KiB statement nested
/// 20 000 deep overflowed the stack and aborted the process instead
/// of refusing. Exceeding it refuses as
/// [`PluginError::PermissionDenied`], like every other plugin budget.
pub const MAX_SQL_NESTING_DEPTH: usize = 512;

/// Maximum length, in bytes, of one plugin statement (or one
/// `execute` batch). Validation copies/tokenises the whole text
/// several times and regex-scans each copy, so uncapped text
/// multiplied host memory/CPU before any engine limit (a gigabyte
/// by default) could refuse it. 16 MiB is the largest deliverable
/// text -- script file 1 MiB, Lua VM 10 MiB, package entry (the
/// migration-batch producer) 16 MiB -- so nothing legitimate
/// changes; exceeding it refuses [`PluginError::PermissionDenied`]
/// before the first copy.
pub const MAX_SQL_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// Progress-handler granularity: the handler runs (and charges the
/// budget) once per this many VM operations.
const VM_OPS_PER_PROGRESS_TICK: i32 = 1_000;

/// A validated, namespace-isolated database handle for a single plugin.
///
/// Wraps a shared `rusqlite::Connection` behind `Arc<Mutex<>>` so that
/// multiple plugins can safely share the same underlying database file.
/// Every SQL statement is validated before execution to enforce the
/// `plugin_<id_len>_<plugin_id>_` table-name prefix.
#[derive(Debug, Clone)]
pub struct PluginDb {
    conn: Arc<Mutex<Connection>>,
    /// VM operations charged to the statement currently running,
    /// reset under the connection lock before every statement door.
    /// Shared by clones (which share the connection) and by the
    /// progress handler installed on that connection.
    vm_ops: Arc<AtomicU64>,
    /// Sanitised plugin identifier used as the table-name prefix.
    plugin_id: String,
    /// Pre-computed prefix: `plugin_<len>_<sanitised>_`
    prefix: String,
}

impl PluginDb {
    /// Create a new `PluginDb` for the given plugin.
    ///
    /// The `plugin_id` is sanitised (hyphens → underscores) before being
    /// used as the table-name prefix.
    ///
    /// The prefix is `plugin_<len>_<sanitised>_`, length-prefixed so
    /// namespaces are disjoint for every pair of ids. A plain
    /// `plugin_<sanitised>_` is not: ids are kebab-case, so `shop`
    /// beside `shop-pro` gave prefixes `plugin_shop_` and
    /// `plugin_shop_pro_`, and the first is a prefix of every table
    /// the second plugin owns — `shop` could read, write, and drop
    /// `shop-pro`'s tables while naming only tables that pass its
    /// own check. With the length first, a table carrying one
    /// plugin's prefix cannot carry another's: equal lengths force
    /// the id segment to match exactly, and unequal lengths differ
    /// at the digit/underscore boundary. Tables created under the
    /// old unlengthened prefix are therefore no longer reachable
    /// through this handle and must be renamed to the new prefix.
    pub fn new(mut conn: Connection, plugin_id: &str) -> Self {
        let sanitised = plugin_id.replace('-', "_");
        let prefix = format!("plugin_{}_{sanitised}_", sanitised.len());
        // Bound the engine itself, not just the doors (see
        // MAX_VALUE_BYTES / MAX_STATEMENT_COLUMNS /
        // MAX_STATEMENT_VM_OPS). The connection is owned by this
        // handle — clones share it through the Arc and the host keeps
        // no second handle — so connection-level limits cannot leak
        // into host work. Each limit is only ever lowered: a host
        // that already set a tighter bound keeps it. The installs are
        // best-effort hardening on an open connection (the
        // recovery.rs idiom); the tests prove they take effect on a
        // plain connection.
        if conn
            .limit(Limit::SQLITE_LIMIT_LENGTH)
            .is_ok_and(|current| current > MAX_VALUE_BYTES as i32)
        {
            let _ = conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_VALUE_BYTES as i32);
        }
        if conn
            .limit(Limit::SQLITE_LIMIT_COLUMN)
            .is_ok_and(|current| current > MAX_STATEMENT_COLUMNS as i32)
        {
            let _ = conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, MAX_STATEMENT_COLUMNS as i32);
        }
        let vm_ops = Arc::new(AtomicU64::new(0));
        let charged = Arc::clone(&vm_ops);
        let _ = conn.progress_handler(
            VM_OPS_PER_PROGRESS_TICK,
            Some(move || {
                charged.fetch_add(VM_OPS_PER_PROGRESS_TICK as u64, Ordering::Relaxed)
                    >= MAX_STATEMENT_VM_OPS
            }),
        );
        Self {
            conn: Arc::new(Mutex::new(conn)),
            vm_ops,
            plugin_id: sanitised,
            prefix,
        }
    }

    /// Reset the VM-operation budget. Callers hold the connection
    /// lock, so no clone can be mid-statement while this runs.
    fn reset_vm_budget(&self) {
        self.vm_ops.store(0, Ordering::Relaxed);
    }

    /// Map an engine error to the plugin-facing error: the budget
    /// refusals (value too wide, statement too wide, statement
    /// aborted over its VM budget) and a second statement at a
    /// single-statement door are permission errors the plugin
    /// author can fix, everything else stays internal with its
    /// context.
    fn statement_error(&self, context: &str, e: rusqlite::Error) -> PluginError {
        // A second statement handed to a single-statement door
        // (`exec`/`query`; `execute` is the batch door) is an
        // author error the plugin can fix by splitting the call,
        // like the budget refusals below -- not an internal host
        // failure. The engine refuses it before anything runs, so
        // no partial write hides behind the refusal either.
        if matches!(e, rusqlite::Error::MultipleStatement) {
            return PluginError::PermissionDenied(
                "multiple SQL statements in one call — this door runs a single                  statement; split it into separate calls"
                    .into(),
            );
        }
        if let rusqlite::Error::SqliteFailure(inner, message) = &e {
            // The column budget has no distinct error code — the
            // engine reports it as a generic failure whose message
            // names the width ("too many columns in result set",
            // "too many columns on <table>") — so the message is the
            // classification, pinned by the column-cap test at both
            // the query and DDL doors.
            if message
                .as_deref()
                .is_some_and(|m| m.contains("too many columns"))
            {
                return PluginError::PermissionDenied(format!(
                    "statement exceeds {MAX_STATEMENT_COLUMNS} columns — plugin statements are capped at {MAX_STATEMENT_COLUMNS} columns; select or define fewer columns"
                ));
            }
            match inner.code {
                rusqlite::ErrorCode::TooBig => {
                    return PluginError::PermissionDenied(format!(
                        "value exceeds {MAX_VALUE_BYTES} bytes — plugin values are capped at {MAX_VALUE_BYTES} bytes; store smaller values or split them across rows"
                    ));
                }
                rusqlite::ErrorCode::OperationInterrupted
                    if self.vm_ops.load(Ordering::Relaxed) >= MAX_STATEMENT_VM_OPS =>
                {
                    return PluginError::PermissionDenied(format!(
                        "statement exceeded {MAX_STATEMENT_VM_OPS} VM operations — plugin statements are budgeted; narrow the statement, add a LIMIT, or page through the data"
                    ));
                }
                _ => {}
            }
        }
        PluginError::Internal(format!("{context}: {e}"))
    }

    /// The sanitised plugin identifier used as the namespace prefix.
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    /// The required prefix for all table references:
    /// `plugin_<id_len>_<id>_` (see [`PluginDb::new`]).
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Execute a non-query SQL statement (e.g. `CREATE TABLE`, `INSERT`, `UPDATE`, `DELETE`).
    ///
    /// Returns the number of rows modified/affected.
    pub fn exec(&self, sql: &str) -> Result<usize, PluginError> {
        validate_sql(sql, &self.prefix)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| PluginError::Internal(format!("database lock poisoned: {e}")))?;
        self.reset_vm_budget();
        let count = conn
            .execute(sql, [])
            .map_err(|e| self.statement_error("database error", e))?;
        Ok(count)
    }

    /// Execute a query and return results as a JSON array string.
    ///
    /// Each row is represented as a JSON object `{ "col": value, ... }`.
    /// Returns `"[]"` if the query produces no rows.
    ///
    /// At most [`MAX_QUERY_ROWS`] rows are returned. A query that would produce
    /// more fails with [`PluginError::PermissionDenied`] rather than returning a
    /// truncated prefix — see that constant for why the cap exists and why it
    /// errors instead of truncating.
    /// The encoded result is likewise capped at
    /// [`MAX_QUERY_RESULT_BYTES`], charged cumulatively while reading.
    ///
    /// The row ceiling is enforced by COUNTING rows as they are read, never by
    /// rewriting the plugin's SQL. A rewrite would have to append to a
    /// statement that may already end in `;`, carry its own `LIMIT`, or end in
    /// a comment, and would have to stay compatible with `validate_sql`'s
    /// refusal of quoted identifiers (PLG-11). Counting cannot be defeated by
    /// any statement shape.
    ///
    /// Column names are resolved once per query and shared by every row
    /// (O-M48), so the per-cell cost of a wide result is the SQLite value read
    /// plus its JSON conversion — not an extra `String` allocation.
    pub fn query(&self, sql: &str) -> Result<String, PluginError> {
        validate_sql(sql, &self.prefix)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| PluginError::Internal(format!("database lock poisoned: {e}")))?;

        self.reset_vm_budget();
        let mut stmt = conn
            .prepare(sql)
            .map_err(|e| self.statement_error("query prepare error", e))?;

        // O-M48: the column names are resolved ONCE per query, not once per
        // cell. The old code collected them up front and then `name.clone()`d
        // for every cell, so a 1 000 x 10 result paid 10 000 allocations for
        // at most 10 distinct names.
        //
        // The names cannot simply BE the map keys: `OwnedName` borrows from the
        // map that yields it, so a key cannot borrow from the `Vec` the map is
        // being built into. Instead each name is turned into an owning
        // `serde_json::Map` key exactly once, on the first row, into this
        // buffer; every later row clones from the buffer. That is one
        // allocation per distinct name per query instead of one per cell.
        let column_names: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
        let mut owned_keys: Vec<serde_json::Map<String, serde_json::Value>> = Vec::new();
        // Escaped key sizes are charged per row below; resolve them once
        // alongside the names instead of rescanning per cell.
        let key_encoded_lens: Vec<usize> = column_names
            .iter()
            .map(|name| json_escaped_len(name.as_bytes()) + 2)
            .collect();

        let mut rows: Vec<serde_json::Value> = Vec::with_capacity(MAX_QUERY_ROWS.min(256));

        {
            let mut row_iter = stmt
                .query([])
                .map_err(|e| self.statement_error("query error", e))?;
            let mut seen: usize = 0;
            // Encoded JSON bytes charged so far, starting with `[]`.
            let mut result_bytes: usize = 2;
            while let Some(row) = row_iter
                .next()
                .map_err(|e| self.statement_error("row read error", e))?
            {
                if seen == MAX_QUERY_ROWS {
                    return Err(PluginError::PermissionDenied(format!(
                        "query returned more than {MAX_QUERY_ROWS} rows — \
                         plugin queries are capped at {MAX_QUERY_ROWS} rows; \
                         add a LIMIT to your query (e.g. ... LIMIT {MAX_QUERY_ROWS}), \
                         narrow the WHERE clause, or page through the data"
                    )));
                }
                seen += 1;
                // `{}` plus the comma separating this row from the last.
                result_bytes = result_bytes.saturating_add(2 + usize::from(seen > 1));

                if owned_keys.is_empty() {
                    // First row: build every owning key once.
                    for name in &column_names {
                        let mut probe = serde_json::Map::new();
                        probe.insert(name.clone(), serde_json::Value::Null);
                        owned_keys.push(probe);
                    }
                }

                let mut obj = serde_json::Map::new();
                for (i, key_buf) in owned_keys.iter().enumerate() {
                    // Charge this cell's encoded size from the BORROWED
                    // value and refuse before copying/base64-expanding it
                    // into the result tree (see MAX_QUERY_RESULT_BYTES).
                    let borrowed = row
                        .get_ref(i)
                        .map_err(|e| PluginError::Internal(format!("row read error: {e}")))?;
                    let cell_bytes = usize::from(i > 0)
                        .saturating_add(key_encoded_lens[i])
                        .saturating_add(1)
                        .saturating_add(encoded_value_len(borrowed));
                    result_bytes = result_bytes.saturating_add(cell_bytes);
                    if result_bytes > MAX_QUERY_RESULT_BYTES {
                        return Err(PluginError::PermissionDenied(format!(
                            "query result exceeds {MAX_QUERY_RESULT_BYTES} encoded bytes \
                             — plugin query results are capped at \
                             {MAX_QUERY_RESULT_BYTES} bytes; select fewer or narrower \
                             columns, add a LIMIT, or page through the data"
                        )));
                    }
                    let val: rusqlite::types::Value = row
                        .get::<_, rusqlite::types::Value>(i)
                        .map_err(|e| PluginError::Internal(format!("row read error: {e}")))?;
                    // A one-entry map is the only way to obtain an OWNING
                    // `String` key from the buffer; this clone is the intended
                    // once-per-name-per-query source of that ownership.
                    // INVARIANT: key_buf is populated above with probe.insert(name.clone(), Value::Null) and holds exactly one entry.
                    let (key, _) = key_buf.iter().next().expect("key buffer holds one entry");
                    obj.insert(key.clone(), sqlite_value_to_json(val));
                }
                rows.push(serde_json::Value::Object(obj));
            }
        }

        serde_json::to_string(&rows)
            .map_err(|e| PluginError::Internal(format!("JSON serialisation error: {e}")))
    }

    /// Execute a non-query SQL statement with no return value.
    ///
    /// Equivalent to `exec` but discards the row count. Useful for `CREATE TABLE`
    /// and similar DDL statements.
    pub fn execute(&self, sql: &str) -> Result<(), PluginError> {
        validate_sql(sql, &self.prefix)?;
        let conn = self
            .conn
            .lock()
            .map_err(|e| PluginError::Internal(format!("database lock poisoned: {e}")))?;
        self.reset_vm_budget();
        conn.execute_batch(sql)
            .map_err(|e| self.statement_error("database error", e))
    }
}

// ── SQL Validator ─────────────────────────────────────────────────────────

/// List of SQL keywords that are blocked entirely for plugin use.
const BLOCKED_KEYWORDS: &[&str] = &[
    "ATTACH",
    "DETACH",
    "VACUUM",
    "REINDEX",
    "ANALYZE",
    "GRANT",
    "REVOKE",
    "ALTER SYSTEM",
    "ALTER DATABASE",
    "ALTER ROLE",
    "CREATE INDEX",
    "CREATE TRIGGER",
    "CREATE VIEW",
    "CREATE VIRTUAL TABLE",
];

/// SQL functions that reach outside the database, refused as calls.
///
/// `load_extension` loads native code, `readfile`/`writefile` read and
/// write arbitrary files, and `fts3_tokenizer` — where the engine was
/// built with `SQLITE_ENABLE_FTS3_TOKENIZER` — registers a tokenizer
/// module from a blob the engine interprets as a raw pointer (and
/// reads one back), so a crafted blob is an arbitrary-pointer
/// dereference inside the host process. None of them names a table,
/// so the prefix
/// scan below has nothing to refuse, and they are absent or disabled
/// on a default SQLite connection — which is the only reason passing
/// them was latent rather than live. [`PluginDb::new`] takes a
/// host-owned connection: a host that enabled extension loading, or
/// registered the file functions as several SQLite embeddings do,
/// would hand every plugin those doors with its SQL. The call itself
/// refuses, whatever the connection happens to provide.
const BLOCKED_FUNCTIONS: &[&str] = &["load_extension", "readfile", "writefile", "fts3_tokenizer"];

// ── Static SQL-validation regexes ──────────────────────────────────────
// The ten pattern literals below are compiled once into `static` `OnceLock`s
// at first use. Because they are compile-time constants, the only way
// `Regex::new` can fail is a programming error in the literal itself — so
// the shared `sql_regex()` helper documents that failure as an unreachable
// invariant rather than a recoverable runtime condition (RUST-07 policy).
// `sql_validation_regexes_compile` (test module) additionally compiles every
// literal under CI so a broken edit fails loudly in tests, never in prod.

/// SQLite bare-identifier shape for the extraction patterns below,
/// spelled out in each: an identifier may START with a non-ASCII
/// letter (`évil` is a legal table name) and continue with `$`.
/// ASCII-only classes extracted zero tables for such a name, so the
/// prefix loop had nothing to refuse and the statement reached a
/// table outside the plugin namespace. The lexical scans mirror the
/// same classes in `is_ident_start` / `ident_end`.
/// `FROM <table1>, <table2>, ...` — captures the full comma-separated list.
const FROM_PATTERN: &str = concat!(
    r"(?i)\bFROM\s+(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    r"(?:\s*,\s*",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")*)"
);
/// `JOIN <table>`.
const JOIN_PATTERN: &str = concat!(
    r"(?i)\bJOIN\s+(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);
/// `INTO <table>` (INSERT INTO).
const INTO_PATTERN: &str = concat!(
    r"(?i)\bINTO\s+(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);
/// `UPDATE [OR <conflict>] <table>` — the optional conflict clause
/// (OR IGNORE/REPLACE/ABORT/FAIL/ROLLBACK) is not the table name.
const UPDATE_PATTERN: &str = concat!(
    r"(?i)\bUPDATE\s+(?:OR\s+(?:ROLLBACK|ABORT|FAIL|IGNORE|REPLACE)\s+)?(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);
/// `TABLE <table>` (CREATE TABLE / DROP TABLE), skipping `IF [NOT] EXISTS`.
const TABLE_PATTERN: &str = concat!(
    r"(?i)\bTABLE\s+(?:IF\s+(?:NOT\s+)?EXISTS\s+)?(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);
/// `INSERT INTO <table>`.
const INSERT_INTO_PATTERN: &str = concat!(
    r"(?i)\bINSERT\s+INTO\s+(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);
/// `DELETE FROM <table>`.
const DELETE_FROM_PATTERN: &str = concat!(
    r"(?i)\bDELETE\s+FROM\s+(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);
/// `DROP TABLE <table>`, skipping `IF EXISTS`.
const DROP_TABLE_PATTERN: &str = concat!(
    r"(?i)\bDROP\s+TABLE\s+(?:IF\s+EXISTS\s+)?(",
    r"[A-Za-z_\u{80}-\u{10FFFF}][A-Za-z0-9_$\u{80}-\u{10FFFF}]*",
    ")"
);

/// Word-boundary template for a blocked keyword: `(?i)\b<escaped keyword>\b`.
///
/// The `{}` is replaced by `regex::escape(keyword)` at cache-build time, so the
/// resulting pattern is valid for any keyword text (including the multi-word
/// entries in `BLOCKED_KEYWORDS`). See `compile_keyword`.
const KEYWORD_PATTERN: &str = r"(?i)\b{}\b";

/// Compile a static SQL-validation regex, compiled once into a `OnceLock`.
///
/// # Invariant
///
/// The pattern is a compile-time constant in this module; `Regex::new` can
/// only fail if the literal is malformed, which `sql_validation_regexes_compile`
/// (in the test module) verifies at CI time. A failure here is therefore an
/// unreachable programming error, not a recoverable runtime condition — the
/// panic is the deliberate RUST-07 policy for impossible invariants.
fn sql_regex(pattern: &'static str) -> Regex {
    // SAFETY: compile-time constant literals; `sql_validation_regexes_compile` compiles every production literal at CI time.
    Regex::new(pattern).expect("static SQL-validation regex must compile")
}

/// Validate that a SQL statement only references tables with the required prefix.
///
/// Returns `Ok(())` if validation passes, or `Err(PluginError::PermissionDenined)`
/// with a descriptive message.
pub fn validate_sql(sql: &str, prefix: &str) -> Result<(), PluginError> {
    // Text budget first, before any copy (see MAX_SQL_TEXT_BYTES).
    operands::ensure_sql_text_within_budget(sql)?;
    // SQLite's tokenizer skips a U+FEFF byte-order mark between
    // tokens, so `\u{feff}ROLLBACK` and `SELECT \u{feff}readfile(..)`
    // execute as their BOM-free spellings. The lexical scans below
    // read the BOM's UTF-8 bytes as identifier characters and would
    // fuse it into the following word, hiding the verb, function or
    // keyword from every scan. Read it as the whitespace the engine
    // treats it as, in the validation copy only — execution still
    // receives the original statement, and a BOM inside a string
    // literal is blanked as data below either way.
    let sql = &sql.replace('\u{feff}', " ");
    // Normalise BEFORE keyword checks: SQLite accepts any whitespace run
    // or a comment between the words of a multi-word keyword, so
    // double-space, comment and newline forms must
    // all read as the blocked forms. A trigger ON a core table would
    // otherwise exfiltrate NEW.* rows into a prefixed table without ever
    // naming the core table after FROM/JOIN/INTO.
    let stripped = strip_sql_comments(sql);
    // Literal content is data, not SQL: blank it (length-preserving)
    // before every keyword/DDL/extraction scan, or a plugin storing
    // the note 'PRAGMA' or 'FROM sales' in its own table is refused
    // for SQL it never wrote. The quoted-identifier and
    // transaction-control scans below still read `stripped`, whose
    // literals are intact for their own lexical rules.
    let blanked = blank_string_literals(&stripped);
    // Nesting budget (see MAX_SQL_NESTING_DEPTH), counted on the
    // blanked text so literal parentheses never count, and refused
    // before the recursive extraction scan can run.
    operands::ensure_sql_nesting_within_budget(&blanked)?;
    let sql_upper = blanked
        .to_uppercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    // 1. Check for blocked keywords
    for kw in BLOCKED_KEYWORDS {
        if contains_word(&sql_upper, kw) {
            return Err(PluginError::PermissionDenied(format!(
                "SQL statement uses blocked keyword '{kw}'"
            )));
        }
    }

    // 2. Check for PRAGMA statements
    if contains_word(&sql_upper, "PRAGMA") {
        return Err(PluginError::PermissionDenied(
            "PRAGMA statements are not allowed for plugins".into(),
        ));
    }

    // 3. Block ALTER TABLE (can rename/drop columns)
    if contains_word(&sql_upper, "ALTER") && contains_word(&sql_upper, "TABLE") {
        return Err(PluginError::PermissionDenied(
            "ALTER TABLE is not allowed for plugins".into(),
        ));
    }

    // 3b. DDL allowlist: CREATE/DROP only for TABLE (prefix-checked by
    // extraction below). DROP INDEX/VIEW/TRIGGER name no table, so the
    // prefix loop could never see them: a plugin could drop core
    // indexes, views and triggers outright. Token scan over the
    // normalised text, so whitespace/comment games cannot split a verb
    // from its object.
    let tokens: Vec<&str> = sql_upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .collect();
    for (i, tok) in tokens.iter().enumerate() {
        if *tok == "CREATE" || *tok == "DROP" {
            let mut j = i + 1;
            if tokens
                .get(j)
                .is_some_and(|t| *t == "TEMP" || *t == "TEMPORARY")
            {
                j += 1;
            }
            if tokens.get(j) != Some(&"TABLE") {
                return Err(PluginError::PermissionDenied(format!(
                    "{tok} is only allowed for plugin tables"
                )));
            }
        }
    }

    // 3c. Transaction control names no table, so the prefix scan below
    // can never see it, but it operates on the host-owned connection:
    // COMMIT/ROLLBACK publish or discard host work, and a bare BEGIN
    // leaves later host writes inside the plugin's transaction.
    ensure_no_transaction_control(&stripped)?;

    // 3d. Host-reaching function calls name no table either (see
    // BLOCKED_FUNCTIONS). Scanned on the blanked text, so the same
    // words inside a string literal stay data, and comments are
    // already stripped, so `readfile/**/('...')` reads as the call it
    // is.
    ensure_no_blocked_function_calls(&blanked)?;

    // 4. Fail-closed: reject quoted identifiers (PLG-11) — on the
    // comment-stripped text, never the raw statement. A single quote inside
    // a comment is comment text, but scanning raw SQL read it as a string
    // opener: `-- '` plus a closing comment quote put `"sales"` "inside a
    // string", extraction saw no table, and the core schema was reached.
    // The same raw scan false-rejected legitimate SQL whose comments merely
    // contained quote characters. `strip_sql_comments` leaves string
    // literals intact, so values keep their PLG-11 invisibility.
    ensure_no_quoted_identifiers(&stripped)?;

    // 5. Extract table references from that same stripped text (PLG-A).
    //
    // The extraction regexes anchor each table name to its keyword with
    // whitespace, and a comment is legal SQLite between the two:
    // `DELETE FROM/**/sales` extracted ZERO tables, so the prefix loop below
    // had nothing to reject and the statement reached the core schema.
    // Removing comments first — rather than teaching every regex the
    // comment grammar — keeps one place that knows what a comment is.
    let table_names = extract_table_references(&blanked);
    for tbl in &table_names {
        // SQLite identifiers are case-insensitive, so the prefix
        // anchors case-insensitively too: PLUGIN_TEST_ITEMS is the
        // plugin's own table, while SALES stays core in any case.
        // `get` fails closed when the prefix length would split a
        // multi-byte character in a foreign name.
        let has_prefix = tbl
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix));
        if !has_prefix {
            return Err(PluginError::PermissionDenied(format!(
                "table '{tbl}' does not have required prefix '{prefix}'"
            )));
        }
    }

    Ok(())
}

/// Reject SQLite-legal quoted identifiers (fail-closed lexical scan).
///
/// The namespace regexes extract BARE identifiers only. SQLite also accepts
/// `"name"`, `` `name` ``, and `[name]` as quoted identifiers, which would
/// bypass extraction entirely — `DELETE FROM "sales"` yields zero captured
/// tables and would reach the core schema (PLG-11). Rather than teaching
/// every regex the three quoting dialects, this scan fail-closes: any
/// quote/bracket character appearing OUTSIDE a single-quoted string literal
/// rejects the statement. Plugin SQL only needs bare identifiers — the host
/// creates the prefixed tables — and values legitimately containing these
/// characters are invisible inside `'...'` literals (with `''` doubling as
/// the escape). The scan walks ASCII bytes: UTF-8 continuation/lead bytes
/// never collide with ASCII code points, so multibyte values cannot spoof
/// the toggles.
pub fn ensure_no_quoted_identifiers(sql: &str) -> Result<(), PluginError> {
    let bytes = sql.as_bytes();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                // `''` inside a string is an escaped quote, not the terminator.
                if in_string && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_string = !in_string;
            }
            b'"' | b'`' | b'[' | b']' if !in_string => {
                return Err(PluginError::PermissionDenied(
                    "quoted identifiers are not allowed in plugin SQL (use bare names, e.g. sales_orders instead of \"sales_orders\")"
                        .into(),
                ));
            }
            _ => {}
        }
        i += 1;
    }
    // An unterminated string literal is malformed SQL; reject it fail-closed
    // rather than guessing whether quote characters inside it were values.
    if in_string {
        return Err(PluginError::PermissionDenied(
            "unterminated string literal in plugin SQL".into(),
        ));
    }
    Ok(())
}

/// Replace every byte inside a single-quoted string literal with a
/// space, keeping the delimiting quotes and the exact byte length,
/// so offsets in the blanked text still align with the original.
/// `''` inside a literal is an escaped quote and does not end it;
/// an unterminated literal blanks to the end of the text (the
/// quoted-identifier scan rejects it separately, fail-closed).
fn blank_string_literals(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            let end = skip_string_literal(bytes, i);
            // Blank the interior; keep both delimiting quotes when the
            // literal terminated (end - 1 is the closing quote).
            let interior_end = if end > i + 1 && bytes[end - 1] == b'\'' {
                end - 1
            } else {
                end
            };
            for slot in &mut out[i + 1..interior_end] {
                *slot = b' ';
            }
            i = end;
        } else {
            i += 1;
        }
    }
    // Only ASCII bytes were replaced with ASCII spaces, so the
    // result is still valid UTF-8 wherever the input was.
    String::from_utf8(out).expect("blanking ASCII bytes preserves UTF-8")
}

/// Reject statement-initial transaction-control verbs (BEGIN, COMMIT,
/// END, ROLLBACK, SAVEPOINT, RELEASE) in any statement of the batch.
///
/// Only the first identifier of each `;`-separated statement counts:
/// the same words are legitimate column names (`SELECT commit FROM
/// ...`), expression syntax (`CASE ... END`), and literal text, so a
/// word-boundary blocklist would false-reject all three. String
/// literals are skipped lexically, so a `;` or verb inside a value
/// neither starts a statement nor names one. Comments are already
/// stripped by the caller, so a verb behind a comment is still the
/// first identifier of its statement.
fn ensure_no_transaction_control(sql: &str) -> Result<(), PluginError> {
    let bytes = sql.as_bytes();
    let mut i = 0;
    let mut at_statement_start = true;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                i = skip_string_literal(bytes, i);
                at_statement_start = false;
            }
            b';' => {
                at_statement_start = true;
                i += 1;
            }
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                if at_statement_start {
                    let verb = &sql[i..end];
                    if ["BEGIN", "COMMIT", "END", "ROLLBACK", "SAVEPOINT", "RELEASE"]
                        .iter()
                        .any(|kw| verb.eq_ignore_ascii_case(kw))
                    {
                        return Err(PluginError::PermissionDenied(format!(
                            "transaction control ({}) is not allowed for plugins",
                            verb.to_uppercase()
                        )));
                    }
                }
                at_statement_start = false;
                i = end;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

/// Reject a call to any [`BLOCKED_FUNCTIONS`] function.
///
/// Only the call shape refuses — the name as a whole identifier
/// immediately (modulo whitespace, which is all a stripped comment
/// leaves behind) followed by `(`. The same words as column names,
/// aliases or longer identifiers (`readfile2`, `xload_extension`)
/// are legitimate plugin SQL, and string-literal content never
/// reaches this scan: the caller passes the blanked text, whose
/// literal interiors are spaces.
fn ensure_no_blocked_function_calls(sql: &str) -> Result<(), PluginError> {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                let word = &sql[i..end];
                if let Some(blocked) = BLOCKED_FUNCTIONS
                    .iter()
                    .find(|name| word.eq_ignore_ascii_case(name))
                {
                    let paren = skip_ws(bytes, end);
                    if paren < bytes.len() && bytes[paren] == b'(' {
                        return Err(PluginError::PermissionDenied(format!(
                            "SQL function '{blocked}' is not allowed for plugins"
                        )));
                    }
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

/// The word-boundary regexes `validate_sql` tests every statement against.
///
/// Before O-M47 each of these was built per call: `contains_word` ran `format!`
/// and `Regex::new` on every invocation, and `validate_sql` invokes it once per
/// `BLOCKED_KEYWORDS` entry plus PRAGMA plus the two ALTER/TABLE checks — about
/// sixteen compilations per plugin `exec`/`query`. The keyword set is fixed at
/// compile time, so caching it removes that cost without changing which
/// statements are rejected: the patterns, and therefore the matches, are
/// exactly the ones the old code built inline.
///
/// The cache also holds ALTER, TABLE and PRAGMA even though they are not in
/// `BLOCKED_KEYWORDS` — `validate_sql` tests those separately, with their own
/// error messages, and they carried the same compile-per-call cost.
struct KeywordRegexes {
    /// One regex per `BLOCKED_KEYWORDS` entry, in the same order.
    blocked: Vec<(&'static str, Regex)>,
    /// `PRAGMA` — blocked on its own, ahead of the table-reference scan.
    pragma: Regex,
    /// `ALTER`, which together with [`Self::table`] rejects ALTER TABLE.
    alter: Regex,
    /// `TABLE`, which together with [`Self::alter`] rejects ALTER TABLE.
    table: Regex,
}

/// Build the [`KeywordRegexes`] cache.
///
/// Every keyword compiled here is a compile-time constant, and
/// `keyword_regexes_compile_and_match` (test module) compiles AND matches all of
/// them under CI, so the `expect` inside [`compile_keyword`] cannot fire for any
/// keyword that `validate_sql` actually uses.
fn build_keyword_regexes() -> KeywordRegexes {
    let blocked = BLOCKED_KEYWORDS
        .iter()
        .map(|kw| (*kw, compile_keyword(kw)))
        .collect::<Vec<_>>();
    KeywordRegexes {
        blocked,
        pragma: compile_keyword("PRAGMA"),
        alter: compile_keyword("ALTER"),
        table: compile_keyword("TABLE"),
    }
}

/// The keyword regex cache, built once on first use.
fn keyword_regexes() -> &'static KeywordRegexes {
    static KEYWORD_REGEXES: OnceLock<KeywordRegexes> = OnceLock::new();
    KEYWORD_REGEXES.get_or_init(build_keyword_regexes)
}

/// Compile the word-boundary pattern for a single keyword.
///
/// Unlike `sql_regex` above, the pattern is assembled at runtime from
/// [`KEYWORD_PATTERN`] and the keyword — but this is still not a fallible
/// operation, for the same reason `contains_word` documented before the regexes
/// were cached: `regex::escape` makes the result valid by construction.
fn compile_keyword(keyword: &str) -> Regex {
    // SAFETY: the keyword is `regex::escape`d, so the pattern is valid by
    // construction; `keyword_regexes_compile_and_match` compiles every keyword
    // in the set at CI time. `KEYWORD_PATTERN` is the only literal supplied.
    Regex::new(&KEYWORD_PATTERN.replace("{}", &regex::escape(keyword)))
        .expect("escaped keyword pattern must compile")
}

/// The regex for a `validate_sql` keyword, from the [`keyword_regexes`] cache.
///
/// `validate_sql` only ever passes `BLOCKED_KEYWORDS` entries or the literals
/// `"PRAGMA"`, `"ALTER"` and `"TABLE"`, so the search below always hits.
///
/// # Invariant
///
/// An unknown keyword panics rather than being compiled fresh or reported as
/// absent. A fresh compile would quietly restore the per-call cost this cache
/// exists to remove; reporting absent would be the fail-OPEN direction that
/// `contains_word`'s PLG-B note forbids on a security check. Panicking makes a
/// keyword added to `validate_sql` without being added to
/// [`build_keyword_regexes`] fail loudly in the first test that exercises it.
fn keyword_regex(keyword: &'static str) -> &'static Regex {
    let cached = keyword_regexes();
    let found = match keyword {
        "PRAGMA" => Some(&cached.pragma),
        "ALTER" => Some(&cached.alter),
        "TABLE" => Some(&cached.table),
        _ => cached
            .blocked
            .iter()
            .find(|(kw, _)| *kw == keyword)
            .map(|(_, re)| re),
    };
    found.unwrap_or_else(|| {
        let known = cached
            .blocked
            .iter()
            .map(|(kw, _)| *kw)
            .chain(["PRAGMA", "ALTER", "TABLE"])
            .collect::<Vec<_>>()
            .join(", ");
        panic!("keyword '{keyword}' has no cached regex (known: {known})")
    })
}

fn contains_word(text: &str, keyword: &'static str) -> bool {
    keyword_regex(keyword).is_match(text)
}

/// Remove SQL comments from `sql`, leaving string literals intact (PLG-A).
///
/// Handles `--` line comments and `/* ... */` block comments. A comment
/// character inside a single-quoted string literal is data, not a comment, so
/// the same in-string toggle the quoted-identifier scan uses guards this walk
/// (with `''` as the escape). Comments are replaced by a single space rather
/// than deleted, so `FROM/**/sales` becomes `FROM sales` and the keyword
/// stays separated from the identifier instead of fusing into one token.
///
/// An unterminated block comment consumes the remainder; the statement is then
/// validated as written and will almost certainly fail to extract the trailing
/// tables, which is the fail-closed direction.
fn strip_sql_comments(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            out.push(b as char);
            if b == b'\'' {
                // `''` inside a string is an escaped quote, not the terminator.
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => {
                in_string = true;
                out.push('\'');
                i += 1;
            }
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                // Line comment: skip to end of line (keep the newline).
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push(' ');
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                out.push(' ');
            }
            _ => {
                out.push(b as char);
                i += 1;
            }
        }
    }
    out
}

/// Extract table names referenced in a SQL statement.
///
/// Handles common SQL patterns:
/// - `FROM <table>`, `FROM <table> AS <alias>`
/// - `JOIN <table>`, `INNER JOIN <table>`, etc.
/// - `INTO <table>`
/// - `UPDATE <table>`
/// - `TABLE <table>` (for CREATE TABLE, DROP TABLE)
/// - Skips CTE (WITH ... AS (...)) names
fn extract_table_references(sql: &str) -> Vec<String> {
    let mut tables: Vec<String> = Vec::new();

    // Collect CTE names so we can exclude them
    let cte_scopes = extract_cte_scopes(sql);

    // Patterns that capture table names (case-insensitive via regex).
    // Each regex is compiled once into a static OnceLock.

    // Pattern 1: FROM <table1>, <table2>, ...
    static FROM_RE: OnceLock<Regex> = OnceLock::new();
    let from_re = FROM_RE.get_or_init(|| sql_regex(FROM_PATTERN));
    for cap in from_re.captures_iter(sql) {
        let list_start = cap.get(1).map_or(0, |m| m.start());
        let mut offset = 0;
        for part in cap[1].split(',') {
            let tbl = part.trim();
            let pos = list_start + offset + (part.len() - part.trim_start().len());
            offset += part.len() + 1;
            if !tbl.is_empty() && !is_cte_reference(&cte_scopes, tbl, pos) {
                tables.push(tbl.to_string());
            }
        }
    }

    // Pattern 2: JOIN <table>
    static JOIN_RE: OnceLock<Regex> = OnceLock::new();
    let join_re = JOIN_RE.get_or_init(|| sql_regex(JOIN_PATTERN));
    for cap in join_re.captures_iter(sql) {
        let tbl = &cap[1];
        let pos = cap.get(1).map_or(0, |m| m.start());
        if !is_cte_reference(&cte_scopes, tbl, pos) {
            tables.push(tbl.to_string());
        }
    }

    // Pattern 3: INTO <table> (INSERT INTO)
    static INTO_RE: OnceLock<Regex> = OnceLock::new();
    let into_re = INTO_RE.get_or_init(|| sql_regex(INTO_PATTERN));
    for cap in into_re.captures_iter(sql) {
        let tbl = cap[1].to_string();
        tables.push(tbl);
    }

    // Pattern 4: UPDATE <table>
    static UPDATE_RE: OnceLock<Regex> = OnceLock::new();
    let update_re = UPDATE_RE.get_or_init(|| sql_regex(UPDATE_PATTERN));
    for cap in update_re.captures_iter(sql) {
        let tbl = cap[1].to_string();
        // Two UPDATEs name no table. An UPSERT tail reads
        // `... ON CONFLICT (...) DO UPDATE SET a = ...`: the word after
        // UPDATE there is the SET keyword, and capturing it false-rejects
        // every upsert. A foreign-key action reads `ON UPDATE CASCADE`
        // (or SET NULL / NO ACTION / RESTRICT): the word after UPDATE is
        // the action, and capturing it false-rejects every such FK.
        // Only the DO-/ON-prefixed forms are skipped, so `UPDATE set SET ...`
        // still names its table; an absent whole match takes no skip.
        {
            let before = cap.get(0).map_or("", |m| sql[..m.start()].trim_end());
            let prev_word_start = before
                .char_indices()
                .rev()
                .find(|(_, c)| !c.is_ascii_alphanumeric() && *c != '_')
                .map_or(0, |(i, c)| i + c.len_utf8());
            let prev = &before[prev_word_start..];
            if prev.eq_ignore_ascii_case("ON")
                || (tbl.eq_ignore_ascii_case("SET") && prev.eq_ignore_ascii_case("DO"))
            {
                continue;
            }
        }
        tables.push(tbl);
    }

    // Pattern 5: TABLE <table> (CREATE TABLE, DROP TABLE)
    static TABLE_RE: OnceLock<Regex> = OnceLock::new();
    let table_re = TABLE_RE.get_or_init(|| sql_regex(TABLE_PATTERN));
    for cap in table_re.captures_iter(sql) {
        let tbl = cap[1].to_string();
        tables.push(tbl);
    }

    // Pattern 6: INSERT INTO <table>
    static INSERT_INTO_RE: OnceLock<Regex> = OnceLock::new();
    let insert_into_re = INSERT_INTO_RE.get_or_init(|| sql_regex(INSERT_INTO_PATTERN));
    for cap in insert_into_re.captures_iter(sql) {
        let tbl = cap[1].to_string();
        if !tables.contains(&tbl) {
            tables.push(tbl);
        }
    }

    // Pattern 7: DELETE FROM <table>
    static DELETE_FROM_RE: OnceLock<Regex> = OnceLock::new();
    let delete_from_re = DELETE_FROM_RE.get_or_init(|| sql_regex(DELETE_FROM_PATTERN));
    for cap in delete_from_re.captures_iter(sql) {
        let tbl = cap[1].to_string();
        tables.push(tbl);
    }

    // Pattern 8: DROP TABLE <table>
    static DROP_TABLE_RE: OnceLock<Regex> = OnceLock::new();
    let drop_table_re = DROP_TABLE_RE.get_or_init(|| sql_regex(DROP_TABLE_PATTERN));
    for cap in drop_table_re.captures_iter(sql) {
        let tbl = cap[1].to_string();
        tables.push(tbl);
    }

    // Pattern 9: comma-joined tables the regexes cannot see. FROM_PATTERN's
    // comma list ends at the first alias / INDEXED BY / subquery alias /
    // parenthesis, so `FROM plugin_test_items i, sales` named only the
    // first table and the foreign read passed. A lexical scan of each
    // FROM/JOIN clause names every depth-0 comma operand instead.
    extract_comma_joined_tables(sql, &cte_scopes, &mut tables);

    // Pattern 10: REFERENCES <table>. A foreign-key clause names its
    // parent outside every keyword position above, so
    // `CREATE TABLE plugin_test_items (sale_id INTEGER REFERENCES
    // sales(id))` named only the new table and bound the plugin
    // namespace to a core table unchecked.
    extract_references_tables(sql, &mut tables);

    // Pattern 11: schema-qualified INTO / UPDATE / TABLE targets.
    // The regexes above capture only the first identifier, so
    // `INSERT INTO plugin_test_main.sales ...` named only the
    // prefixed schema and the core table behind it passed the
    // prefix loop unchecked -- live the moment a host attaches a
    // database under a plugin-prefixed schema name. A lexical scan
    // of those three target positions names both parts, like the
    // FROM/JOIN and REFERENCES operands already do.
    extract_target_operands(sql, &mut tables);

    // Remove duplicates while preserving order
    let mut seen = std::collections::HashSet::new();
    tables.retain(|t| seen.insert(t.clone()));

    tables
}

#[path = "db_operands.rs"]
mod operands;
use operands::{extract_references_tables, extract_target_operands};

/// Name every table a FROM/JOIN clause comma-joins, including the ones
/// the extraction regexes miss.
///
/// FROM_PATTERN captures a bare comma list (`FROM a, b`), but an alias,
/// `INDEXED BY`, a subquery alias or parentheses between the first table
/// and the comma end that capture: `FROM plugin_test_items i, sales`
/// named only `plugin_test_items`, so the foreign table was never
/// prefix-checked and its rows reached the plugin. The same gap hid a
/// parenthesised table (`FROM (sales)`, `JOIN (sales) ON ...`), which
/// no keyword regex captures at all.
///
/// This scan walks each FROM/JOIN clause lexically instead. A depth-0
/// comma separates table operands; the scan stops at the first clause
/// that carries its own depth-0 commas without naming tables (WHERE,
/// GROUP BY, ORDER BY, HAVING, LIMIT, OFFSET, WINDOW, UNION, INTERSECT,
/// EXCEPT, RETURNING, and the UPSERT `ON CONFLICT` tail), at a statement
/// terminator, or at the closing paren of an enclosing subquery. Commas
/// inside parentheses (IN lists, function arguments, USING lists,
/// subqueries — whose own FROM clauses this scan visits separately) and
/// inside string literals never separate tables. A parenthesised
/// operand that is not a subquery is a parenthesised table or join
/// clause and is scanned recursively, so `(sales, plugin_test_items)`
/// names both. CTE names are skipped, as in the regex patterns.
fn extract_comma_joined_tables(sql: &str, cte_scopes: &[CteScope], tables: &mut Vec<String>) {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                let word = &sql[i..end];
                if word.eq_ignore_ascii_case("FROM") || word.eq_ignore_ascii_case("JOIN") {
                    scan_table_clause(sql, end, cte_scopes, tables);
                }
                i = end;
            }
            _ => i += 1,
        }
    }
}

/// Scan one FROM/JOIN clause from just after its keyword, naming the
/// first operand and every depth-0 comma operand that follows. Also
/// used recursively for a parenthesised table/join operand, where the
/// matching `)` ends the scan.
fn scan_table_clause(sql: &str, start: usize, cte_scopes: &[CteScope], tables: &mut Vec<String>) {
    let bytes = sql.as_bytes();
    let mut depth: i32 = 0;
    let mut expect_operand = true;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b'(' => {
                if depth == 0 && expect_operand && !paren_opens_subquery(sql, i) {
                    // Parenthesised table/join: its operands sit one
                    // level in, where this scan's depth rule would
                    // ignore their commas. Scan the group on its own.
                    scan_table_clause(sql, i + 1, cte_scopes, tables);
                }
                depth += 1;
                expect_operand = false;
                i += 1;
            }
            b')' => {
                if depth == 0 {
                    return;
                }
                depth -= 1;
                i += 1;
            }
            b';' if depth == 0 => return,
            b',' if depth == 0 => {
                expect_operand = true;
                i += 1;
            }
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                let word = &sql[i..end];
                if depth > 0 {
                    i = end;
                    continue;
                }
                if expect_operand {
                    i = push_table_operand(sql, i, end, cte_scopes, tables);
                    expect_operand = false;
                    continue;
                }
                if word.eq_ignore_ascii_case("JOIN") {
                    expect_operand = true;
                } else if is_from_clause_terminator(sql, i, end) {
                    return;
                }
                i = end;
            }
            _ => i += 1,
        }
    }
}

/// Record the table operand starting at `start` (identifier ending at
/// `end`), returning the index just past it. A schema-qualified operand
/// (`plugin_test_main.sales`) records BOTH names: the schema alone can
/// carry the plugin prefix while the table behind it does not, and
/// naming only the first identifier is the hole this scan closes.
fn push_table_operand(
    sql: &str,
    start: usize,
    end: usize,
    cte_scopes: &[CteScope],
    tables: &mut Vec<String>,
) -> usize {
    let bytes = sql.as_bytes();
    let name = &sql[start..end];
    let dot = skip_ws(bytes, end);
    if dot < bytes.len() && bytes[dot] == b'.' {
        let table_start = skip_ws(bytes, dot + 1);
        if table_start < bytes.len() && is_ident_start(bytes[table_start]) {
            let table_end = ident_end(bytes, table_start);
            tables.push(name.to_string());
            tables.push(sql[table_start..table_end].to_string());
            return table_end;
        }
    }
    if !is_cte_reference(cte_scopes, name, start) {
        tables.push(name.to_string());
    }
    end
}

/// Whether the parenthesised operand at `open` is a subquery (whose own
/// FROM clauses the outer scan visits) rather than a parenthesised
/// table or join clause. Looks through nested opening parens.
fn paren_opens_subquery(sql: &str, open: usize) -> bool {
    let bytes = sql.as_bytes();
    let mut i = open;
    loop {
        i = skip_ws(bytes, i + 1);
        if i < bytes.len() && bytes[i] == b'(' {
            continue;
        }
        break;
    }
    if i < bytes.len() && is_ident_start(bytes[i]) {
        let word = &sql[i..ident_end(bytes, i)];
        return word.eq_ignore_ascii_case("SELECT")
            || word.eq_ignore_ascii_case("WITH")
            || word.eq_ignore_ascii_case("VALUES");
    }
    false
}

/// Whether the word at `start..end` opens a clause whose own commas do
/// not name tables, ending the comma-joined scan. `GROUP`/`ORDER` only
/// terminate as `GROUP BY`/`ORDER BY`, and the UPSERT tail only as
/// `ON CONFLICT` (a JOIN ... ON condition must not terminate, or a
/// comma table after it is missed). A qualified column (`t.where`) is
/// not a clause word, and neither is a terminator word immediately
/// followed by a comma (`FROM plugin_test_items window, sales` — the
/// word there is an alias, since no such clause opens with a comma).
fn is_from_clause_terminator(sql: &str, start: usize, end: usize) -> bool {
    let bytes = sql.as_bytes();
    let qualified =
        sql[..start].trim_end().ends_with('.') || sql[end..].trim_start().starts_with('.');
    if qualified {
        return false;
    }
    let word = &sql[start..end];
    let next = skip_ws(bytes, end);
    if next < bytes.len() && bytes[next] == b',' {
        return false;
    }
    let next_word_is = |kw: &str| {
        next < bytes.len()
            && is_ident_start(bytes[next])
            && sql[next..ident_end(bytes, next)].eq_ignore_ascii_case(kw)
    };
    if word.eq_ignore_ascii_case("WHERE")
        || word.eq_ignore_ascii_case("HAVING")
        || word.eq_ignore_ascii_case("LIMIT")
        || word.eq_ignore_ascii_case("OFFSET")
        || word.eq_ignore_ascii_case("WINDOW")
        || word.eq_ignore_ascii_case("UNION")
        || word.eq_ignore_ascii_case("INTERSECT")
        || word.eq_ignore_ascii_case("EXCEPT")
        || word.eq_ignore_ascii_case("RETURNING")
    {
        true
    } else if word.eq_ignore_ascii_case("ON") {
        next_word_is("CONFLICT")
    } else if word.eq_ignore_ascii_case("GROUP") || word.eq_ignore_ascii_case("ORDER") {
        next_word_is("BY")
    } else {
        false
    }
}

/// Byte-level mirror of the extraction patterns' identifier classes:
/// a non-ASCII byte starts an identifier (SQLite accepts a non-ASCII
/// letter there, and UTF-8 lead/continuation bytes are all >= 0x80,
/// so a multi-byte letter is consumed whole by `ident_end`), and `$`
/// continues one. An ASCII-only start let a non-ASCII-start table
/// slip every lexical scan the same way it slipped the patterns.
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn ident_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$') || bytes[i] >= 0x80)
    {
        i += 1;
    }
    i
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Index just past the string literal opening at `start` (`''` inside
/// is an escaped quote). An unterminated literal consumes the rest;
/// `ensure_no_quoted_identifiers` rejects it before extraction runs.
fn skip_string_literal(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    i
}

/// One CTE definition and the span of SQL in which its name may be
/// referenced without the plugin prefix.
///
/// A CTE name is an exemption from the prefix rule, so registration is
/// lexical and scope-bound, never a bare name set: the name must come
/// from a real `WITH` list (a string literal or a generated column
/// reading `, name AS (` defines nothing), and a reference is exempt
/// only after the definition and before the scope ends — the closing
/// paren of the subquery that defined it, or the statement terminator.
/// A name set alone laundered core tables: `'WITH sales AS ('` in a
/// value, or a CTE defined inside a subquery, exempted every later
/// `FROM sales` in the statement and batch.
struct CteScope {
    /// Uppercase CTE name (SQLite identifiers are case-insensitive).
    name: String,
    /// Byte offset of the name in its `WITH` list.
    defined_at: usize,
    /// Byte offset where the defining query's scope ends.
    scope_end: usize,
}

/// Whether the table reference `name` at byte offset `pos` is a
/// reference to an in-scope CTE rather than a real table.
fn is_cte_reference(scopes: &[CteScope], name: &str, pos: usize) -> bool {
    scopes.iter().any(|scope| {
        scope.name.eq_ignore_ascii_case(name) && scope.defined_at < pos && pos < scope.scope_end
    })
}

/// The identifier at or after `start` (skipping whitespace), as
/// `(start, end)`, or `None` when the next token is not an identifier.
fn word_at(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let start = skip_ws(bytes, start);
    if start < bytes.len() && is_ident_start(bytes[start]) {
        Some((start, ident_end(bytes, start)))
    } else {
        None
    }
}

/// Index just past the `)` matching the `(` at `open`, skipping string
/// literals; the end of the text when the group never closes.
fn skip_balanced_parens(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    i
}

/// Where the scope of a `WITH` at `with_start` ends: the `)` closing
/// the subquery that contains it, the `;` ending its statement, or the
/// end of the text. Parens and terminators inside string literals and
/// nested groups do not count.
fn cte_scope_end(sql: &str, with_start: usize) -> usize {
    let bytes = sql.as_bytes();
    let mut base = 0i32;
    let mut i = 0;
    while i < with_start {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b'(' => {
                base += 1;
                i += 1;
            }
            b')' => {
                base -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    let mut depth = base;
    let mut i = with_start;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                if depth == base {
                    return i;
                }
                depth -= 1;
                i += 1;
            }
            b';' if depth == base => return i,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Extract every CTE definition in `sql` with its scope. Parses each
/// `WITH [RECURSIVE] name [(columns)] AS [NOT] [MATERIALIZED] (body)`
/// list lexically, skipping string literals; a `WITH` that does not
/// parse as a CTE list registers nothing, so references to its would-be
/// names stay prefix-checked (the fail-closed direction). Scanning
/// continues inside bodies, so nested `WITH` lists register with their
/// own narrower scopes.
fn extract_cte_scopes(sql: &str) -> Vec<CteScope> {
    let bytes = sql.as_bytes();
    let mut scopes = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                if sql[i..end].eq_ignore_ascii_case("WITH") {
                    parse_cte_list(sql, i, end, &mut scopes);
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    scopes
}

/// Parse the CTE list following the `WITH` at `with_start..with_end`,
/// registering each definition that parses in full.
fn parse_cte_list(sql: &str, with_start: usize, with_end: usize, scopes: &mut Vec<CteScope>) {
    let bytes = sql.as_bytes();
    let scope_end = cte_scope_end(sql, with_start);
    let mut j = with_end;
    if let Some((start, end)) = word_at(bytes, j) {
        if sql[start..end].eq_ignore_ascii_case("RECURSIVE") {
            j = end;
        }
    }
    loop {
        let Some((name_start, name_end)) = word_at(bytes, j) else {
            return;
        };
        let name = &sql[name_start..name_end];
        j = skip_ws(bytes, name_end);
        // Optional column-name list: `name(a, b) AS (...)`.
        if j < bytes.len() && bytes[j] == b'(' {
            j = skip_balanced_parens(bytes, j);
        }
        let Some((as_start, as_end)) = word_at(bytes, j) else {
            return;
        };
        if !sql[as_start..as_end].eq_ignore_ascii_case("AS") {
            return;
        }
        j = as_end;
        // Optional materialisation hint: `AS [NOT] MATERIALIZED (...)`.
        if let Some((start, end)) = word_at(bytes, j) {
            if sql[start..end].eq_ignore_ascii_case("MATERIALIZED") {
                j = end;
            } else if sql[start..end].eq_ignore_ascii_case("NOT") {
                match word_at(bytes, end) {
                    Some((m_start, m_end))
                        if sql[m_start..m_end].eq_ignore_ascii_case("MATERIALIZED") =>
                    {
                        j = m_end;
                    }
                    _ => return,
                }
            }
        }
        j = skip_ws(bytes, j);
        if j >= bytes.len() || bytes[j] != b'(' {
            return;
        }
        let body_end = skip_balanced_parens(bytes, j);
        scopes.push(CteScope {
            name: name.to_uppercase(),
            defined_at: name_start,
            scope_end,
        });
        j = skip_ws(bytes, body_end);
        if j < bytes.len() && bytes[j] == b',' {
            j += 1;
            continue;
        }
        return;
    }
}

/// Length of `bytes` after JSON string escaping, excluding the quotes.
/// Mirrors `serde_json`: quote, backslash and the short escapes cost 2,
/// other control characters cost 6 (`\u00XX`), everything else passes
/// through byte-for-byte.
fn json_escaped_len(bytes: &[u8]) -> usize {
    bytes.iter().fold(0usize, |acc, &b| {
        acc.saturating_add(match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0C => 2,
            0x00..=0x1F => 6,
            _ => 1,
        })
    })
}

/// Encoded JSON length of one borrowed SQLite value, as
/// [`sqlite_value_to_json`] will emit it. Numbers are charged at their
/// widest spelling (i64 / f64) so the total is an upper bound; text and
/// blob (base64) sizes are exact.
fn encoded_value_len(val: rusqlite::types::ValueRef<'_>) -> usize {
    use rusqlite::types::ValueRef;
    match val {
        ValueRef::Null => 4,
        ValueRef::Integer(_) => 20,
        ValueRef::Real(_) => 24,
        ValueRef::Text(bytes) => {
            if std::str::from_utf8(bytes).is_ok() {
                json_escaped_len(bytes).saturating_add(2)
            } else {
                // Invalid UTF-8 is lossy-converted on its way into the
                // JSON string: one invalid byte becomes the 3-byte
                // replacement character, so raw length under-counts the
                // encoded size. Charge the per-byte upper bound instead
                // of materialising the lossy copy to measure it.
                bytes.iter().fold(2usize, |acc, &b| {
                    acc.saturating_add(match b {
                        b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0C => 2,
                        0x00..=0x1F => 6,
                        0x80..=0xFF => 3,
                        _ => 1,
                    })
                })
            }
        }
        ValueRef::Blob(bytes) => bytes.len().div_ceil(3).saturating_mul(4).saturating_add(2),
    }
}

/// Convert a `rusqlite::types::Value` into a `serde_json::Value`.
fn sqlite_value_to_json(val: rusqlite::types::Value) -> serde_json::Value {
    match val {
        rusqlite::types::Value::Null => serde_json::Value::Null,
        rusqlite::types::Value::Integer(i) => serde_json::Value::Number(i.into()),
        rusqlite::types::Value::Real(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        rusqlite::types::Value::Text(s) => serde_json::Value::String(s),
        rusqlite::types::Value::Blob(b) => serde_json::Value::String(base64_encode(&b)),
    }
}

/// Minimal base64 encoding for blob values (avoids adding a base64 crate dep).
fn base64_encode(bytes: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
        result.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            result.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            result.push('=');
        }
        if chunk.len() > 2 {
            result.push(CHARS[(triple & 0x3F) as usize] as char);
        } else {
            result.push('=');
        }
    }
    result
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
