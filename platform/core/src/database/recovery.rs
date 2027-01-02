//! Restore-candidate validation and the atomic restore swap (C8, slice S2).
//!
//! A restore replaces the only copy of a merchant's data, so the candidate is
//! judged BEFORE anything is touched: `validate_candidate` opens it
//! read-only, runs `PRAGMA integrity_check`, and applies a schema gate
//! comparing its newest date-shaped `schema_migrations` id against this
//! build's registry (the [`CandidatePolicy`] registry). The verdict is typed
//! (`CandidateVerdict`) and always carries a human-readable reason —
//! never a bare bool — so a caller can tell "older but fine" apart from
//! "refuse".
//!
//! `restore_from` is the single swap the CLI and the future in-app restore
//! path share: validate, copy the candidate to a temporary file in the live
//! database's OWN directory and verify it (before the snapshot, so the
//! candidate may itself be the pre-restore snapshot being undone to),
//! snapshot the live database to `<db>.pre-restore.db`, delete the
//! `-wal`/`-shm` sidecars only once validation passed, rename the staged
//! candidate over the live path (never a direct copy over a live file), and
//! re-verify the result — rolling back from the snapshot on any swap failure
//! so the original is left intact.
//!
//! Invariant: a candidate that fails validation changes not one byte of the
//! live database or of its sidecars.
//!
//! # Design decisions (C8)
//!
//! * An OLDER candidate is acceptable: `migrations::run` re-applies forward
//!   on the next boot, so a candidate behind this build is a supported state,
//!   not a refusal.
//! * A NEWER candidate is refused: its schema carries columns and tables this
//!   build cannot read, which is the boot-brick path. It must never be written
//!   over the live database.
//! * A candidate whose 100-byte SQLite header carries field values the
//!   format does not define (page size, file-format read/write versions,
//!   payload fractions, text encoding) is `CandidateVerdict::Corrupt`,
//!   even when SQLite itself tolerates the value: `integrity_check`
//!   answers `ok` for a text encoding of 8, but no SQLite writer
//!   produces one, and promoting the file would hand the boot path a
//!   header other SQLite readers may refuse or read differently.
//! * A candidate with no applied migrations (or no `schema_migrations` table
//!   at all) is the oldest possible state and therefore
//!   `CandidateVerdict::OlderButAcceptable` — the forward runner brings it up
//!   to date. This is what keeps a pre-migration snapshot restorable. It
//!   still has to carry the store's pre-migration TABLES: a zero-byte file (or
//!   any SQLite file with no user tables) is an empty database, not a snapshot
//!   of any store, and is refused as `CandidateVerdict::Corrupt`
//!   (RESTORE-EMPTY-CANDIDATE-01).
//!
//! Moved here from `kasirmu-core`'s `db::recovery` on 2026-12-30
//! (core-ceiling / db-bucket extraction, no behaviour change): restore
//! validation and the atomic swap are database infrastructure over
//! plain paths, so they belong in this tier. The migration registry
//! the gate judges against arrives through [`CandidatePolicy`], which
//! kasirmu-core's shim assembles; the trigger allowlist and required
//! core tables the policy names live beside the shape matcher in this
//! module since 2027-01-01 (same extraction pressure, facts unchanged),
//! and `kasirmu_core::db::recovery` keeps the historical signatures and
//! error surface.

use std::path::{Path, PathBuf};

use rusqlite::limits::Limit;
use rusqlite::{Connection, OpenFlags};

use crate::error::PlatformError;

use super::migrations::Migration;

/// Suffix appended to the live database path for the pre-restore snapshot.
///
/// The snapshot is taken before the swap and is the rollback source when the
/// swap fails, so it is written even when the restore later succeeds.
pub const PRE_RESTORE_SUFFIX: &str = ".pre-restore.db";

/// Largest restore candidate this build will judge, in bytes (2 GiB).
///
/// Refused from file metadata BEFORE SQLite opens the candidate, so a
/// sparse multi-gigabyte file cannot make the boot path integrity-check
/// (or hash, or copy) an unbounded amount of data. 2 GiB is far above a
/// single-store POS database; a candidate past it is not a store backup
/// this build can safely promote.
pub const MAX_CANDIDATE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Most `schema_migrations` rows a candidate may carry. This build's
/// registry is two orders of magnitude smaller; the cap bounds the
/// collection the schema gate builds from an untrusted file.
const MAX_CANDIDATE_MIGRATION_ROWS: usize = 4096;

/// Most trigger/view rows the schema audit will collect. Genuine backups
/// carry at most the eight allowed triggers and no views.
const MAX_CANDIDATE_SCHEMA_OBJECTS: usize = 1024;

/// Refuse `path` when its metadata size is past [`MAX_CANDIDATE_BYTES`].
fn refuse_oversize_candidate(path: &Path) -> Result<(), String> {
    let size = std::fs::metadata(path)
        .map(|meta| meta.len())
        .map_err(|e| format!("cannot stat '{}': {e}", path.display()))?;
    if size > MAX_CANDIDATE_BYTES {
        return Err(format!(
            "'{}' is {size} bytes, which exceeds the maximum candidate size              ({MAX_CANDIDATE_BYTES} bytes) — refusing to open it",
            path.display()
        ));
    }
    Ok(())
}

/// Refuse a candidate whose SQLite header fields are outside the
/// values the file format defines.
///
/// SQLite tolerates some illegal header values instead of refusing
/// the file — a text-encoding field of 8 (defined values are 1..=3,
/// with 0 tolerated) opens read-only, answers `ok` to
/// `integrity_check`, and reads its tables as UTF-8. Judging by
/// integrity alone therefore promoted a header no SQLite writer
/// produces. The fields checked are exactly the ones the format
/// fixes to a small legal set: page size (1 means 65536, otherwise a
/// power of two in 512..=32768), file-format write/read versions
/// (1 legacy, 2 WAL), the three payload fractions (fixed at
/// 64/32/32), and text encoding (0..=3).
///
/// Only a complete header is judged here. A shorter file, or one
/// without the SQLite magic, defers to the SQLite gate below, which
/// already refuses it as a single file — and a candidate whose
/// newest commits live in a `-wal` sidecar can legitimately carry
/// its page 1 there rather than in a short main file.
fn refuse_illegal_sqlite_header(path: &Path) -> Result<(), String> {
    use std::io::Read;

    let mut header = [0u8; 100];
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    let mut filled = 0;
    while filled < header.len() {
        match file.read(&mut header[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) => return Err(format!("cannot read '{}': {e}", path.display())),
        }
    }
    if filled < header.len() || &header[..16] != b"SQLite format 3\0" {
        return Ok(());
    }
    let page_size_field = u16::from_be_bytes([header[16], header[17]]);
    let page_size_legal = page_size_field == 1
        || (512..=32768).contains(&page_size_field) && page_size_field.is_power_of_two();
    let encoding = u32::from_be_bytes([header[56], header[57], header[58], header[59]]);
    let illegal = if !page_size_legal {
        Some(format!("page size field {page_size_field}"))
    } else if !matches!(header[18], 1 | 2) {
        Some(format!("file-format write version {}", header[18]))
    } else if !matches!(header[19], 1 | 2) {
        Some(format!("file-format read version {}", header[19]))
    } else if header[21] != 64 || header[22] != 32 || header[23] != 32 {
        Some(format!(
            "payload fractions {}/{}/{}",
            header[21], header[22], header[23]
        ))
    } else if encoding > 3 {
        Some(format!("text encoding {encoding}"))
    } else {
        None
    };
    match illegal {
        Some(field) => Err(format!(
            "'{}' carries an illegal SQLite header ({field}) — no SQLite writer produces it, refusing to promote it",
            path.display()
        )),
        None => Ok(()),
    }
}

/// Bound what inspecting an untrusted candidate can allocate: no string,
/// blob or row value past 64 MiB, no result/table past 256 columns.
/// Genuine schema values (migration ids, trigger names, store names) are
/// orders of magnitude smaller; a candidate needing more is refused by
/// the read that trips the limit.
fn bound_candidate_connection(conn: &Connection) {
    // rusqlite 0.41 returns the previous limit as a Result; the bound is
    // best-effort hardening on an already-open candidate connection.
    let _ = conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, 64 * 1024 * 1024);
    let _ = conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, 256);
}

/// `PRAGMA integrity_check(1)` — stop at the first finding. The candidate
/// gate needs a verdict, not an unbounded list of corruption messages
/// collected from an untrusted file.
fn candidate_integrity(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("PRAGMA integrity_check(1)")
        .map_err(|e| e.to_string())?;
    let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
    match rows.next().map_err(|e| e.to_string())? {
        Some(row) => {
            let finding: String = row.get(0).map_err(|e| e.to_string())?;
            if finding == "ok" {
                Ok(())
            } else {
                Err(finding)
            }
        }
        None => Err("integrity_check returned no verdict".to_string()),
    }
}

/// What a candidate backup is worth as a restore source.
///
/// Deliberately not a bool: "older" and "newer" lead to opposite actions, and
/// only the reason string lets an operator act on a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateVerdict {
    /// The candidate is at exactly this build's schema.
    Acceptable,
    /// The candidate is behind this build; migrations re-apply forward.
    OlderButAcceptable,
    /// The candidate is ahead of this build — refused, it would brick the boot.
    NewerThanThisBuild,
    /// The candidate failed to open or failed `PRAGMA integrity_check`.
    Corrupt,
}

impl CandidateVerdict {
    /// Whether this verdict permits the candidate to replace the live database.
    pub fn is_restorable(self) -> bool {
        matches!(self, Self::Acceptable | Self::OlderButAcceptable)
    }
}

/// The verdict on a candidate plus the evidence behind it.
#[derive(Debug, Clone)]
pub struct CandidateReport {
    /// The typed decision.
    pub verdict: CandidateVerdict,
    /// Human-readable explanation of `verdict`.
    pub reason: String,
    /// Newest date-shaped id the candidate's `schema_migrations` carries.
    pub candidate_schema: Option<String>,
    /// Newest date-shaped id in this build's registry (the [`CandidatePolicy`] registry).
    pub build_schema: Option<String>,
}

impl CandidateReport {
    /// A refusal is an error the operator can read; an acceptance is not.
    ///
    /// # Errors
    ///
    /// Returns `PlatformError::Validation` naming the candidate and the reason
    /// when the verdict is not restorable.
    pub fn into_result(self, candidate: &Path) -> Result<Self, PlatformError> {
        if self.verdict.is_restorable() {
            Ok(self)
        } else {
            Err(PlatformError::Validation {
                field: "restore candidate",
                message: format!("refusing '{}': {}", candidate.display(), self.reason),
            })
        }
    }
}

/// The `YYYYMMDD` key of a date-shaped migration id, if it is date-shaped.
fn date_key(id: &str) -> Option<u32> {
    let prefix = id.get(..8)?;
    if prefix.bytes().all(|b| b.is_ascii_digit()) {
        prefix.parse().ok()
    } else {
        None
    }
}

/// The newest date-shaped id in `ids` — the schema level they represent.
#[doc(hidden)]
pub fn newest_dated_id<'a>(ids: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    ids.into_iter()
        .filter_map(|id| date_key(id).map(|key| (key, id)))
        .max_by_key(|(key, _)| *key)
        .map(|(_, id)| id)
}

/// This build's newest date-shaped migration id.
fn build_schema(registry: &[Migration]) -> Option<String> {
    newest_dated_id(registry.iter().map(|m| m.id)).map(str::to_string)
}

/// The migration ids a candidate has applied; empty when it has no
/// `schema_migrations` table (an un-migrated or non-kasir.mu file).
///
/// An ABSENT table and an UNREADABLE one are different verdicts. The absent
/// table is the documented oldest state and stays restorable; a table whose
/// rows cannot decode is a candidate this build cannot judge, so the error
/// propagates and `validate_candidate` refuses it. Collapsing the two here
/// let an undecodable id read as "no migrations applied" — the oldest,
/// restorable state — and a newer candidate could be written over the live
/// database (the boot-brick path the gate exists to close).
fn applied_migration_ids(conn: &Connection) -> Result<Vec<String>, PlatformError> {
    let has_table: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(Vec::new());
    }

    // Bounded read: fetch one row past the cap so an over-cap table is
    // detected without collecting it whole.
    let mut stmt = conn.prepare(&format!(
        "SELECT id FROM schema_migrations LIMIT {}",
        MAX_CANDIDATE_MIGRATION_ROWS + 1
    ))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let ids = rows.collect::<Result<Vec<_>, _>>()?;
    if ids.len() > MAX_CANDIDATE_MIGRATION_ROWS {
        return Err(PlatformError::Validation {
            field: "restore candidate",
            message: format!(
                "candidate carries more than {MAX_CANDIDATE_MIGRATION_ROWS}                  schema_migrations rows — not a backup this build can judge"
            ),
        });
    }
    Ok(ids)
}

/// Every genuine trigger above is a single `SELECT RAISE(ABORT, '<message>')`
/// guard. The name alone proves nothing: a candidate reusing an allowlisted
/// name on another table, or with a writing body, is planted schema that
/// would run against the live database after promotion, so the audit judges
/// the body shape too. Fail-closed on anything it cannot read as that shape.
fn trigger_body_is_raise_guard(sql: &str) -> bool {
    let upper = sql.to_ascii_uppercase();
    let normalized = upper.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized.split_once(" BEGIN ").is_some_and(|(_, rest)| {
        rest.trim().strip_suffix("END").is_some_and(|body| {
            let mut body = body.to_owned();
            body.retain(|c| !c.is_whitespace());
            body.strip_prefix("SELECTRAISE(ABORT,'")
                .and_then(|message| message.strip_suffix("');"))
                // One string literal only: an unescaped quote ends it early
                // and could let a second expression ride along.
                .is_some_and(|message| !message.replace("''", "").contains('\''))
        })
    })
}

/// One genuine trigger shape a candidate may carry:
/// `(trigger, table, timing + event, WHEN expression)`, with `None`
/// for a guard carrying no `WHEN` clause. The policy pins the whole
/// firing shape — timing, event (including the `UPDATE OF` column
/// list) and the exact `WHEN` expression, historical variants
/// included — not just name/table/body: a guard reusing an
/// allowlisted name with `WHEN 0`, a swapped event, a column-subset
/// `UPDATE OF`, an appended `AND 0`, or a case-shifted string literal
/// in the genuine `WHEN` never fires, so restoring it would silently
/// disable the guard, and forward migrations create triggers
/// `IF NOT EXISTS`, so nothing downstream re-arms it.
pub type AllowedTriggerShape<'a> = (&'a str, &'a str, &'a str, Option<&'a str>);

// This build's genuine trigger shapes and required core tables, moved
// here from kasirmu-core's shim on 2027-01-01 (core-ceiling / db-bucket
// extraction, no behaviour change): the allowlist is data for the shape
// matcher above, and keeping the two in one module is what stops the
// table and the matcher drifting apart. The shim still assembles the
// [`CandidatePolicy`] from its migration registry plus these tables.
const AUDIT_RETENTION_WHEN: &str = "NOT EXISTS ( SELECT 1 FROM settings \
    WHERE key = 'audit.retention_sweep_active' )";
const LOYALTY_WHEN_OLD: &str = "trim(NEW.name) = '' OR NEW.min_points < 0 \
    OR NEW.points_per_unit <= 0 OR NEW.earn_multiplier <= 0 \
    OR length(NEW.colour) <> 7 OR substr(NEW.colour, 1, 1) <> '#' \
    OR substr(NEW.colour, 2) GLOB '*[^0-9A-Fa-f]*'";
const LOYALTY_WHEN_NEW: &str = "trim(NEW.name) = '' OR NEW.min_points < 0 \
    OR NEW.points_per_unit <= 0 OR NEW.earn_multiplier_millionths <= 0 \
    OR length(NEW.colour) <> 7 OR substr(NEW.colour, 1, 1) <> '#' \
    OR substr(NEW.colour, 2) GLOB '*[^0-9A-Fa-f]*'";
const STOCK_WHEN: &str = "NEW.qty < 0 \
    AND EXISTS (SELECT 1 FROM workspace_inventory_locations w \
    WHERE w.location_id = NEW.location_id) \
    AND NOT EXISTS (SELECT 1 FROM workspace_inventory_locations w \
    WHERE w.location_id = NEW.location_id AND w.allow_negative_stock = 1)";
const ASSIGNMENT_SCOPE_WHEN: &str = "(NEW.scope_type = 'organization') != (NEW.scope_id IS NULL)";
/// Triggers this build's migrations create — the only triggers a genuine
/// backup can carry. Anything else was planted in the candidate file and
/// would run against the live database after promotion with no operator
/// action, so it refuses the candidate. Keep in step with
/// `crates/kasirmu-core/migrations/*.sql` (`CREATE TRIGGER`).
///
/// The allowlist pins the whole firing shape — timing, event (including the
/// `UPDATE OF` column list) and the exact `WHEN` expression, historical
/// variants included — not just name/table/body. A guard reusing an
/// allowlisted name with `WHEN 0`, a swapped event, a column-subset
/// `UPDATE OF`, an appended `AND 0`, or a case-shifted string literal in the
/// genuine `WHEN` never fires: restoring it would silently disable the
/// immutability/validation guard, and forward migrations create triggers
/// `IF NOT EXISTS`, so nothing downstream re-arms it. Exact-shape matching
/// is the only sound verdict here — whether an arbitrary `WHEN` is
/// equivalent to the genuine one is not decidable by inspection.
pub const ALLOWED_CANDIDATE_TRIGGERS: &[AllowedTriggerShape<'static>] = &[
    (
        "audit_log_immutable_delete",
        "audit_log",
        "BEFORE DELETE",
        None,
    ),
    (
        "audit_log_immutable_delete",
        "audit_log",
        "BEFORE DELETE",
        Some(AUDIT_RETENTION_WHEN),
    ),
    (
        "audit_log_immutable_update",
        "audit_log",
        "BEFORE UPDATE",
        None,
    ),
    (
        "loyalty_tiers_validate_insert",
        "loyalty_tiers",
        "BEFORE INSERT",
        Some(LOYALTY_WHEN_OLD),
    ),
    (
        "loyalty_tiers_validate_insert",
        "loyalty_tiers",
        "BEFORE INSERT",
        Some(LOYALTY_WHEN_NEW),
    ),
    (
        "loyalty_tiers_validate_update",
        "loyalty_tiers",
        "BEFORE UPDATE OF name, min_points, points_per_unit, earn_multiplier, colour",
        Some(LOYALTY_WHEN_OLD),
    ),
    (
        "loyalty_tiers_validate_update",
        "loyalty_tiers",
        "BEFORE UPDATE OF name, min_points, points_per_unit, earn_multiplier_millionths, colour",
        Some(LOYALTY_WHEN_NEW),
    ),
    (
        "stock_summary_qty_nonnegative_insert",
        "stock_summary",
        "BEFORE INSERT",
        Some(STOCK_WHEN),
    ),
    (
        "stock_summary_qty_nonnegative_update",
        "stock_summary",
        "BEFORE UPDATE",
        Some(STOCK_WHEN),
    ),
    (
        "trg_assignments_scope_id_pair",
        "assignments",
        "AFTER INSERT",
        Some(ASSIGNMENT_SCOPE_WHEN),
    ),
    (
        "trg_assignments_scope_id_pair_update",
        "assignments",
        "AFTER UPDATE OF scope_type, scope_id",
        Some(ASSIGNMENT_SCOPE_WHEN),
    ),
];

/// Core tables (and the columns restore/boot rely on) every genuine store
/// backup carries from the init migration onward.
pub const REQUIRED_CANDIDATE_TABLES: &[(&str, &[&str])] = &[
    ("settings", &["key", "value"]),
    ("users", &["id", "username", "pin_hash", "role_id"]),
];

/// Normalise trigger SQL for shape comparison: collapse whitespace and
/// uppercase everything EXCEPT single-quoted string literals. Literal case
/// is load-bearing — `NEW.scope_type = 'ORGANIZATION'` is a neutered guard,
/// not the genuine one — while keyword/identifier case is not.
fn normalize_trigger_sql(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut chars = sql.chars().peekable();
    let mut in_literal = false;
    let mut pending_space = false;
    while let Some(c) = chars.next() {
        if in_literal {
            out.push(c);
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    out.push(chars.next().expect("peeked quote")); // INVARIANT: peek() just returned Some('\''), so next() yields that quote
                } else {
                    in_literal = false;
                }
            }
            continue;
        }
        if c.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        if c == '\'' {
            in_literal = true;
            out.push(c);
        } else {
            out.extend(c.to_uppercase());
        }
    }
    out
}

/// Whether `sql` is exactly one of the genuine shapes the policy
/// allowlists for trigger `name` on `table`: same timing/event/`UPDATE OF` list and the
/// same `WHEN` expression (or its genuine absence). Anything the parser
/// cannot read as that shape fails closed.
fn trigger_shape_is_genuine(
    allowed: &[AllowedTriggerShape<'_>],
    name: &str,
    table: &str,
    sql: &str,
) -> bool {
    let shapes: Vec<&AllowedTriggerShape<'_>> = allowed
        .iter()
        .filter(|(n, t, _, _)| *n == name && t.eq_ignore_ascii_case(table))
        .collect();
    if shapes.is_empty() {
        return false;
    }
    let normalized = normalize_trigger_sql(sql);
    let Some(rest) = normalized.strip_prefix("CREATE TRIGGER ") else {
        return false;
    };
    let rest = rest.strip_prefix("IF NOT EXISTS ").unwrap_or(rest);
    let Some((trigger_name, rest)) = rest.split_once(' ') else {
        return false;
    };
    if !trigger_name.eq_ignore_ascii_case(name) {
        return false;
    }
    // Timing + event, up to the table the trigger is on. The genuine event
    // lists contain no ` ON `, so the first one is the separator.
    let Some((event, rest)) = rest.split_once(" ON ") else {
        return false;
    };
    let Some((trigger_table, rest)) = rest.split_once(' ') else {
        return false;
    };
    if !trigger_table.eq_ignore_ascii_case(table) {
        return false;
    }
    // Between the table and BEGIN: an optional FOR EACH ROW, then an
    // optional WHEN expression. A ` BEGIN ` inside a literal or subquery
    // splits early and the shape simply fails to match — fail closed.
    let header = match rest.split_once(" BEGIN ") {
        Some((header, _)) => header,
        None if rest.starts_with("BEGIN ") => "",
        None => return false,
    };
    let header = header.strip_prefix("FOR EACH ROW").unwrap_or(header).trim();
    let when = if header.is_empty() {
        None
    } else if let Some(expr) = header.strip_prefix("WHEN ") {
        Some(expr.trim())
    } else {
        return false;
    };
    shapes.iter().any(|(_, _, shape_event, shape_when)| {
        event == normalize_trigger_sql(shape_event)
            && when == shape_when.map(normalize_trigger_sql).as_deref()
    })
}

/// The app-specific facts a candidate is judged against.
///
/// kasirmu-core supplies its migration registry; the triggers its
/// migrations create ([`ALLOWED_CANDIDATE_TRIGGERS`]) and the core tables
/// (with the columns restore/boot rely on) every genuine backup carries
/// from the init migration onward ([`REQUIRED_CANDIDATE_TABLES`]) are
/// hosted in this module and named by the shim's policy.
/// `schema_migrations` is deliberately not a required table: its absence
/// is the documented oldest state, but a file without the core tables is
/// not a snapshot of any store.
#[derive(Clone, Copy)]
pub struct CandidatePolicy<'a> {
    /// This build's migration registry, in application order.
    pub registry: &'a [Migration],
    /// Genuine trigger shapes this build's migrations create — the only
    /// triggers a genuine backup can carry, judged by exact firing shape
    /// (see [`AllowedTriggerShape`]). Anything else was planted in the
    /// candidate file and would run against the live database after
    /// promotion with no operator action, so it refuses the candidate.
    pub allowed_triggers: &'a [AllowedTriggerShape<'a>],
    /// `(table, required columns)` pairs every genuine backup carries.
    pub required_tables: &'a [(&'a str, &'a [&'a str])],
}

/// Audit a candidate's schema shape: required core tables/columns present,
/// no unexpected triggers, no views (no migration creates one).
///
/// The caller must have set `PRAGMA trusted_schema = OFF` first so merely
/// inspecting the candidate cannot execute planted schema SQL.
fn audit_candidate_schema(conn: &Connection, policy: &CandidatePolicy<'_>) -> Result<(), String> {
    for (table, columns) in policy.required_tables {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .map_err(|e| format!("cannot inspect candidate table {table}: {e}"))?;
        let present: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("cannot inspect candidate table {table}: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("cannot inspect candidate table {table}: {e}"))?;
        if present.is_empty() {
            return Err(format!(
                "candidate is missing the core table {table} — not a backup snapshot of a store"
            ));
        }
        for column in *columns {
            if !present.iter().any(|c| c == column) {
                return Err(format!(
                    "candidate table {table} is missing the core column {column} — not a backup snapshot of a store"
                ));
            }
        }
    }
    let mut stmt = conn
        .prepare(&format!(
            "SELECT type, name, tbl_name, sql FROM sqlite_master \
             WHERE type IN ('trigger', 'view') AND name NOT LIKE 'sqlite_%' \
             ORDER BY type, name LIMIT {}",
            MAX_CANDIDATE_SCHEMA_OBJECTS + 1
        ))
        .map_err(|e| format!("cannot audit candidate triggers/views: {e}"))?;
    let objects: Vec<(String, String, String, Option<String>)> = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .map_err(|e| format!("cannot audit candidate triggers/views: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("cannot audit candidate triggers/views: {e}"))?;
    if objects.len() > MAX_CANDIDATE_SCHEMA_OBJECTS {
        return Err(format!(
            "candidate carries more than {MAX_CANDIDATE_SCHEMA_OBJECTS}              triggers/views — not a backup snapshot of a store"
        ));
    }
    for (kind, name, table, sql) in objects {
        let allowed = kind == "trigger"
            && sql.as_deref().is_some_and(|sql| {
                trigger_shape_is_genuine(policy.allowed_triggers, &name, &table, sql)
                    && trigger_body_is_raise_guard(sql)
            });
        if !allowed {
            return Err(format!(
                "candidate carries an unexpected {kind} '{name}' that no migration creates — refusing a planted schema object"
            ));
        }
    }
    Ok(())
}

/// Open `path` read-only and run `PRAGMA integrity_check` on it.
#[doc(hidden)]
pub fn verify_file(path: &Path) -> Result<(), PlatformError> {
    refuse_oversize_candidate(path).map_err(PlatformError::Internal)?;
    refuse_illegal_sqlite_header(path).map_err(PlatformError::Internal)?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| PlatformError::Internal(format!("cannot open '{}': {e}", path.display())))?;
    bound_candidate_connection(&conn);
    candidate_integrity(&conn).map_err(|e| {
        PlatformError::Internal(format!(
            "database corruption detected in '{}': {e}",
            path.display()
        ))
    })
}

/// Judge a candidate backup WITHOUT modifying anything.
///
/// Opens `path` read-only, runs `PRAGMA integrity_check`, and compares the
/// newest date-shaped `schema_migrations` id it carries against this build's
/// registry. A file that cannot be opened or fails the integrity check is
/// `CandidateVerdict::Corrupt`; a schema ahead of this build is
/// `CandidateVerdict::NewerThanThisBuild`. A file with no user tables at all
/// (zero-byte, or an empty SQLite database) is also `Corrupt`: it is not a
/// snapshot of any store.
///
/// Never writes, never deletes, never opens the live database. (SQLite
/// still creates `-wal`/`-shm` sidecars for a read-only open of a WAL-mode
/// candidate; any sidecar that did not exist before judging is removed
/// again, so the candidate's directory is left as it was found. A candidate
/// in a read-only directory can still be refused by that open — judging it
/// would need an immutable open, which must not ignore a real `-wal`.)
pub fn validate_candidate(path: &Path, policy: &CandidatePolicy<'_>) -> CandidateReport {
    let created_sidecars: Vec<PathBuf> = ["-wal", "-shm", "-journal"]
        .iter()
        .map(|extension| sidecar_path(path, extension))
        .filter(|sidecar| !sidecar.exists())
        .collect();
    let report = validate_candidate_inner(path, policy);
    for sidecar in created_sidecars {
        let _ = std::fs::remove_file(sidecar);
    }
    report
}

fn validate_candidate_inner(path: &Path, policy: &CandidatePolicy<'_>) -> CandidateReport {
    let build = build_schema(policy.registry);
    let report =
        |verdict: CandidateVerdict, reason: String, candidate: Option<String>| CandidateReport {
            verdict,
            reason,
            candidate_schema: candidate,
            build_schema: build.clone(),
        };

    if !path.is_file() {
        return report(
            CandidateVerdict::Corrupt,
            format!("'{}' is not a readable file", path.display()),
            None,
        );
    }
    if let Err(reason) = refuse_oversize_candidate(path) {
        return report(CandidateVerdict::Corrupt, reason, None);
    }
    if let Err(reason) = refuse_illegal_sqlite_header(path) {
        return report(CandidateVerdict::Corrupt, reason, None);
    }

    let ids = {
        let conn = match Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
            Ok(conn) => conn,
            Err(e) => {
                return report(
                    CandidateVerdict::Corrupt,
                    format!("cannot open '{}' read-only: {e}", path.display()),
                    None,
                );
            }
        };
        // Inspecting an untrusted candidate must not execute its schema SQL.
        let _ = conn.execute_batch("PRAGMA trusted_schema = OFF;");
        bound_candidate_connection(&conn);
        if let Err(e) = candidate_integrity(&conn) {
            return report(
                CandidateVerdict::Corrupt,
                format!("'{}' failed integrity_check: {e}", path.display()),
                None,
            );
        }
        // RESTORE-EMPTY-CANDIDATE-01: a zero-byte file (or any SQLite file with
        // no user tables at all) opens cleanly and answers ok to
        // `PRAGMA integrity_check`, so it used to fall into the "no applied
        // migrations — the oldest state" arm and replace a live store, which
        // the forward runner then rebuilt as a 84-migration empty database
        // (measured: 33 seeded sales -> 0, exit 0). A genuine pre-migration
        // snapshot still carries the store's pre-migration TABLES; a file with
        // no user table is not a backup of anything.
        let user_tables: i64 = match conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        ) {
            Ok(count) => count,
            Err(e) => {
                return report(
                    CandidateVerdict::Corrupt,
                    format!("cannot read '{}' schema: {e}", path.display()),
                    None,
                );
            }
        };
        if user_tables == 0 {
            return report(
                CandidateVerdict::Corrupt,
                format!(
                    "'{}' contains no tables — an empty database, not a backup snapshot of a store",
                    path.display()
                ),
                None,
            );
        }
        if let Err(reason) = audit_candidate_schema(&conn, policy) {
            return report(CandidateVerdict::Corrupt, reason, None);
        }
        match applied_migration_ids(&conn) {
            Ok(ids) => ids,
            Err(e) => {
                return report(
                    CandidateVerdict::Corrupt,
                    format!("cannot read '{}' schema_migrations: {e}", path.display()),
                    None,
                );
            }
        }
    };

    let candidate = newest_dated_id(ids.iter().map(String::as_str)).map(str::to_string);
    // G6.2 twin of the runner's downgrade guard: an unknown date-shaped id
    // dated at or after this build's newest is forward even when its date
    // EQUALS the build's (a same-day newer release). Comparing only the
    // candidate's newest date against the build's read that as "matches",
    // and restoring it would hand the boot path a schema it then refuses.
    if let Some(build_key) = build.as_deref().and_then(date_key) {
        let known: std::collections::HashSet<&str> = policy.registry.iter().map(|m| m.id).collect();
        let mut forward: Vec<&str> = ids
            .iter()
            .map(String::as_str)
            .filter(|id| !known.contains(id) && date_key(id).is_some_and(|key| key >= build_key))
            .collect();
        forward.sort_unstable();
        if let Some(first) = forward.first() {
            return report(
                CandidateVerdict::NewerThanThisBuild,
                format!(
                    "candidate carries migration {first}, which is newer than this build's {} \
                     — this build cannot run it",
                    build.as_deref().unwrap_or("?")
                ),
                Some((*first).to_string()),
            );
        }
    }
    match (
        candidate.as_deref().and_then(date_key),
        build.as_deref().and_then(date_key),
    ) {
        (Some(candidate_key), Some(build_key)) if candidate_key > build_key => report(
            CandidateVerdict::NewerThanThisBuild,
            format!(
                "candidate schema {} is newer than this build's {} — this build cannot run it",
                candidate.as_deref().unwrap_or("?"),
                build.as_deref().unwrap_or("?")
            ),
            candidate,
        ),
        (Some(candidate_key), Some(build_key)) if candidate_key < build_key => report(
            CandidateVerdict::OlderButAcceptable,
            format!(
                "candidate schema {} is older than this build's {} — migrations re-apply forward",
                candidate.as_deref().unwrap_or("?"),
                build.as_deref().unwrap_or("?")
            ),
            candidate,
        ),
        (Some(_), Some(_)) => report(
            CandidateVerdict::Acceptable,
            format!(
                "candidate schema matches this build ({})",
                build.as_deref().unwrap_or("?")
            ),
            candidate,
        ),
        (None, _) => report(
            CandidateVerdict::OlderButAcceptable,
            "candidate carries no applied migrations — the oldest state, brought forward by migrations"
                .to_string(),
            candidate,
        ),
        (Some(_), None) => report(
            CandidateVerdict::Acceptable,
            "this build's registry carries no date-shaped migration id to compare against"
                .to_string(),
            candidate,
        ),
    }
}

/// SHA-256 (lowercase hex) of a candidate file, streamed.
///
/// The restore request pins this at prepare time and the boot path verifies
/// it before promotion, so swapping the candidate file between the
/// operator's confirmation and the reboot refuses instead of promoting a
/// database nobody confirmed (prepare/boot TOCTOU).
pub fn candidate_sha256(path: &Path) -> Result<String, PlatformError> {
    use sha2::Digest;
    refuse_oversize_candidate(path).map_err(|reason| PlatformError::Validation {
        field: "restore candidate",
        message: reason,
    })?;
    let mut file = std::fs::File::open(path).map_err(|e| {
        PlatformError::Internal(format!(
            "cannot open candidate '{}' to hash it: {e}",
            path.display()
        ))
    })?;
    let mut hasher = sha2::Sha256::new();
    // sha2 0.11 dropped the io::Write impl; stream through Digest::update.
    let mut buf = [0u8; 8192];
    loop {
        use std::io::Read as _;
        let n = file.read(&mut buf).map_err(|e| {
            PlatformError::Internal(format!(
                "cannot read candidate '{}' to hash it: {e}",
                path.display()
            ))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Copy the live database to `snapshot` as ONE complete, integrity-checked file.
///
/// Why not `std::fs::copy`: production stores run with `PRAGMA journal_mode =
/// WAL` (platform/core database manager and pool), so the newest committed
/// transactions can live in the `<db>-wal` sidecar until a checkpoint folds
/// them into the main file. A byte copy of the main file therefore captures the
/// last CHECKPOINT, not the last commit -- and `restore_from` deletes the
/// sidecar a few lines later, so the difference is destroyed rather than merely
/// mislaid. The snapshot is the rollback source AND the operator recovery
/// point, so it has to be the whole database.
///
/// The write goes through a temporary file beside `snapshot` and is verified
/// before it is renamed into place, so a failed snapshot never leaves a
/// half-written file where the previous good one was.
///
/// ADR-87 D5 note: this snapshot is deliberately NOT stripped of
/// `api_keys`. It is the local rollback source beside the live
/// database (owner-only, same directory), not an export; stripping
/// it would destroy the install's keys on a FAILED restore attempt.
/// The transplant door is closed where it matters — restoring FROM
/// this snapshot goes through `restore_from`, which wipes the
/// staged copy before promotion.
///
/// Degradation is deliberate: a live file SQLite cannot read at all
/// (SQLITE_NOTADB -- the corrupt database that is usually WHY someone is
/// restoring) is copied byte for byte, because refusing to restore a corrupt
/// database would strand exactly the merchant this path exists for. Every other
/// failure (busy, disk full, permissions) aborts the restore before anything is
/// touched: a snapshot that silently omits committed rows is worse than a
/// refused restore.
#[doc(hidden)]
pub fn snapshot_live_database(db_path: &Path, snapshot: &Path) -> Result<(), PlatformError> {
    if snapshot.exists() && !snapshot.is_file() {
        return Err(PlatformError::Internal(format!(
            "the pre-restore snapshot path '{}' exists and is not a file",
            snapshot.display()
        )));
    }
    let temporary = temp_sibling(snapshot, "tmp");

    let staged = match copy_through_wal(db_path, &temporary) {
        Ok(()) => match verify_file(&temporary) {
            Ok(()) => Ok(()),
            // The backup API produced a file that cannot pass integrity_check,
            // which means the SOURCE was already damaged. Preserve its bytes
            // instead of refusing the restore.
            Err(_) => copy_bytes(db_path, &temporary),
        },
        Err(e) if is_not_a_database(&e) => copy_bytes(db_path, &temporary),
        Err(e) => Err(PlatformError::Internal(format!(
            "failed to snapshot the live database '{}' through its write-ahead log: {e}",
            db_path.display()
        ))),
    };

    if let Err(e) = staged {
        let _ = std::fs::remove_file(&temporary);
        remove_sidecars(&temporary);
        return Err(e);
    }
    // The verify open left temp sidecars beside the staged snapshot; renaming
    // only the main file into place would strand them in the store's directory.
    remove_sidecars(&temporary);
    // Owner-only before promotion; rename preserves the mode.
    if let Err(e) = crate::file_hardening::harden_file(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(PlatformError::Internal(format!(
            "failed to harden pre-restore snapshot permissions: {e}"
        )));
    }
    std::fs::rename(&temporary, snapshot).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        remove_sidecars(&temporary);
        PlatformError::Internal(format!(
            "failed to move the pre-restore snapshot into place at '{}': {e}",
            snapshot.display()
        ))
    })
}

/// Copy the live database through its write-ahead log into `destination`.
///
/// Returns the raw SQLite error so the caller can tell "this file is not a
/// database" (degrade to a byte copy) apart from every other failure.
fn copy_through_wal(db_path: &Path, destination: &Path) -> Result<(), rusqlite::Error> {
    // Read-only: staging a candidate (or snapshotting the live database)
    // must not checkpoint or otherwise modify the source file.
    let source = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut sink = Connection::open(destination)?;
    {
        let backup = rusqlite::backup::Backup::new(&source, &mut sink)?;
        backup.run_to_completion(512, std::time::Duration::from_millis(10), None)?;
    }
    drop(sink); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
}

/// Whether a SQLite error means the live file is not a database at all.
fn is_not_a_database(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(inner, _)
            if inner.code == rusqlite::ErrorCode::NotADatabase
    )
}

/// Preserve the live file byte for byte, for a database SQLite cannot read.
fn copy_bytes(db_path: &Path, destination: &Path) -> Result<(), PlatformError> {
    std::fs::copy(db_path, destination)
        .map(|_| ())
        .map_err(|e| {
            PlatformError::Internal(format!(
                "failed to copy the live database '{}' byte for byte: {e}",
                db_path.display()
            ))
        })
}

/// Path of the pre-restore snapshot for a live database.
pub fn pre_restore_snapshot_path(db_path: &Path) -> PathBuf {
    sibling_with_suffix(db_path, PRE_RESTORE_SUFFIX)
}

/// `path`'s file name with `suffix` appended, in the same directory.
fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}{suffix}"))
}

/// Whether two paths name the same file on disk.
///
/// `candidate == db_path` is a string comparison: `live.db` and `./live.db`
/// passed it and then the restore proceeded against the live database itself.
/// Canonicalize both sides when they exist; otherwise compare the canonical
/// parent plus the file name, so a relative spelling of an existing file is
/// still recognised. A hard link is the same file under a second name whose
/// canonical path differs, so on Unix the device+inode pair decides first:
/// restoring a hard-linked alias of the live database staged the main file
/// without the live `-wal` (the alias has its own sidecar names) and then
/// deleted that WAL, silently rolling the store back to its last checkpoint.
/// A path that cannot be resolved falls back to the plain textual equality
/// the caller would have used.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b))
            && ma.dev() == mb.dev()
            && ma.ino() == mb.ino()
        {
            return true;
        }
    }
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca == cb;
    }
    let canon_dir = |p: &Path| {
        let parent = p
            .parent()
            .filter(|q| !q.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::canonicalize(parent)
            .ok()
            .map(|d| (d, p.file_name().map(std::ffi::OsStr::to_os_string)))
    };
    match (canon_dir(a), canon_dir(b)) {
        (Some((da, na)), Some((db, nb))) => da == db && na == nb,
        _ => false,
    }
}

/// Whether `path` names the live database file or one of its `-wal` / `-shm`
/// sidecars.
///
/// A sidecar belongs to the live store just as much as the main file: writing
/// a backup or an exported package over `live.db-wal` replaced the write-ahead
/// log with a full SQLite database / encrypted package while the connection was
/// still open on the store, and the command reported success. Every output lane
/// that must not target its own source asks this one predicate.
pub fn path_targets_live_database(live_db: &Path, path: &Path) -> bool {
    if same_file(live_db, path) {
        return true;
    }
    ["-wal", "-shm"]
        .iter()
        .any(|extension| same_file(&sidecar_path(live_db, extension), path))
}

/// Path of a sidecar (`-wal` / `-shm`) belonging to a database file.
#[doc(hidden)]
pub fn sidecar_path(db_path: &Path, extension: &str) -> PathBuf {
    sibling_with_suffix(db_path, extension)
}

/// Remove the `-wal` / `-shm` companions a WAL open leaves beside a staged or
/// temporary database file.
///
/// `verify_file` opens read-only, but SQLite still creates the sidecars for a
/// WAL-mode file. Renaming only the main file into place used to leave
/// `.restore-<uuid>-shm`/`-wal` and `.pre-restore.db.tmp-<uuid>-shm`/`-wal`
/// behind on every successful restore. Best effort: a missing sidecar is fine,
/// and a file that cannot be removed is not worth failing the recovery over.
fn remove_sidecars(db_path: &Path) {
    for extension in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar_path(db_path, extension));
    }
}

/// Validate `candidate`, then swap it over `db_path` atomically.
///
/// The order is load-bearing:
/// 1. `validate_candidate` — nothing is touched when the candidate is refused;
/// 2. the candidate is copied to a temporary file in the live database's OWN
///    directory and verified, so a truncated copy is never promoted — staged
///    BEFORE the snapshot, because the candidate may BE the pre-restore
///    snapshot (the undo path) and step 3 writes to that very path;
/// 3. the live database is copied through its write-ahead log to
///    `<db>.pre-restore.db` (the rollback source) — a plain file copy would
///    capture the last checkpoint, not the last commit, and step 4 then deletes
///    the sidecar holding those commits;
/// 4. the `-wal` / `-shm` sidecars are deleted — a hot WAL would otherwise win
///    the next open and resurrect pre-restore data (CLI-4);
/// 5. that temporary file is renamed over the live path — same-filesystem and
///    atomic — and the result is re-verified.
///
/// Any failure from step 5 on ATTEMPTS to restore the live path from the
/// snapshot (or removes it, when there was no live database to begin with) and
/// returns the error.
///
/// MSL-25: the rollback is an attempt, and the returned message says which
/// outcome it had. It previously discarded the copy's `Result` and always
/// claimed "left intact", so an operator whose rollback failed was told their
/// data was safe while it was not. The failure message now names the
/// pre-restore snapshot, because restoring it by hand is the caller's next
/// step.
///
/// # Errors
///
/// Returns `PlatformError::Validation` when the candidate is refused, and a typed
/// I/O error when the snapshot, the copy, the rename or the re-verify fails.
pub fn restore_from(
    candidate: &Path,
    db_path: &Path,
    policy: &CandidatePolicy<'_>,
) -> Result<CandidateReport, PlatformError> {
    let report = validate_candidate(candidate, policy).into_result(candidate)?;

    // Same file, not just same spelling: `--db live.db restore -i ./live.db`
    // passed the string comparison below, then snapshotted the live database
    // to `live.db.pre-restore.db`, deleted its sidecars and renamed a copy of
    // itself over itself — a restore that destroys the WAL and only survives
    // by accident when the checkpoint was complete. Resolve both paths and
    // compare their parents + names when the candidate does not yet exist
    // (it must exist here, validate_candidate accepted it).
    if same_file(candidate, db_path) {
        return Err(PlatformError::Validation {
            field: "restore candidate",
            message: format!(
                "candidate and destination are the same file ('{}'); restore needs a different backup file",
                db_path.display()
            ),
        });
    }

    let had_live = db_path.exists();
    let snapshot = pre_restore_snapshot_path(db_path);

    // 2. Stage and verify the candidate beside the live database BEFORE the
    //    snapshot is taken. The candidate may be the pre-restore snapshot
    //    itself — restoring it is the undo path — and the snapshot step
    //    writes to that path, so staging afterwards copied the just-written
    //    snapshot of the live database over itself: success was reported,
    //    nothing was restored, and the undo copy was destroyed.
    let temporary = temp_sibling(db_path, "restore");
    let staged = (|| -> Result<(), PlatformError> {
        // Through the WAL, like the snapshot in step 3: a candidate from a
        // crashed terminal may hold its newest commits only in its -wal
        // sidecar, which validation judged but a byte copy of the main file
        // would silently drop, restoring the last checkpoint instead.
        // ADR-87 D5: the staged copy is stripped of named API keys
        // as it is made. The candidate may be a transplant (another
        // install's database, an old backup from before snapshots
        // were stripped); its hashes must not authenticate here.
        // The candidate file itself is untouched, and a candidate
        // without the table (pre-api_keys backup) strips to zero.
        super::copy_stripped(candidate, &temporary).map_err(|e| {
            PlatformError::Internal(format!(
                "failed to stage the candidate '{}' at '{}': {e}",
                candidate.display(),
                temporary.display()
            ))
        })?;
        // The backup API creates the staged file with default permissions;
        // owner-only before it can be renamed over the live database.
        crate::file_hardening::harden_file(&temporary).map_err(|e| {
            PlatformError::Internal(format!(
                "failed to harden staged candidate permissions: {e}"
            ))
        })?;
        verify_file(&temporary).map_err(|e| {
            PlatformError::Internal(format!(
                "the staged candidate at '{}' is not integrity-clean: {e}",
                temporary.display()
            ))
        })
    })();
    if let Err(e) = staged {
        let _ = std::fs::remove_file(&temporary);
        remove_sidecars(&temporary);
        return Err(e);
    }

    // 3+4. Snapshot the live database, then delete its sidecars. The snapshot
    //    goes through the write-ahead log: a crash leaves committed frames in
    //    the -wal sidecar, and deleting that sidecar next would destroy them,
    //    so a plain file copy would capture the last CHECKPOINT instead of
    //    the last commit and the rollback source (and the operator recovery
    //    point) would be stale. On failure the staged candidate is removed
    //    and the live database is left as it was.
    let prepared = (|| -> Result<(), PlatformError> {
        if had_live {
            snapshot_live_database(db_path, &snapshot)?;
        }
        for extension in ["-wal", "-shm"] {
            let sidecar = sidecar_path(db_path, extension);
            if !sidecar.exists() {
                continue;
            }
            std::fs::remove_file(&sidecar).map_err(|e| {
                PlatformError::Internal(format!(
                    "failed to remove the sidecar '{}' before restoring: {e}",
                    sidecar.display()
                ))
            })?;
        }
        Ok(())
    })();
    if let Err(e) = prepared {
        let _ = std::fs::remove_file(&temporary);
        remove_sidecars(&temporary);
        return Err(e);
    }

    // 5. Rename the verified staged candidate over the live path and
    //    re-verify the database now there.
    let swapped = (|| -> Result<(), PlatformError> {
        remove_sidecars(&temporary);
        std::fs::rename(&temporary, db_path).map_err(|e| {
            PlatformError::Internal(format!(
                "failed to move the verified candidate into place at '{}': {e}",
                db_path.display()
            ))
        })?;
        verify_file(db_path).map_err(|e| {
            PlatformError::Internal(format!(
                "the restored database at '{}' failed re-verification: {e}",
                db_path.display()
            ))
        })
    })();

    match swapped {
        Ok(()) => Ok(report),
        Err(e) => {
            let _ = std::fs::remove_file(&temporary);
            remove_sidecars(&temporary);

            // MSL-25: the rollback's OUTCOME decides the MESSAGE, not just the
            // state. This used to discard the copy's Result and always report
            // "restore rolled back, ... left intact", so a failed rollback told
            // the operator their data was safe at the exact moment it was not --
            // the worst untruth available during a restore, because it stops them
            // reaching for the snapshot they would need.
            let rollback = rollback_restore(&snapshot, db_path, had_live);

            Err(PlatformError::Internal(match rollback {
                Ok(()) if had_live => format!(
                    "restore rolled back, '{}' left intact: {e}",
                    db_path.display()
                ),
                Ok(()) => format!(
                    "restore rolled back, '{}' removed as it was before: {e}",
                    db_path.display()
                ),
                // Fail LOUDLY and name the snapshot: the operator's next step is
                // to restore it by hand, so the message must say so.
                Err(rollback_err) => format!(
                    "restore FAILED and the automatic rollback ALSO failed; '{}' is NOT \
                     intact. {rollback_err}. The original content is in the pre-restore \
                     snapshot. Original error: {e}",
                    db_path.display()
                ),
            }))
        }
    }
}

/// Put the pre-restore snapshot back (or restore absence) after a failed swap.
///
/// Never a copy over the live path in place: that truncates through any
/// hard-link alias of the swapped-in file, leaves a torn database if it dies
/// mid-copy, and pairs the restored main file with the failed candidate's
/// `-wal`/`-shm` verify sidecars, whose frames the next boot would apply to
/// the wrong database. Stage beside the live path, clear the sidecars, and
/// rename over it, like every other promotion in this file. The snapshot is
/// copied byte for byte, never verified: it may legitimately hold the corrupt
/// bytes that were the reason for restoring in the first place.
#[doc(hidden)]
pub fn rollback_restore(snapshot: &Path, db_path: &Path, had_live: bool) -> Result<(), String> {
    let fail = |e: std::io::Error| {
        format!(
            "the pre-restore snapshot '{}' could NOT be put back ({e})",
            snapshot.display()
        )
    };
    if !had_live {
        let removed = std::fs::remove_file(db_path).or_else(|e| {
            (e.kind() == std::io::ErrorKind::NotFound)
                .then_some(())
                .ok_or(e)
        });
        remove_sidecars(db_path);
        return removed.map_err(|e| {
            format!(
                "the partially-written database at '{}' could NOT be removed ({e})",
                db_path.display()
            )
        });
    }
    let temporary = temp_sibling(db_path, "rollback");
    let staged = std::fs::copy(snapshot, &temporary).and_then(|_| {
        crate::file_hardening::harden_file(&temporary)
            .map_err(|e| std::io::Error::other(e.to_string()))
    });
    if let Err(e) = staged {
        let _ = std::fs::remove_file(&temporary);
        return Err(fail(e));
    }
    remove_sidecars(db_path);
    std::fs::rename(&temporary, db_path).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        fail(e)
    })
}

/// A uniquely-named temporary sibling of `path`, for stage-then-rename writes
/// in the live database's own directory (same filesystem, so rename is atomic).
fn temp_sibling(path: &Path, tag: &str) -> PathBuf {
    sibling_with_suffix(path, &format!(".{tag}-{}", uuid::Uuid::now_v7()))
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
