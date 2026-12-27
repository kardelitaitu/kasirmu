//! `NamespacedStore` - a module-scoped, runtime-checked view over the shared
//! connection (plan section 7 Phase 2, P1 of `docs/records/superseded/phase2-implementation-tickets.md`).
//!
//! The Phase 1 checker (`scripts/verify/verify-namespace-governance.py`) governs what raw
//! SQL a *file* may say. It cannot stop a runtime path that assembles SQL from data.
//! This module adds a *runtime-checked* route beside it: a module wraps the borrowed
//! connection, and every statement is validated against the table-ownership map
//! (`crate::db::ownership`) before it runs.
//!
//! Design constraints, from `docs/records/superseded/namespaced-store-api-draft.md`:
//! - **C1 one connection, zero copies.** The store borrows `&Connection`; it never
//!   owns, clones, or pools one.
//! - **C2 additive.** Existing `conn`-taking functions keep working; a module opts in
//!   by wrapping.
//! - **no cross-namespace write.** Only reads of a foreign namespace are possible; the
//!   `Grants` struct has no `write` field by construction.
//!
//! The scanner is a deliberate reimplementation of the proven
//! `crates/kasirmu-plugin/src/db.rs` logic, not a call into it: `kasirmu-core` does
//! not depend on `kasirmu-plugin`, and adding that edge would invert the dependency
//! graph. The behaviour mirrors the plugin scanner.

use rusqlite::Connection;

use crate::db::Store;
use crate::db::ownership;

/// The identity of a module, matching its manifest `id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModuleId(pub &'static str);

impl ModuleId {
    /// The raw module id string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.0
    }
}

impl core::fmt::Display for ModuleId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0)
    }
}

/// The foreign namespaces a module may read (ADR-62 D5).
///
/// There is deliberately no `write` field: the current tree has no sanctioned
/// cross-namespace write, and adding the door now would invite the first one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    read: Vec<ModuleId>,
}

impl Grants {
    /// No foreign reads at all (the default, and correct for most modules).
    #[must_use]
    pub fn none() -> Self {
        Self { read: Vec::new() }
    }

    /// Build grants from the modules whose data may be read.
    #[must_use]
    pub fn read(modules: impl IntoIterator<Item = ModuleId>) -> Self {
        Self {
            read: modules.into_iter().collect(),
        }
    }

    /// Build read grants from a manifest `capabilities` list.
    ///
    /// Phase 4 P4.1: a module's own namespace is reached through `own()`, not a
    /// grant, so `read:<own>` and `write:<own>` are skipped; every other
    /// `read:<module>` becomes a foreign read grant. `write:<other>` is ignored
    /// because [`Grants`] has no write field by construction. Entries that are
    /// not `read:`/`write:` actions (such as `subscribe:<event>`) contribute
    /// nothing.
    ///
    /// The `module` argument is the owning module's own id, so its `read:<id>`
    /// entries are not mistaken for foreign grants.
    ///
    /// [`ModuleId`] holds a `&'static str`, so the borrowed capability targets
    /// are interned for the process lifetime. This is a boot-time construction
    /// (once per module), so the leak is bounded and intentional; callers on a
    /// per-request path should build grants from `ModuleId` constants instead.
    #[must_use]
    pub fn from_capabilities(module: ModuleId, capabilities: &[String]) -> Self {
        let read = capabilities
            .iter()
            .filter_map(|cap| cap.strip_prefix("read:"))
            .filter(|target| *target != module.0)
            .map(|target| {
                // Module ids are `&'static str`; the manifest's capability
                // strings are borrowed, so intern the target for the grant.
                ModuleId(Box::leak(target.to_string().into_boxed_str()))
            })
            .collect();
        Self { read }
    }

    /// Build read grants from a module manifest's JSON text.
    ///
    /// Phase 4 P4.1 item 2: this is the bridge from the declared boundary to the
    /// runtime one. A repository calls it with its own manifest, so the grant set
    /// it enforces is exactly the set the manifest declares, and a hardcoded
    /// grant that drifts from (or exceeds) the manifest cannot survive:
    ///
    /// ```ignore
    /// const GRANTS: &str = include_str!("../manifest.json");
    /// let ns = NamespacedStore::new(store, OWNER, Grants::from_manifest_json(OWNER, GRANTS));
    /// ```
    ///
    /// A manifest with no `capabilities` key (or a malformed one) yields no
    /// grants, so an undeclared foreign read fails closed at query time rather
    /// than silently passing. The `module` argument is the owning module's id,
    /// so its own `read:<id>` is not mistaken for a foreign grant.
    #[must_use]
    pub fn from_manifest_json(module: ModuleId, manifest_json: &str) -> Self {
        let capabilities = serde_json::from_str::<serde_json::Value>(manifest_json)
            .ok()
            .and_then(|v| v.get("capabilities").cloned())
            .and_then(|v| v.as_array().cloned())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        Self::from_capabilities(module, &capabilities)
    }

    /// Whether `module` may be read.
    #[must_use]
    pub fn allows(&self, module: ModuleId) -> bool {
        self.read.contains(&module)
    }

    /// The granted modules.
    #[must_use]
    pub fn modules(&self) -> &[ModuleId] {
        &self.read
    }
}

/// Why a statement was rejected by the namespace check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamespaceError {
    /// The statement names a table owned by a module not in the grants.
    Foreign {
        /// The offending table.
        table: String,
        /// The module that owns it.
        owner: ModuleId,
        /// The module that tried to touch it.
        self_owner: ModuleId,
    },
    /// The statement names a table the ownership map does not know.
    /// Fail-closed: an unmapped table is a governance gap, not permission.
    UnknownTable {
        /// The offending table.
        table: String,
    },
    /// A foreign namespace was requested that is not granted.
    NotGranted {
        /// The module that was requested.
        module: ModuleId,
    },
    /// The SQL could not be validated (quoting, comments, malformed literal).
    Sql(String),
    /// The underlying database returned an error.
    Db(String),
}

impl core::fmt::Display for NamespaceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            NamespaceError::Foreign {
                table,
                owner,
                self_owner,
            } => write!(
                f,
                "namespace violation: module '{self_owner}' reads table '{table}' owned by '{owner}'"
            ),
            NamespaceError::UnknownTable { table } => {
                write!(
                    f,
                    "namespace violation: table '{table}' is not in the ownership map"
                )
            }
            NamespaceError::NotGranted { module } => {
                write!(
                    f,
                    "namespace violation: no read grant for module '{module}'"
                )
            }
            NamespaceError::Sql(reason) => write!(f, "namespace SQL rejected: {reason}"),
            NamespaceError::Db(reason) => write!(f, "namespace db error: {reason}"),
        }
    }
}

impl std::error::Error for NamespaceError {}

impl From<rusqlite::Error> for NamespaceError {
    fn from(e: rusqlite::Error) -> Self {
        NamespaceError::Db(e.to_string())
    }
}

/// A module-scoped view over a borrowed shared connection.
pub struct NamespacedStore<'a> {
    store: Store<'a>,
    owner: ModuleId,
    grants: Grants,
}

impl<'a> NamespacedStore<'a> {
    /// Wrap a store for `owner`, with the foreign namespaces in `grants`.
    #[must_use]
    pub fn new(store: Store<'a>, owner: ModuleId, grants: Grants) -> Self {
        Self {
            store,
            owner,
            grants,
        }
    }

    /// The owning module's own namespace (reads and writes allowed).
    #[must_use]
    pub fn own(&self) -> Namespace<'_, 'a> {
        Namespace {
            conn: self.store.conn,
            owner: self.owner,
            posture: Posture::ReadWrite,
            _handle: core::marker::PhantomData,
        }
    }

    /// A sanctioned read-only view of another module's namespace.
    ///
    /// # Errors
    /// Returns [`NamespaceError::NotGranted`] when `module` is not in the grants.
    pub fn read(&self, module: ModuleId) -> Result<Namespace<'_, 'a>, NamespaceError> {
        if self.grants.allows(module) {
            Ok(Namespace {
                conn: self.store.conn,
                owner: module,
                posture: Posture::ReadOnly,
                _handle: core::marker::PhantomData,
            })
        } else {
            Err(NamespaceError::NotGranted { module })
        }
    }

    /// The grants this store was built with.
    #[must_use]
    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    /// The owning module.
    #[must_use]
    pub fn owner(&self) -> ModuleId {
        self.owner
    }

    /// The underlying borrowed connection (the migration escape hatch; prefer
    /// `own()`/`read()`).
    #[must_use]
    pub fn conn(&self) -> &'a Connection {
        self.store.conn
    }
}

/// Whether a namespace handle may write.
///
/// `ReadWrite` is the owning module's own namespace; `ReadOnly` is a granted
/// foreign read (no writes, enforced by [`check_statement`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Posture {
    /// The owning module's own namespace: reads and writes.
    ReadWrite,
    /// A granted foreign namespace: reads only.
    ReadOnly,
}

/// A handle to one module's namespace. Statements are checked before execution.
#[derive(Debug)]
pub struct Namespace<'s, 'a> {
    conn: &'a Connection,
    owner: ModuleId,
    posture: Posture,
    _handle: core::marker::PhantomData<&'s ()>,
}

impl Namespace<'_, '_> {
    /// Validate a statement against the ownership map, then execute it.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check
    /// or by the database.
    pub fn execute<P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<usize, NamespaceError> {
        check_statement(self.owner, &Grants::none(), sql, self.posture)?;
        self.conn.execute(sql, params).map_err(NamespaceError::from)
    }

    /// Validate a statement, then run it and map rows with `map`.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check
    /// or by the database.
    pub fn query<T, P, F>(&self, sql: &str, params: P, mut map: F) -> Result<Vec<T>, NamespaceError>
    where
        P: rusqlite::Params,
        F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    {
        check_statement(self.owner, &Grants::none(), sql, self.posture)?;
        let mut stmt = self.conn.prepare(sql).map_err(NamespaceError::from)?;
        let rows = stmt
            .query_map(params, |row| map(row))
            .map_err(NamespaceError::from)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(NamespaceError::from)?);
        }
        Ok(out)
    }

    /// Validate a statement, then run it and map rows with a mapper that may
    /// itself fail with a domain error.
    ///
    /// [`query`](Self::query) pins the mapper to [`rusqlite::Result`], which
    /// cannot express a *deliberate* domain rejection such as "this column is not
    /// a valid currency". Modules that fail closed on parsed values use this
    /// variant instead: `E` is the module error, which must be constructible
    /// from both a [`rusqlite::Error`] and a [`NamespaceError`].
    ///
    /// # Errors
    /// Returns `E` when the statement is rejected by the check, the database
    /// rejects it, or the mapper rejects a row.
    pub fn query_try<T, P, F, E>(&self, sql: &str, params: P, mut map: F) -> Result<Vec<T>, E>
    where
        P: rusqlite::Params,
        F: FnMut(&rusqlite::Row<'_>) -> Result<T, E>,
        E: From<rusqlite::Error> + From<NamespaceError>,
    {
        check_statement(self.owner, &Grants::none(), sql, self.posture).map_err(E::from)?;
        let mut stmt = self.conn.prepare(sql).map_err(E::from)?;
        let mut rows = stmt.query(params).map_err(E::from)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(E::from)? {
            out.push(map(row)?);
        }
        Ok(out)
    }
    /// Validate a statement against the ownership map, then execute it from the
    /// connection's **prepared-statement cache**.
    ///
    /// This is the cached form of [`execute`](Self::execute), and it exists so a
    /// caller does not have to choose between the ownership check and the cache.
    /// Before this method the two could not be combined: every checking entry
    /// point took an SQL string and executed immediately, so a caller that
    /// wanted to prepare once outside a loop had to reach past the namespace API
    /// onto the raw `Connection` -- dropping `check_statement` with it. That is
    /// exactly what was attempted and reverted under O-L22 in
    /// `docs/plans/_done/done-todo-optimize-crates.md`.
    ///
    /// The check runs on **every call**, not once per SQL string: the cache is
    /// keyed by SQL text alone, so a cache hit must not be read as "already
    /// validated" (the same text can be handed to a different owner or posture).
    /// `check_statement` is a cheap in-memory parse against the ownership map;
    /// what the cache saves is the compile, which is the expensive half.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check or
    /// the database.
    pub fn execute_cached<P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<usize, NamespaceError> {
        let mut stmt = self.prepare_cached(sql)?;
        stmt.execute(params).map_err(NamespaceError::from)
    }

    /// Validate a statement, then prepare it from the connection's cache.
    ///
    /// The returned statement has **already passed** `check_statement`, so a
    /// caller looping over rows can prepare once and execute per row without
    /// losing the guard. Prefer this over [`execute_cached`](Self::execute_cached)
    /// when the same SQL runs more than once.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check or
    /// fails to prepare.
    pub fn prepare_cached(
        &self,
        sql: &str,
    ) -> Result<rusqlite::CachedStatement<'_>, NamespaceError> {
        check_statement(self.owner, &Grants::none(), sql, self.posture)?;
        self.conn.prepare_cached(sql).map_err(NamespaceError::from)
    }
}

/// The pure core of the namespace check: what tables does `sql` name, and may
/// `owner` touch them given `grants`?
///
/// Deliberately a free function over plain values so it unit-tests without a
/// database (P1 acceptance criterion).
///
/// # Errors
/// [`NamespaceError::Sql`] for unparseable/unsafe SQL,
/// [`NamespaceError::UnknownTable`] for an unmapped table, and
/// [`NamespaceError::Foreign`] for a mapped table the module may not read.
pub fn check_statement(
    owner: ModuleId,
    grants: &Grants,
    sql: &str,
    posture: Posture,
) -> Result<(), NamespaceError> {
    // Scan for quoted identifiers on the comment-stripped text, never the
    // raw statement (mirrors the plugin scanner). A single quote inside a
    // comment is comment text, but scanning raw SQL read it as a string
    // opener: `-- '` plus a closing comment quote put `"products"` "inside
    // a string", extraction named only the first FROM table, and a foreign
    // read reached the shared connection. The same raw scan false-rejected
    // legitimate SQL whose comments merely contained quote characters.
    // `strip_sql_comments` leaves string literals intact, so values keep
    // their invisibility to both the scan and extraction.
    let stripped = strip_sql_comments(sql);
    ensure_no_quoted_identifiers(&stripped)?;
    if matches!(posture, Posture::ReadOnly) && is_write_statement(&stripped) {
        return Err(NamespaceError::Sql(
            "write statements are not allowed on a foreign (read-only) namespace".into(),
        ));
    }
    for table in extract_table_references(&stripped) {
        match ownership::owner_of(&table) {
            None => return Err(NamespaceError::UnknownTable { table }),
            Some(table_owner) => {
                if table_owner == owner.as_str() {
                    continue;
                }
                let owner_module = ModuleId(table_owner);
                if grants.allows(owner_module) {
                    continue;
                }
                return Err(NamespaceError::Foreign {
                    table,
                    owner: owner_module,
                    self_owner: owner,
                });
            }
        }
    }
    Ok(())
}

/// Whether the statement's leading verb is a write (DML) verb.
fn is_write_statement(sql: &str) -> bool {
    let head = sql.trim_start().to_ascii_lowercase();
    [
        "insert", "update", "delete", "replace", "drop", "alter", "create",
    ]
    .iter()
    .any(|v| head.starts_with(v))
}

// -- SQL scanner (mirrors crates/kasirmu-plugin/src/db.rs) ---------------------

/// Reject quoted identifiers (fail-closed). Double-quoted, back-quoted, and
/// bracketed identifiers would bypass bare-name extraction.
fn ensure_no_quoted_identifiers(sql: &str) -> Result<(), NamespaceError> {
    let bytes = sql.as_bytes();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                if in_string && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_string = !in_string;
            }
            b'"' | b'`' | b'[' | b']' if !in_string => {
                return Err(NamespaceError::Sql(
                    "quoted identifiers are not allowed (use bare names, e.g. sales not \"sales\")"
                        .into(),
                ));
            }
            _ => {}
        }
        i += 1;
    }
    if in_string {
        return Err(NamespaceError::Sql("unterminated string literal".into()));
    }
    Ok(())
}

/// Remove `--` line and `/* */` block comments, leaving string literals intact.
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

/// Extract bare table names from the statements this API allows, skipping CTE names.
fn extract_table_references(sql: &str) -> Vec<String> {
    let lower = sql.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let cte_names = extract_cte_names(&lower);
    for kw in ["from", "join", "update", "into", "table", "delete from"] {
        let mut start = 0;
        while let Some(rel) = lower[start..].find(kw) {
            let at = start + rel;
            // Must be a word boundary before the keyword.
            if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
                start = at + kw.len();
                continue;
            }
            // `UPDATE` introduces a table only as a statement-initial write
            // verb. Inside an UPSERT it is `... ON CONFLICT (...) DO UPDATE
            // SET ...`, where "update" is part of the clause, not a table
            // reference — reading the next token would name "set".
            if kw == "update" && lower[..at].trim_end().ends_with(" do") {
                start = at + kw.len();
                continue;
            }
            let after = at + kw.len();
            if after < bytes.len() && (bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_')
            {
                start = after;
                continue;
            }
            // Skip whitespace, then read an identifier (or a comma list for FROM).
            let mut j = after;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            // `TABLE IF [NOT] EXISTS name` -> skip the two qualifier words.
            if kw == "table" {
                for qual in ["if", "not", "exists"] {
                    if lower[j..].starts_with(qual) {
                        j += qual.len();
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                    }
                }
            }
            while j < bytes.len() && is_ident_continue(bytes[j]) {
                j += 1;
            }
            if j > after {
                let name = lower[skip_ws_start(&lower, after)..j].to_string();
                if !name.is_empty() {
                    if !cte_names.contains(&name) {
                        out.push(name);
                    }
                    // A FROM clause may comma-join further tables
                    // (`FROM sales, products`); every one of them is a
                    // table reference, not just the first name read above.
                    if kw == "from" {
                        extract_comma_joined_tables(&lower, j, &cte_names, &mut out);
                    }
                } else if !cte_names.contains(&name) {
                    // No bare name after the keyword (subquery, quoted or
                    // schema-qualified form): keep the empty name so the
                    // check fail-closes as UnknownTable instead of waving
                    // the statement through unnamed.
                    out.push(name);
                }
            }
            start = after;
        }
    }
    out
}

/// Extract the further table names in a comma-joined FROM clause, scanning
/// from just after the clause's first table name.
///
/// A depth-0 comma inside the FROM clause separates table references
/// (`FROM sales, products`, also after a JOIN ... ON condition). The scan
/// stops at the first clause that can carry its own depth-0 commas without
/// naming tables (WHERE/GROUP BY/ORDER BY/HAVING/LIMIT/OFFSET/WINDOW/
/// UNION/INTERSECT/EXCEPT/RETURNING), at a statement terminator, or at the
/// closing paren of an enclosing subquery. Commas inside parentheses (IN
/// lists, function arguments, subqueries — whose own FROM clauses the main
/// extraction pass reads) and inside string literals never separate tables.
fn extract_comma_joined_tables(
    lower: &str,
    start: usize,
    cte_names: &[String],
    out: &mut Vec<String>,
) {
    let bytes = lower.as_bytes();
    let mut depth: i32 = 0;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                // Skip the string literal whole ('' is an escaped quote).
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\'' {
                        if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'(' => {
                depth += 1;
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
                let name_start = skip_ws_start(lower, i + 1);
                let mut j = name_start;
                while j < bytes.len() && is_ident_continue(bytes[j]) {
                    j += 1;
                }
                if j > name_start {
                    let name = lower[name_start..j].to_string();
                    if !cte_names.contains(&name) {
                        out.push(name);
                    }
                    i = j;
                } else {
                    // Subquery or parenthesised join after the comma: its
                    // inner FROM clauses are read by the main pass, and
                    // scanning continues past it for further comma tables.
                    i += 1;
                }
            }
            b if depth == 0 && (b.is_ascii_alphabetic() || b == b'_') => {
                let word_start = i;
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                let word = &lower[word_start..i];
                // A qualified column (`sales.group`) is not a clause word.
                let qualified = lower[..word_start].trim_end().ends_with('.')
                    || lower[i..].trim_start().starts_with('.');
                if !qualified && is_from_clause_terminator(lower, word, i) {
                    return;
                }
            }
            _ => i += 1,
        }
    }
}

/// Whether `word` (ending at `after` in `lower`) opens a clause whose own
/// commas do not name tables, ending the comma-joined FROM scan.
/// `GROUP`/`ORDER` only terminate as `GROUP BY`/`ORDER BY`, so a bare
/// column of that name in a JOIN condition cannot end the scan early.
fn is_from_clause_terminator(lower: &str, word: &str, after: usize) -> bool {
    match word {
        "where" | "having" | "limit" | "offset" | "window" | "union" | "intersect" | "except"
        | "returning" => true,
        // An UPSERT tail (`... FROM t ON CONFLICT (...) DO UPDATE SET
        // a = ?1, b = ?2`) carries SET-list commas; a JOIN ... ON
        // condition must NOT terminate, or a comma table after it is missed.
        "on" => {
            let next = skip_ws_start(lower, after);
            lower[next..].starts_with("conflict")
                && lower[next + "conflict".len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
        }
        "group" | "order" => {
            let next = skip_ws_start(lower, after);
            lower[next..].starts_with("by")
                && lower[next + 2..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
        }
        _ => false,
    }
}

/// First non-whitespace index at or after `from`.
fn skip_ws_start(s: &str, from: usize) -> usize {
    let bytes = s.as_bytes();
    let mut j = from;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    j
}

/// CTE names from `with <name> as (` and `), <name> as (`.
fn extract_cte_names(lower: &str) -> Vec<String> {
    let mut names = Vec::new();
    for kw in ["with", ","] {
        let mut start = 0;
        while let Some(rel) = lower[start..].find(kw) {
            let at = start + rel;
            let after = at + kw.len();
            let mut j = skip_ws_start(lower, after);
            if lower[j..].starts_with("recursive") {
                j = skip_ws_start(lower, j + "recursive".len());
            }
            let name_start = j;
            while j < lower.len() && is_ident_continue(lower.as_bytes()[j]) {
                j += 1;
            }
            if j > name_start {
                let rest = &lower[j..];
                if rest.trim_start().starts_with("as") {
                    names.push(lower[name_start..j].to_string());
                }
            }
            start = after;
        }
    }
    names
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
#[path = "namespaced_tests.rs"]
mod tests;
