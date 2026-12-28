//! Data-management path policy: backup-target derivation, output-path
//! containment/protection, the export-arm grammar and the export date
//! window.
//!
//! Moved verbatim from kasirmu-bridge (`data/helpers.rs`, which keeps
//! re-exports and error-converting wrappers at the old path) in the
//! bridge-size extraction: everything here is `std` path/filesystem
//! logic plus `chrono` date parsing, with no bridge or core types.
//! Refusals keep their two arms distinct in [`DataPathError`] —
//! `Invalid` for a caller-named path or argument the policy refuses,
//! `Internal` for traversal and mid-write device faults — and the
//! bridge maps each arm onto the same-named `BridgeError` variant, so
//! the wire shape is unchanged.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;

/// A data-path policy refusal, in the two arms the bridge wire shape
/// distinguishes. Collapsing these into one validation error would
/// reclassify traversal and mid-write faults (both `Internal`) as
/// caller errors, so the arms travel with the moved helpers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DataPathError {
    /// Invalid request/argument: the named path or export argument is refused.
    #[error("invalid request: {0}")]
    Invalid(String),
    /// Internal fault: traversal, or a device fault mid-write.
    #[error("internal error: {0}")]
    Internal(String),
}

/// How many snapshot generations a single destination path keeps, the
/// destination itself included.
///
/// Generation 0 is the destination (`<db>.backup.db`); generations 1 and 2
/// are its siblings `<db>.backup.1.db` / `<db>.backup.2.db`, so three good
/// snapshots exist at any moment. C8: a backup that fails at any point
/// leaves the destination untouched, so the previous good snapshot is always
/// one of them. The in-app restore slice (decision D5) reads these.
///
/// Defined here because [`protected_db_paths`] must enumerate exactly
/// these generations and this crate sits below kasirmu-core, which
/// re-exports the constant at its old path (`kasirmu_core::db`).
pub const BACKUP_GENERATIONS: usize = 3;

/// Derive the default backup target from the live database path.
///
/// The shell supplies `db_path` (the one AppState value this module cannot
/// reach); the derivation itself — swap the extension for `backup.db` and render
/// it — is the original `default_backup_path` body, unchanged.
pub fn default_backup_path(db_path: &Path) -> String {
    let mut path = db_path.to_path_buf();
    path.set_extension("backup.db");
    path.display().to_string()
}

/// C-1: Reject path traversal — ensure the path does not contain `..`
/// segments that could escape the intended directory boundary.
pub fn validate_contained_path(path: &str) -> Result<(), DataPathError> {
    let p = std::path::Path::new(path);
    for component in p.components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(DataPathError::Internal(format!(
                "path traversal rejected: '..' not allowed in '{path}'"
            )));
        }
    }
    Ok(())
}

/// BR-S1 output-path policy for caller-named files (export package,
/// diagnostics zip): the target must be NEW. An existing file, a symlink
/// (even dangling), or a protected path is refused, so a caller-named
/// output can never truncate the live database, its sidecars, a backup
/// generation, or any other file already on disk. Protected paths are
/// refused by name even when they do not exist yet — a `-wal` that SQLite
/// has not created is still the database's, not the export's.
pub fn validate_new_output_path(path: &str, protected: &[PathBuf]) -> Result<(), DataPathError> {
    validate_contained_path(path)?;
    let target = Path::new(path);
    if std::fs::symlink_metadata(target).is_ok() {
        return Err(DataPathError::Invalid(format!(
            "output path '{path}' already exists; choose a new file name"
        )));
    }
    let resolved = resolve_lexical(target);
    for guard in protected {
        if resolved == resolve_lexical(guard) {
            return Err(DataPathError::Invalid(format!(
                "output path '{path}' is a protected database file; choose another location"
            )));
        }
    }
    Ok(())
}

/// The overwrite-tolerant arm for the tablet backup cache target, whose
/// fixed cache name may legitimately hold a leftover from a failed copy:
/// `..` and symlinks are still refused, an existing regular file may be
/// replaced by the backup snapshot.
pub fn validate_overwrite_output_path(path: &str) -> Result<(), DataPathError> {
    validate_contained_path(path)?;
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(DataPathError::Invalid(format!(
            "output path '{path}' is a symlink; choose a real file location"
        )));
    }
    Ok(())
}

/// Absolute form for comparison: canonical parent (resolving symlinked
/// directories) plus the final name, falling back to the lexical absolute
/// path when the parent does not exist yet.
pub fn resolve_lexical(path: &Path) -> PathBuf {
    resolve_lexical_from(path, std::env::current_dir())
}

/// [`resolve_lexical`] with the working-directory reading supplied,
/// so the unreadable-cwd fallback is reachable from a test (the
/// same seam shape `bootstrap_owner_at` uses for its clock). A
/// relative path with no readable cwd stays relative: inventing a
/// base directory would resolve the protected-path comparison
/// against a directory the caller never named.
pub fn resolve_lexical_from(path: &Path, cwd: std::io::Result<PathBuf>) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };
    match (absolute.parent(), absolute.file_name()) {
        (Some(parent), Some(name)) => match std::fs::canonicalize(parent) {
            Ok(canon) => canon.join(name),
            Err(_) => absolute,
        },
        _ => absolute,
    }
}

/// Every file that belongs to a live database at `db_path`: the database,
/// its journal sidecars, and the backup generations beside it
/// (`<db>.backup.db`, `<db>.backup.1.db`, ... — the naming
/// kasirmu-bridge's `data/restore.rs` mirrors from kasirmu-core).
pub fn protected_db_paths(db_path: &Path) -> Vec<PathBuf> {
    let mut paths = vec![db_path.to_path_buf()];
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = db_path.as_os_str().to_os_string();
        sidecar.push(suffix);
        paths.push(PathBuf::from(sidecar));
    }
    for generation in 0..BACKUP_GENERATIONS {
        let mut path = db_path.to_path_buf();
        path.set_extension("backup.db");
        if generation > 0 {
            // generation n is `<db>.backup.n.db`: number before extension
            path = db_path.to_path_buf();
            path.set_extension(format!("backup.{generation}.db"));
        }
        paths.push(path);
    }
    paths
}

/// Write `bytes` to a NEW file only (`create_new`): the race-free half of
/// [`validate_new_output_path`], so a file appearing between validation
/// and write is refused rather than truncated.
pub fn write_new_file(path: &str, bytes: &[u8]) -> Result<(), DataPathError> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| DataPathError::Invalid(format!("creating output file '{path}': {e}")))?;
    write_new_file_to(path, file, bytes)
}

/// The write itself, over any writer: a mid-write fault (a full
/// disk is the production shape) refuses as `Internal` naming the
/// output, never as the `Invalid` the create arm uses — the path
/// was fine, the device was not. Split from the create door so the
/// fault is schedulable in a fixture.
pub fn write_new_file_to(
    path: &str,
    mut writer: impl Write,
    bytes: &[u8],
) -> Result<(), DataPathError> {
    writer
        .write_all(bytes)
        .map_err(|e| DataPathError::Internal(format!("writing output file '{path}': {e}")))
}

/// Render a byte count in the largest unit (B/KB/MB/GB) it reaches, one decimal.
// Display-only: precision loss past 2^52 bytes cannot move the one
// decimal place this renders.
#[allow(clippy::cast_precision_loss)]
pub fn human_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;
    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }
    format!("{:.1} {}", size, UNITS[unit_idx])
}

/// The arms a `.kasirpkg` export can carry, in package order.
///
/// One list, read twice: [`resolve_export_types`] filters it to decide which arms
/// the command selects, and `data_types` in the wire result is built from it in
/// exactly this order, so the reported order never depends on the caller's
/// spelling. The wildcard `all` names no arm and is therefore not a member.
pub const EXPORT_ARMS: [&str; 6] = [
    "products",
    "categories",
    "sales",
    "customers",
    "users",
    "settings",
];

/// Resolve the `types` argument of an export (BRIDGE-EXPORT-TYPES-UNKNOWN-01).
///
/// `Ok(None)` is the wildcard — an absent argument, or one whose only token is
/// `all`. `Ok(Some(arms))` is an explicit selection, canonically ordered by
/// [`EXPORT_ARMS`] rather than by the caller's spelling.
///
/// A token that names no arm is an `Invalid` REFUSAL. The retired matcher was a
/// per-arm `any(|t| t == name)`, so any token that named nothing simply matched
/// nothing: the export omitted the collection the caller asked for, wrote a
/// package that looked complete, and returned success beside it. The CLI twin
/// refuses the same class in `crates/kasirmu-cli/src/commands/kasirpkg.rs`
/// (CLI-EXPORT-TYPES-UNKNOWN-01, 2026-12-22); this is the bridge-scoped mirror
/// that finding recorded as its follow-up.
///
/// The grammar matches the CLI's on purpose, so a caller can move between the two
/// lanes: each element may carry a comma-separated list, and case plus
/// surrounding whitespace are ignored. An empty token (`""`, or the tail of
/// `"products,"`) is refused rather than skipped — skipping is precisely the
/// silent-omission behaviour this function exists to remove.
pub fn resolve_export_types(types: &[String]) -> Result<Option<Vec<String>>, DataPathError> {
    if types.is_empty() {
        return Ok(None);
    }
    let mut tokens: Vec<String> = Vec::new();
    for element in types {
        for part in element.split(',') {
            tokens.push(part.trim().to_ascii_lowercase());
        }
    }
    // `all` is a wildcard only on its own, exactly as the CLI accepts it: mixed
    // with named arms it names no arm, so it falls through to the refusal below
    // instead of silently widening a request that also asked to narrow.
    if tokens.len() == 1 && tokens[0] == "all" {
        return Ok(None);
    }
    let unknown: Vec<&str> = tokens
        .iter()
        .filter(|token| !EXPORT_ARMS.contains(&token.as_str()))
        .map(|token| {
            if token.is_empty() {
                "<empty>"
            } else {
                token.as_str()
            }
        })
        .collect();
    if !unknown.is_empty() {
        return Err(DataPathError::Invalid(format!(
            "unknown export type(s): {}; accepted types: all, {}",
            unknown.join(", "),
            EXPORT_ARMS.join(", ")
        )));
    }
    Ok(Some(
        EXPORT_ARMS
            .iter()
            .filter(|arm| tokens.iter().any(|token| token.as_str() == **arm))
            .map(|arm| (*arm).to_string())
            .collect(),
    ))
}

/// The inclusive day window an export may be restricted to (BR-C3).
///
/// Both ends are `NaiveDate`s, not the caller's strings, so the comparison in
/// [`created_at_in_window`] can never quietly compare a calendar day against a
/// full timestamp: the parse happens once, at the boundary, and a bad bound is
/// REFUSED there rather than discovered per row.
#[derive(Debug)]
pub struct ExportDateWindow {
    /// Earliest day kept, inclusive. `None` leaves the start unbounded.
    pub from: Option<NaiveDate>,
    /// Latest day kept, inclusive. `None` leaves the end unbounded.
    pub to: Option<NaiveDate>,
}

/// The only accepted bound shape. `Sales.created_at` is stored as RFC-3339
/// text whose first ten characters are exactly this, which is what makes the
/// prefix compare in [`created_at_in_window`] a date compare.
const EXPORT_DATE_FORM: &str = "%Y-%m-%d";

/// Build the optional export window from the two wire arguments.
///
/// Returns `Ok(None)` when neither bound is present, so an ordinary export takes
/// exactly the path it took before this window existed. Any present bound must
/// parse as `YYYY-MM-DD`; a malformed one is an `Invalid` error rather than a
/// silently dropped filter, because "ignore the bound I cannot read" is the
/// defect this window closes. An inverted window is refused too — it can only
/// produce an empty package while the caller believes it asked for a slice.
pub fn export_date_window(
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Option<ExportDateWindow>, DataPathError> {
    if from.is_none() && to.is_none() {
        return Ok(None);
    }
    let parse = |raw: &str, field: &str| -> Result<NaiveDate, DataPathError> {
        NaiveDate::parse_from_str(raw.trim(), EXPORT_DATE_FORM).map_err(|_| {
            DataPathError::Invalid(format!(
                "{field} must be a calendar date in YYYY-MM-DD form, got {raw:?}"
            ))
        })
    };
    let from = from.map(|raw| parse(raw, "date_from")).transpose()?;
    let to = to.map(|raw| parse(raw, "date_to")).transpose()?;
    if let (Some(start), Some(end)) = (from, to)
        && start > end
    {
        return Err(DataPathError::Invalid(format!(
            "date_from ({start}) is after date_to ({end}), so the export window is empty"
        )));
    }
    Ok(Some(ExportDateWindow { from, to }))
}

/// Does a sale's `created_at` fall inside `window`?
///
/// `created_at` is RFC-3339 text (`2026-01-15T10:23:45Z`), so its first ten
/// characters are the calendar day and comparing that prefix as a day is exact —
/// no timezone arithmetic, and no assumption that the caller's bound carries a
/// time of day. Both ends are INCLUSIVE: `date_to` names the last day kept, which
/// is what a merchant reading "to 31 January" expects; a naive string compare
/// would instead drop every sale on that day.
///
/// A timestamp too short to carry a day is KEPT. That is the conservative
/// direction on purpose: this filter's failure mode is an export that quietly
/// omits rows, and a row the operator can see in the package is a bug report, one
/// that never arrived is not.
pub fn created_at_in_window(created_at: &str, window: &ExportDateWindow) -> bool {
    if window.from.is_none() && window.to.is_none() {
        return true;
    }
    let day = created_at
        .get(..10)
        .and_then(|prefix| NaiveDate::parse_from_str(prefix, EXPORT_DATE_FORM).ok());
    let Some(day) = day else {
        return true;
    };
    window.from.is_none_or(|start| day >= start) && window.to.is_none_or(|end| day <= end)
}

#[cfg(test)]
#[path = "data_paths_tests.rs"]
mod tests;
