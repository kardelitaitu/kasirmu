//! Data-management IPC wire types: backup, export, import and the C8 restore
//! surface request/response DTOs.
//!
//! Split out of `data.rs` on 2026-09-27 because the 17 declarations alone were
//! 206 of its lines while carrying no logic - the command bodies that consume
//! them import from here.
//!
//! NOTE FOR ANYONE MOVING CODE OUT OF `data.rs`: `data_tests.rs` holds TWO
//! source scans over `data.rs` - `the_ungated_twin_has_no_import_counterpart`
//! (counts `pub async fn ` with a floor of 2, and asserts the ungated export
//! twin exists while no ungated IMPORT does) and
//! `import_data_propagates_every_row_write` (whitespace-normalised, floor of 9).
//! Both name `data.rs` by `include_str!`, so a move that relocates the
//! functions they name must widen those scans in the same change.

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, specta::Type)]
/// Backupstatus.
pub struct BackupStatus {
    /// Last Backup.
    pub last_backup: Option<String>,
    /// Last Backup Size.
    pub last_backup_size: Option<String>,
    // Db Path intentionally omitted — leaks the filesystem path to
    // any IPC caller (M-7: never expose db_path in unauth'd DTOs).
}

#[derive(Debug, Serialize, specta::Type)]
/// Backupresult.
pub struct BackupResult {
    /// Path.
    pub path: String,
    /// Size Bytes.
    pub size_bytes: u64,
}

#[derive(Deserialize, specta::Type)]
/// Exportdataargs.
pub struct ExportDataArgs {
    /// Types.
    pub types: Vec<String>,
    /// Password.
    pub password: String,
    /// Output Path.
    pub output_path: String,
    /// Date From.
    pub date_from: Option<String>,
    /// Date To.
    pub date_to: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
/// Exportdataresult.
pub struct ExportDataResult {
    /// Path.
    pub path: String,
    /// Size Bytes.
    pub size_bytes: u64,
    /// Types.
    pub types: Vec<String>,
}

#[derive(Deserialize, specta::Type)]
/// Importpreviewargs.
pub struct ImportPreviewArgs {
    /// File Path.
    pub file_path: String,
    /// Password.
    pub password: String,
}

#[derive(Debug, Serialize, specta::Type)]
/// Importpreviewresult.
pub struct ImportPreviewResult {
    /// Store Name.
    pub store_name: String,
    /// App Version.
    pub app_version: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// Types.
    pub types: Vec<String>,
    /// Product Count.
    pub product_count: usize,
    /// Category Count.
    pub category_count: usize,
    /// Sale Count.
    pub sale_count: Option<usize>,
    /// Customer Count.
    pub customer_count: Option<usize>,
    /// User Count.
    pub user_count: Option<usize>,
    /// Setting Count.
    pub setting_count: Option<usize>,
    /// Whether the package's plaintext header is authenticated (M10b).
    ///
    /// `false` for a v1 `.kasirpkg`: its header — store name, app version,
    /// creation timestamp and data types — is merely readable, and
    /// anyone holding the file could have rewritten it before the import
    /// opened it. The payload may still be authentic (decryption proves
    /// that) but the header is not, and a successful decrypt must never be
    /// read as verifying the metadata.
    ///
    /// Surfaced so a caller can label a v1 preview as unverified instead of
    /// presenting those fields as facts. Additive: readers that do not know
    /// it simply ignore the key, and `false` (unverified) is the safe reading
    /// of any result that does not carry it.
    pub header_authenticated: bool,
}

#[derive(Deserialize, specta::Type)]
/// Importdataargs.
pub struct ImportDataArgs {
    /// File Path.
    pub file_path: String,
    /// Password.
    pub password: String,
}

// Manual Debug impls: the password fields must never print. These lived
// beside the DTOs before the move to foundation; a derived Debug would
// leak the export/import password into any log that formats the args.
impl std::fmt::Debug for ExportDataArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportDataArgs")
            .field("types", &self.types)
            .field("password", &"<redacted>")
            .field("output_path", &self.output_path)
            .field("date_from", &self.date_from)
            .field("date_to", &self.date_to)
            .finish()
    }
}

impl std::fmt::Debug for ImportPreviewArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportPreviewArgs")
            .field("file_path", &self.file_path)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl std::fmt::Debug for ImportDataArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportDataArgs")
            .field("file_path", &self.file_path)
            .field("password", &"<redacted>")
            .finish()
    }
}

// ── C8 restore surface (slice S3) ─────────────────────────────────

/// One backup generation beside the live database, judged as a restore source.
///
/// `verdict` is the core's typed `CandidateVerdict` rendered as its stable
/// wire name (see `verdict_name`), never a bool: an operator has to be told
/// *why* a generation is unusable, and `reason` carries the core's own
/// sentence for exactly that. A generation that exists but fails validation is
/// LISTED as `Corrupt` — omitting it would hide the evidence that a backup is
/// unusable, which is the one thing the list exists to show.
#[derive(Debug, Serialize, specta::Type)]
/// Restorecandidate.
pub struct RestoreCandidate {
    /// Generation number: 0 is `<db>.backup.db`, 1 is `<db>.backup.1.db`, 2 is `<db>.backup.2.db`.
    pub generation: usize,
    /// Absolute path of the generation file.
    pub path: String,
    /// File size in bytes (0 when the file could not be stat'd).
    pub size_bytes: u64,
    /// Last modification time, `YYYY-MM-DD HH:MM:SS` local, when available.
    pub modified: Option<String>,
    /// Stable wire name of the validation verdict.
    pub verdict: String,
    /// Whether `verdict` permits this generation to replace the live database.
    pub restorable: bool,
    /// The validator's human-readable explanation.
    pub reason: String,
    /// Newest date-shaped migration id the candidate carries.
    pub candidate_schema: Option<String>,
    /// Newest date-shaped migration id this build's registry carries.
    pub build_schema: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
/// Listrestorecandidatesresult.
pub struct ListRestoreCandidatesResult {
    /// One entry per generation that exists on disk, newest generation first.
    pub candidates: Vec<RestoreCandidate>,
    /// How many generations were examined (generation 0 included).
    pub generations_examined: usize,
}

#[derive(Debug, Deserialize, specta::Type)]
/// Restoreprepareargs.
pub struct RestorePrepareArgs {
    /// Path of the chosen candidate — one of `list_restore_candidates`' paths.
    pub candidate_path: String,
    /// The store name READ FROM THE CANDIDATE database, typed by the operator.
    ///
    /// This is the confirmation of WHICH database is about to replace the live
    /// one. It is checked against the candidate's own `store.name`, never
    /// against the live database's, because the live database is the one being
    /// replaced.
    pub confirm_store_name: String,
}

#[derive(Debug, Serialize, specta::Type)]
/// Restoreprepareresult.
pub struct RestorePrepareResult {
    /// Path of the candidate the request names.
    pub candidate_path: String,
    /// Path of the request file that was written.
    pub request_path: String,
    /// ISO-8601 timestamp the request was written at.
    pub requested_at: String,
    /// Stable wire name of the candidate's validation verdict.
    pub verdict: String,
    /// Newest date-shaped migration id the candidate carries.
    pub candidate_schema: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
/// Restorestatus.
pub struct RestoreStatus {
    /// Whether a request file exists beside the live database.
    pub pending: bool,
    /// Path of the candidate the pending request names.
    pub candidate_path: Option<String>,
    /// ISO-8601 timestamp the pending request was written at.
    pub requested_at: Option<String>,
    /// Verdict the pending request was prepared under.
    pub verdict: Option<String>,
    /// Why the request file could not be read, when it could not.
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
/// The on-disk restore request the boot path consumes (S4).
pub struct RestoreRequest {
    /// Path of the chosen candidate.
    pub candidate_path: String,
    /// ISO-8601 timestamp the request was written at.
    pub requested_at: String,
    /// Stable wire name of the candidate's validation verdict.
    pub verdict: String,
    /// Newest date-shaped migration id the candidate carries.
    pub candidate_schema: Option<String>,
    /// The store name the operator confirmed, read from the candidate.
    pub confirmed_store_name: String,
    /// SHA-256 of the candidate bytes at prepare time; the boot path
    /// refuses promotion when the file no longer hashes to this.
    pub candidate_sha256: String,
}

#[derive(Debug, Serialize, specta::Type)]
/// Importdataresult.
pub struct ImportDataResult {
    /// Products Imported.
    pub products_imported: usize,
    /// Categories Imported.
    pub categories_imported: usize,
    /// Sales Imported: sales this import actually WROTE. A sale already present
    /// in the target store is never updated, so it is counted in
    /// `sales_skipped` instead -- the Settings screen reports both, and reading a
    /// skip as a write is the defect CLI-IMPORT-SKIPPED-SALES-COUNT-01 fixed in
    /// the CLI lane.
    pub sales_imported: usize,
    /// Sales Skipped: rows the package carried that this store already had.
    pub sales_skipped: usize,
    /// Customers Imported.
    pub customers_imported: usize,
    /// Users Imported.
    pub users_imported: usize,
    /// Settings Imported.
    pub settings_imported: usize,
}

#[cfg(test)]
#[path = "data_dto_tests.rs"]
mod tests;
