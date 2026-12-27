//! Helpers the data-management commands share: path derivation and
//! containment, size rendering, the exportable-settings projection, the two
//! import batch quota gates, and the bounded `.kasirpkg` package read both
//! import doors go through (with its unauthenticated-header warning).
//!
//! Split out of `data.rs` on 2026-09-27. Deliberately contains NO `pub async fn`
//! and no `tx.execute(` call: `data_tests.rs` holds two source scans over
//! `data.rs` whose floors count exactly those (`the_ungated_twin_has_no_import_
//! `counterpart` needs >= 2 async doors; `import_data_propagates_every_row_write`
//! needs >= 9 propagated writes). Keeping this band free of both is what let it
//! move without touching those scans.
//!
//! The package-read band (`read_package_file`, `read_opened_package_file`,
//! `read_package_reader`, `warn_if_header_unauthenticated`) split out of
//! `data.rs` on 2026-12-27 to bring that file back under the 1,000-line
//! per-file budget; it carries the same scan-free property as the rest of
//! this file (no `pub async fn`, no
//! `tx.execute(`), so the two `data_tests.rs` source scans needed no widening.
//!
//! Main items: [`exportable_settings_rows`], [`gate_import_product_batch`],
//! [`gate_import_user_batch`], and `export_date_window` (module-private).

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;

use kasirmu_core::db::Store;
use kasirmu_core::kasirpkg::KasirpkgHeader;
// `IngestPolicyKind` is the TRAIT that provides `admits()`; importing only the
// `IngestPolicy` enum gives `E0599: no method named adm` — see the settings
// split for the same trap.
use kasirmu_core::settings::{IngestPolicy, IngestPolicyKind};

use crate::error::BridgeError;

/// Derive the default backup target from the live database path.
///
/// The shell supplies `db_path` (the one AppState value this module cannot
/// reach); the derivation itself — swap the extension for `backup.db` and render
/// it — is the original `default_backup_path` body, unchanged.
pub(super) fn default_backup_path(db_path: &Path) -> String {
    let mut path = db_path.to_path_buf();
    path.set_extension("backup.db");
    path.display().to_string()
}

/// C-1: Reject path traversal — ensure the path does not contain `..`
/// segments that could escape the intended directory boundary.
pub(super) fn validate_contained_path(path: &str) -> Result<(), BridgeError> {
    let p = std::path::Path::new(path);
    for component in p.components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(BridgeError::Internal(format!(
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
pub(crate) fn validate_new_output_path(
    path: &str,
    protected: &[PathBuf],
) -> Result<(), BridgeError> {
    validate_contained_path(path)?;
    let target = Path::new(path);
    if std::fs::symlink_metadata(target).is_ok() {
        return Err(BridgeError::Invalid(format!(
            "output path '{path}' already exists; choose a new file name"
        )));
    }
    let resolved = resolve_lexical(target);
    for guard in protected {
        if resolved == resolve_lexical(guard) {
            return Err(BridgeError::Invalid(format!(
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
pub(crate) fn validate_overwrite_output_path(path: &str) -> Result<(), BridgeError> {
    validate_contained_path(path)?;
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(BridgeError::Invalid(format!(
            "output path '{path}' is a symlink; choose a real file location"
        )));
    }
    Ok(())
}

/// Absolute form for comparison: canonical parent (resolving symlinked
/// directories) plus the final name, falling back to the lexical absolute
/// path when the parent does not exist yet.
pub(super) fn resolve_lexical(path: &Path) -> PathBuf {
    resolve_lexical_from(path, std::env::current_dir())
}

/// [`resolve_lexical`] with the working-directory reading supplied,
/// so the unreadable-cwd fallback is reachable from a test (the
/// same seam shape `bootstrap_owner_at` uses for its clock). A
/// relative path with no readable cwd stays relative: inventing a
/// base directory would resolve the protected-path comparison
/// against a directory the caller never named.
pub(super) fn resolve_lexical_from(path: &Path, cwd: std::io::Result<PathBuf>) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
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
/// `data/restore.rs` mirrors from kasirmu-core).
pub(crate) fn protected_db_paths(db_path: &Path) -> Vec<PathBuf> {
    let mut paths = vec![db_path.to_path_buf()];
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = db_path.as_os_str().to_os_string();
        sidecar.push(suffix);
        paths.push(PathBuf::from(sidecar));
    }
    for generation in 0..kasirmu_core::db::BACKUP_GENERATIONS {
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
pub(crate) fn write_new_file(path: &str, bytes: &[u8]) -> Result<(), BridgeError> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| BridgeError::Invalid(format!("creating output file '{path}': {e}")))?;
    write_new_file_to(path, file, bytes)
}

/// The write itself, over any writer: a mid-write fault (a full
/// disk is the production shape) refuses as `Internal` naming the
/// output, never as the `Invalid` the create arm uses — the path
/// was fine, the device was not. Split from the create door so the
/// fault is schedulable in a fixture.
pub(super) fn write_new_file_to(
    path: &str,
    mut writer: impl Write,
    bytes: &[u8],
) -> Result<(), BridgeError> {
    writer
        .write_all(bytes)
        .map_err(|e| BridgeError::Internal(format!("writing output file '{path}': {e}")))
}

pub(super) fn human_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;
    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }
    format!("{:.1} {}", size, UNITS[unit_idx])
}

/// Map settings rows to export JSON, dropping every row the sealed
/// [`IngestPolicy::PortablePackage`] refuses (review MED-2): credential
/// secrets, device-bound identities and lifecycle-manager keys.
///
/// An exported-then-restored backup carrying `local_api.secret` would hand two
/// installs the same signing secret, and one carrying `local_api.enabled` or
/// `lan_server.bind` would flip a manager's persisted intent behind its back.
/// Both answers now come from the ONE policy owned by platform-core and
/// re-exported through `kasirmu_core::settings` — this lane holds no key list and
/// no prefix rule of its own, which is precisely how the GUI and CLI lanes
/// drifted apart before the funnel. Outcome here is unchanged from the
/// bridge-local `is_non_exportable_key` this replaced (that predicate ORed the
/// same two rules); what changes is that there is now one rule to point at.
pub fn exportable_settings_rows(rows: Vec<(String, String)>) -> Vec<serde_json::Value> {
    rows.into_iter()
        .filter(|(key, _)| IngestPolicy::PortablePackage.admits(key))
        .map(|(key, value)| serde_json::json!({ "key": key, "value": value }))
        .collect()
}

/// Distinct admitted settings keys in a package arm, counted only up
/// to one past the table cap.
///
/// Mirror of the CLI kasirpkg preflight
/// (`crates/kasirmu-cli/src/commands/kasirpkg.rs`): `set_with_policy`
/// re-scans the settings table for its capacity check on EVERY row, so
/// feeding it a crafted arm with a million distinct keys is quadratic
/// work for rows the cap would refuse anyway. The caller preflights
/// with this count: past
/// [`kasirmu_core::settings::MAX_SETTINGS_KEYS`] distinct admitted
/// keys the whole arm is skipped aggregated (one refusal) instead.
/// Counting stops at cap + 1 — the exact excess is never needed.
/// Admission is the sealed policy's verdict, never a lane-local list.
pub(super) fn distinct_admitted_settings_keys(settings: &[serde_json::Value]) -> usize {
    let cap = kasirmu_core::settings::MAX_SETTINGS_KEYS;
    let mut seen = std::collections::HashSet::new();
    for row in settings {
        if let Some(key) = row.get("key").and_then(|v| v.as_str())
            && row.get("value").and_then(|v| v.as_str()).is_some()
            && IngestPolicy::PortablePackage.admits(key)
            && seen.insert(key)
            && seen.len() > cap
        {
            return seen.len();
        }
    }
    seen.len()
}

/// The arms a `.kasirpkg` export can carry, in package order.
///
/// One list, read twice: [`resolve_export_types`] filters it to decide which arms
/// the command selects, and `data_types` in the wire result is built from it in
/// exactly this order, so the reported order never depends on the caller's
/// spelling. The wildcard `all` names no arm and is therefore not a member.
pub(super) const EXPORT_ARMS: [&str; 6] = [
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
pub(super) fn resolve_export_types(types: &[String]) -> Result<Option<Vec<String>>, BridgeError> {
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
        return Err(BridgeError::Invalid(format!(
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
pub(super) struct ExportDateWindow {
    /// Earliest day kept, inclusive. `None` leaves the start unbounded.
    pub(super) from: Option<NaiveDate>,
    /// Latest day kept, inclusive. `None` leaves the end unbounded.
    pub(super) to: Option<NaiveDate>,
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
pub(super) fn export_date_window(
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Option<ExportDateWindow>, BridgeError> {
    if from.is_none() && to.is_none() {
        return Ok(None);
    }
    let parse = |raw: &str, field: &str| -> Result<NaiveDate, BridgeError> {
        NaiveDate::parse_from_str(raw.trim(), EXPORT_DATE_FORM).map_err(|_| {
            BridgeError::Invalid(format!(
                "{field} must be a calendar date in YYYY-MM-DD form, got {raw:?}"
            ))
        })
    };
    let from = from.map(|raw| parse(raw, "date_from")).transpose()?;
    let to = to.map(|raw| parse(raw, "date_to")).transpose()?;
    if let (Some(start), Some(end)) = (from, to)
        && start > end
    {
        return Err(BridgeError::Invalid(format!(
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
pub(super) fn created_at_in_window(created_at: &str, window: &ExportDateWindow) -> bool {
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

/// The existing-key scan both import quota gates run: every key
/// already in the table, so payload rows naming one count as
/// updates rather than creations. One body for both arms — the
/// products and users scans differed only in their SQL and labels,
/// and a fault arm fixed in one copy and not the other is exactly
/// how a gate learns to count against a half-read table. The SQL
/// is a parameter so each fault arm (prepare, query, row step,
/// key decode) is schedulable in a fixture; production passes the
/// two fixed scans below. Any fault refuses whole: a shrunken
/// existing set over-counts creations and refuses a lawful import,
/// a silently-empty one waves the batch past the quota.
pub(super) fn load_existing_gate_keys(
    store: &Store<'_>,
    sql: &str,
    plural_label: &str,
    singular_label: &str,
) -> Result<std::collections::HashSet<String>, BridgeError> {
    let mut stmt = store
        .conn()
        .prepare_cached(sql)
        .map_err(|e| BridgeError::Internal(format!("loading {plural_label}: {e}")))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| BridgeError::Internal(format!("querying {plural_label}: {e}")))?;
    let mut keys = std::collections::HashSet::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| BridgeError::Internal(format!("reading {singular_label}: {e}")))?
    {
        keys.insert(row.get::<_, String>(0)?);
    }
    Ok(keys)
}

/// The batch quota gate for `import_data` (W4-S2), extracted so tests
/// drive the exact production decision.
///
/// Counts the payload rows that will CREATE a product — rows whose SKU is
/// not already in the catalog, mirroring the import loop's keying
/// (existing-SKU rows are updates/merges, not new creations; unparseable
/// rows are skipped by the loop and therefore not counted either) — and
/// refuses via `Store::ensure_quota_allows(Products, tier, n)` when the
/// tier's cap would be exceeded. The tier resolves fail-closed to Free
/// when no subscription row exists. Returns the counted new rows.
///
/// A duplicate NEW SKU appearing twice in one payload is counted twice
/// while the loop would insert it once: overcounting fails closed, never
/// open, which is the safe direction for a statutory quota.
pub fn gate_import_product_batch(
    store: &Store<'_>,
    products: &[serde_json::Value],
) -> Result<i64, BridgeError> {
    let tier = store.resolve_tier_fail_closed()?;
    let existing_skus = load_existing_gate_keys(
        store,
        "SELECT sku FROM products",
        "existing skus",
        "existing sku",
    )?;
    let new_products = products
        .iter()
        .filter_map(|val| serde_json::from_value::<kasirmu_core::Product>(val.clone()).ok())
        .filter(|product| !existing_skus.contains(product.sku.as_str()))
        .count() as i64;
    store
        .ensure_quota_allows(
            kasirmu_core::downgrade::QuotaDimension::Products,
            &tier,
            new_products,
        )
        .map_err(BridgeError::from)?;
    Ok(new_products)
}

/// The users-arm quota gate for `import_data` (W6-A / S2.1), mirroring
/// `gate_import_product_batch` exactly.
///
/// Counts the payload rows that will CREATE a user — rows whose id is not
/// already present, mirroring the import loop's keying — and refuses via
/// `Store::ensure_quota_allows(Staff, tier, n)` when the tier's staff cap
/// would be exceeded. The tier resolves fail-closed to Free when no
/// subscription row exists. Returns the counted new rows.
///
/// A duplicate NEW id appearing twice in one payload is counted twice while
/// the loop would insert it once: overcounting fails closed, never open,
/// which is the safe direction for a statutory quota.
pub fn gate_import_user_batch(
    store: &Store<'_>,
    users: &[serde_json::Value],
) -> Result<i64, BridgeError> {
    let tier = store.resolve_tier_fail_closed()?;
    let existing_users = load_existing_gate_keys(
        store,
        "SELECT id FROM users",
        "existing users",
        "existing user id",
    )?;
    let new_users = users
        .iter()
        .filter_map(|val| serde_json::from_value::<kasirmu_core::User>(val.clone()).ok())
        .filter(|user| !existing_users.contains(&user.id))
        .count() as i64;
    store
        .ensure_quota_allows(
            kasirmu_core::downgrade::QuotaDimension::Staff,
            &tier,
            new_users,
        )
        .map_err(BridgeError::from)?;
    Ok(new_users)
}

/// Read a `.kasirpkg` file through a bounded reader, refusing it
/// BEFORE its body is materialised (H4).
///
/// `check_package_size` is the parser's own bound: the parser can
/// only refuse a buffer it has already been given, so the bound has
/// to be enforced here, at the read. The input must be a regular
/// file (a directory, FIFO or device is refused by name), its
/// metadata size is checked first, and the read itself is
/// `take(cap + 1)` on the opened handle — re-statted after opening —
/// so a file swapped or grown between the stat and the read still
/// cannot pull more than one byte past the cap into memory. Both
/// import doors (preview and import) go through this one helper so
/// they cannot drift apart.
pub(super) fn read_package_file(path: &str) -> Result<Vec<u8>, BridgeError> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| BridgeError::Internal(format!("reading file metadata: {e}")))?;
    if !metadata.is_file() {
        return Err(BridgeError::Internal(format!(
            "reading file: {path} is not a regular file"
        )));
    }
    kasirmu_core::kasirpkg::check_package_size(metadata.len())?;

    let file = std::fs::File::open(path)
        .map_err(|e| BridgeError::Internal(format!("reading file: {e}")))?;
    read_opened_package_file(path, file)
}

/// The opened-handle half of [`read_package_file`]: re-stat the handle
/// itself (a path swapped for a directory between the first stat and
/// the open is refused by name, not read), then the bounded read.
/// Split out so the re-stat refusal is reachable in a test — the swap
/// it guards against is a race no fixture can schedule.
pub(super) fn read_opened_package_file(
    path: &str,
    file: std::fs::File,
) -> Result<Vec<u8>, BridgeError> {
    let metadata = file
        .metadata()
        .map_err(|e| BridgeError::Internal(format!("reading file metadata: {e}")))?;
    if !metadata.is_file() {
        return Err(BridgeError::Internal(format!(
            "reading file: {path} is not a regular file"
        )));
    }
    read_package_reader(path, file, metadata.len())
}

/// The bounded read itself, over any reader: at most one byte past
/// the cap is materialised, a mid-read fault refuses by name, and
/// the size check runs on the bytes actually read — a file that
/// grows between the stat and the read is refused here, not
/// trusted from its earlier metadata. Split from the opened-file
/// door so both faults are schedulable in a fixture.
pub(super) fn read_package_reader(
    path: &str,
    reader: impl std::io::Read,
    capacity_hint: u64,
) -> Result<Vec<u8>, BridgeError> {
    use std::io::Read;

    let cap = kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES;
    let mut data = Vec::with_capacity(capacity_hint.min(cap) as usize);
    reader
        .take(cap + 1)
        .read_to_end(&mut data)
        .map_err(|e| BridgeError::Internal(format!("reading file '{path}': {e}")))?;
    kasirmu_core::kasirpkg::check_package_size(data.len() as u64)?;
    Ok(data)
}

/// M10b: report a package whose plaintext header is NOT authenticated.
///
/// A v1 `.kasirpkg` binds nothing but the payload into its AES-GCM tag, so
/// the header — store name, app version, creation timestamp, data types — is
/// merely readable, and anyone holding the file could have rewritten it
/// before the import opened it. Decryption succeeding afterwards proves the
/// PAYLOAD is intact; it proves nothing about the header, so this is never
/// upgraded to "trusted" once the package opens. Both import doors call this
/// helper so neither can go quiet about it.
pub(super) fn warn_if_header_unauthenticated(file_path: &str, header: &KasirpkgHeader) {
    if header.header_authenticated {
        return;
    }
    tracing::warn!(
        file_path = %file_path,
        format_version = header.version,
        "importing a v1 .kasirpkg whose plaintext header is UNAUTHENTICATED: the store \
         name, app version, creation time and data-type list may have been altered, and \
         nothing in the file can tell"
    );
}
