//! Restore-candidate validation and the atomic restore swap (C8, slice S2).
//!
//! The implementation lives in `platform_core::database::recovery` since
//! 2026-12-30 (core-ceiling / db-bucket extraction); this module supplies
//! the app-specific [`CandidatePolicy`](platform_core::database::recovery::CandidatePolicy)
//! facts — this build's migration
//! registry, the triggers its migrations create, and the core tables every
//! genuine backup carries — and keeps the historical
//! `kasirmu_core::db::recovery` signatures and [`CoreError`] surface, so
//! refusal kinds and messages are unchanged. See the platform module for
//! the full design decisions (older acceptable, newer refused, a failed
//! candidate changes not one byte of the live database).

use std::path::{Path, PathBuf};

use platform_core::database::recovery::CandidatePolicy;
use platform_core::error::PlatformError;

use crate::error::CoreError;
use crate::migrations;

pub use platform_core::database::recovery::{
    CandidateVerdict, MAX_CANDIDATE_BYTES, PRE_RESTORE_SUFFIX,
};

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

/// One genuine shape: `(trigger, table, timing + event, WHEN expression)`,
/// with `None` for a guard carrying no `WHEN` clause.
type AllowedCandidateShape = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const ALLOWED_CANDIDATE_TRIGGERS: &[AllowedCandidateShape] = &[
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
const REQUIRED_CANDIDATE_TABLES: &[(&str, &[&str])] = &[
    ("settings", &["key", "value"]),
    ("users", &["id", "username", "pin_hash", "role_id"]),
];

/// The policy this build judges restore candidates against.
const POLICY: CandidatePolicy<'static> = CandidatePolicy {
    registry: migrations::ALL,
    allowed_triggers: ALLOWED_CANDIDATE_TRIGGERS,
    required_tables: REQUIRED_CANDIDATE_TABLES,
};

/// The verdict on a candidate plus the evidence behind it.
#[derive(Debug, Clone)]
pub struct CandidateReport {
    /// The typed decision.
    pub verdict: CandidateVerdict,
    /// Human-readable explanation of `verdict`.
    pub reason: String,
    /// Newest date-shaped id the candidate's `schema_migrations` carries.
    pub candidate_schema: Option<String>,
    /// Newest date-shaped id in this build's registry (`migrations::ALL`).
    pub build_schema: Option<String>,
}

impl CandidateReport {
    /// A refusal is an error the operator can read; an acceptance is not.
    ///
    /// # Errors
    ///
    /// Returns `CoreError::Validation` naming the candidate and the reason
    /// when the verdict is not restorable.
    pub fn into_result(self, candidate: &Path) -> Result<Self, CoreError> {
        if self.verdict.is_restorable() {
            Ok(self)
        } else {
            Err(CoreError::Validation {
                field: "restore candidate",
                message: format!("refusing '{}': {}", candidate.display(), self.reason),
            })
        }
    }
}

impl From<platform_core::database::recovery::CandidateReport> for CandidateReport {
    fn from(report: platform_core::database::recovery::CandidateReport) -> Self {
        Self {
            verdict: report.verdict,
            reason: report.reason,
            candidate_schema: report.candidate_schema,
            build_schema: report.build_schema,
        }
    }
}

/// Map a platform recovery error back onto the historical `CoreError`
/// variant, so kinds and Display text are unchanged by the extraction.
fn map_error(error: PlatformError) -> CoreError {
    match error {
        PlatformError::Db(err) => CoreError::Db(err),
        PlatformError::Validation { field, message } => CoreError::Validation { field, message },
        PlatformError::Internal(message) => CoreError::Internal(message),
        other => CoreError::Internal(other.to_string()),
    }
}

/// Judge a candidate backup WITHOUT modifying anything.
///
/// Opens `path` read-only, runs `PRAGMA integrity_check`, audits the schema
/// shape, and compares the newest date-shaped `schema_migrations` id it
/// carries against this build's registry. Never writes, never deletes,
/// never opens the live database; any `-wal`/`-shm` sidecar SQLite creates
/// for the read-only open of a WAL-mode candidate is removed again, so the
/// candidate's directory is left as it was found.
pub fn validate_candidate(path: &Path) -> CandidateReport {
    platform_core::database::recovery::validate_candidate(path, &POLICY).into()
}

/// SHA-256 (lowercase hex) of a candidate file, streamed.
///
/// # Errors
///
/// `CoreError::Validation` when the candidate is past
/// [`MAX_CANDIDATE_BYTES`], `CoreError::Internal` when it cannot be read.
pub fn candidate_sha256(path: &Path) -> Result<String, CoreError> {
    platform_core::database::recovery::candidate_sha256(path).map_err(map_error)
}

/// Path of the pre-restore snapshot for a live database.
pub fn pre_restore_snapshot_path(db_path: &Path) -> PathBuf {
    platform_core::database::recovery::pre_restore_snapshot_path(db_path)
}

/// Whether `path` names the live database file or one of its `-wal` /
/// `-shm` sidecars.
pub fn path_targets_live_database(live_db: &Path, path: &Path) -> bool {
    platform_core::database::recovery::path_targets_live_database(live_db, path)
}

/// Validate `candidate`, then swap it over `db_path` atomically.
///
/// # Errors
///
/// Returns `CoreError::Validation` when the candidate is refused, and a
/// typed I/O error when the snapshot, the copy, the rename or the
/// re-verify fails.
pub fn restore_from(candidate: &Path, db_path: &Path) -> Result<CandidateReport, CoreError> {
    platform_core::database::recovery::restore_from(candidate, db_path, &POLICY)
        .map(CandidateReport::from)
        .map_err(map_error)
}

#[cfg(test)]
use crate::db::Store;
#[cfg(test)]
use platform_core::database::recovery::{
    rollback_restore, sidecar_path, snapshot_live_database, verify_file,
};
#[cfg(test)]
use rusqlite::Connection;

/// This build's newest date-shaped migration id (mounted-test seam).
#[cfg(test)]
fn build_schema() -> Option<String> {
    platform_core::database::recovery::newest_dated_id(migrations::ALL.iter().map(|m| m.id))
        .map(str::to_string)
}

#[cfg(test)]
#[path = "recovery_inline_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "recovery_gate_tests.rs"]
mod gate_tests;
