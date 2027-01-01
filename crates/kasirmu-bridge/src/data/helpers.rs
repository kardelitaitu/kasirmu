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
//! The pure path/export helpers that used to live here moved to
//! `foundation::data_paths` in the bridge-size extraction; this module
//! re-exports them (and wraps the error-returning ones, converting
//! `DataPathError` onto the same-named `BridgeError` arm) so every
//! call site keeps its old path and wire shape. What remains is the
//! core-bound band: [`exportable_settings_rows`],
//! [`gate_import_product_batch`] and [`gate_import_user_batch`].
//!
//! The package-read band (`read_package_file`, `open_package_file`,
//! `read_opened_package_file`, `opened_package_len`, `read_package_reader`,
//! `warn_if_header_unauthenticated`) split out of `data.rs` on 2026-12-27
//! to bring that file back under the 1,000-line per-file budget; it carries
//! the same scan-free property as the rest of this file (no `pub async fn`,
//! no `tx.execute(`), so the two `data_tests.rs` source scans needed no
//! widening. The open is `O_NONBLOCK` on unix and the regular-file verdict
//! comes from the opened handle, so a FIFO swapped in after the caller's
//! stat refuses by name instead of blocking in `open`.
//!
//! Main items: [`exportable_settings_rows`], [`gate_import_product_batch`],
//! [`gate_import_user_batch`], and the `export_date_window` wrapper.

use std::path::PathBuf;

use kasirmu_core::db::Store;
use kasirmu_core::kasirpkg::KasirpkgHeader;
// `IngestPolicyKind` is the TRAIT that provides `admits()`; importing only the
// `IngestPolicy` enum gives `E0599: no method named adm` — see the settings
// split for the same trap.
use kasirmu_core::settings::{IngestPolicy, IngestPolicyKind};

use crate::error::BridgeError;

// ── Moved to foundation::data_paths ───────────────────────────────
// Non-error helpers re-export verbatim at their old visibility.
pub(crate) use foundation::data_paths::protected_db_paths;
pub(super) use foundation::data_paths::{
    EXPORT_ARMS, ExportDateWindow, created_at_in_window, default_backup_path, human_size,
};
// Named only by data_tests.rs through the old path.
#[cfg(test)]
pub(super) use foundation::data_paths::{resolve_lexical, resolve_lexical_from};

/// Wrapper: see `foundation::data_paths::validate_contained_path`.
/// Converts the typed refusal onto the same-named `BridgeError` arm
/// (`Internal` for traversal), preserving the wire shape.
pub(super) fn validate_contained_path(path: &str) -> Result<(), BridgeError> {
    foundation::data_paths::validate_contained_path(path).map_err(BridgeError::from)
}

/// Wrapper: see `foundation::data_paths::validate_new_output_path`.
pub(crate) fn validate_new_output_path(
    path: &str,
    protected: &[PathBuf],
) -> Result<(), BridgeError> {
    foundation::data_paths::validate_new_output_path(path, protected).map_err(BridgeError::from)
}

/// Wrapper: see `foundation::data_paths::validate_overwrite_output_path`.
pub(crate) fn validate_overwrite_output_path(path: &str) -> Result<(), BridgeError> {
    foundation::data_paths::validate_overwrite_output_path(path).map_err(BridgeError::from)
}

/// Wrapper: see `foundation::data_paths::write_new_file`.
pub(crate) fn write_new_file(path: &str, bytes: &[u8]) -> Result<(), BridgeError> {
    foundation::data_paths::write_new_file(path, bytes).map_err(BridgeError::from)
}

/// Wrapper: see `foundation::data_paths::write_new_file_to`.
/// Named only by data_tests.rs (the fault-injection seam).
#[cfg(test)]
pub(super) fn write_new_file_to(
    path: &str,
    writer: impl std::io::Write,
    bytes: &[u8],
) -> Result<(), BridgeError> {
    foundation::data_paths::write_new_file_to(path, writer, bytes).map_err(BridgeError::from)
}

/// Wrapper: see `foundation::data_paths::resolve_export_types`.
pub(super) fn resolve_export_types(types: &[String]) -> Result<Option<Vec<String>>, BridgeError> {
    foundation::data_paths::resolve_export_types(types).map_err(BridgeError::from)
}

/// Wrapper: see `foundation::data_paths::export_date_window`.
pub(super) fn export_date_window(
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Option<ExportDateWindow>, BridgeError> {
    foundation::data_paths::export_date_window(from, to).map_err(BridgeError::from)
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

/// Refuse a repeated identity inside one import arm.
///
/// BRIDGE-IMPORT-DUPLICATE-IDENTITY-01 (CLI twin
/// CLI-IMPORT-DUPLICATE-IDENTITY-01): an export reads each arm from a
/// table whose identity is unique, so the same identity twice (with
/// conflicting content) is a hand-edited or corrupt package. The upsert
/// arms applied both rows in order — the last row silently won while
/// the summary counted both as written — and a second conflicting sale
/// was reported as merely already present. Which row was meant is
/// unknowable, so the duplicate refuses by name before anything is
/// written, like a row that cannot be decoded.
pub(super) fn refuse_duplicate_identity(
    seen: &mut std::collections::HashSet<String>,
    arm: &'static str,
    identity: &str,
) -> Result<(), BridgeError> {
    if seen.insert(identity.to_owned()) {
        return Ok(());
    }
    Err(BridgeError::Invalid(format!(
        "duplicate {arm} identity '{identity}' in the import package; \
         each {arm} identity may appear once. Nothing was imported."
    )))
}

/// Refuse every duplicate identity in the package, arm by arm.
///
/// Runs first in `preflight_import_package` in the parent module so both import doors
/// (preview and import) refuse by name before the quota gates can
/// miscount a duplicated row or the transaction can apply one. The
/// secondary unique identities (category name, product id, username)
/// refuse the same way instead of dying unnamed on a schema unique
/// index mid-transaction. Settings rows count only when the portable
/// policy admits the key and the row carries a string value — the rows
/// the settings arm would actually write; refused keys are counted as
/// refusals there, never as duplicates.
pub(super) fn refuse_duplicate_identities(
    payload: &kasirmu_core::kasirpkg::KasirpkgPayload,
) -> Result<(), BridgeError> {
    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_names = std::collections::HashSet::new();
    for (row, val) in payload.categories.iter().enumerate() {
        let cat: kasirmu_core::Category =
            super::decode_import_row(val.clone(), "categories", row + 1)?;
        refuse_duplicate_identity(&mut seen_ids, "categories", &cat.id)?;
        refuse_duplicate_identity(&mut seen_names, "categories", &cat.name)?;
    }
    let mut seen_skus = std::collections::HashSet::new();
    let mut seen_ids = std::collections::HashSet::new();
    for (row, val) in payload.products.iter().enumerate() {
        let product: kasirmu_core::Product =
            super::decode_import_row(val.clone(), "products", row + 1)?;
        refuse_duplicate_identity(&mut seen_skus, "products", &product.sku.to_string())?;
        refuse_duplicate_identity(&mut seen_ids, "products", &product.id)?;
    }
    if let Some(sales) = payload.sales.as_deref() {
        let mut seen_ids = std::collections::HashSet::new();
        for (row, val) in sales.iter().enumerate() {
            let sale: kasirmu_core::Sale = super::decode_import_row(val.clone(), "sales", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "sales", &sale.id)?;
        }
    }
    if let Some(customers) = payload.customers.as_deref() {
        let mut seen_ids = std::collections::HashSet::new();
        for (row, val) in customers.iter().enumerate() {
            let cust: kasirmu_core::Customer =
                super::decode_import_row(val.clone(), "customers", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "customers", &cust.id)?;
        }
    }
    if let Some(users) = payload.users.as_deref() {
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_usernames = std::collections::HashSet::new();
        for (row, val) in users.iter().enumerate() {
            let user: kasirmu_core::User = super::decode_import_row(val.clone(), "users", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "users", &user.id)?;
            refuse_duplicate_identity(&mut seen_usernames, "users", &user.username)?;
        }
    }
    if let Some(settings) = payload.settings.as_deref() {
        let mut seen_keys = std::collections::HashSet::new();
        for val in settings {
            if let Some(key) = val.get("key").and_then(|v| v.as_str())
                && val.get("value").and_then(|v| v.as_str()).is_some()
                && IngestPolicy::PortablePackage.admits(key)
            {
                refuse_duplicate_identity(&mut seen_keys, "settings", key)?;
            }
        }
    }
    Ok(())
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

    let file = open_package_file(path)?;
    read_opened_package_file(path, file)
}

/// Open the package path read-only without ever blocking in `open`.
/// Split out of [`read_package_file`] so the open itself is
/// reachable in a test: the caller stats the path first, but the
/// path may be swapped between that stat and this open, and the
/// handle is what will actually be read — so the regular-file
/// verdict is taken from the opened handle by
/// [`read_opened_package_file`], not the earlier stat. The open is
/// `O_NONBLOCK` on unix (mirroring the CLI kasirpkg import door and
/// the plugin archive door): a plain `File::open` of a FIFO swapped
/// in after the caller's stat blocks forever waiting for a writer,
/// before the handle re-stat could refuse it. With `O_NONBLOCK`
/// that open returns immediately and the re-stat refuses it by
/// name; a directory or device swapped in refuses the same way, and
/// regular files ignore the flag, so the normal read is unchanged.
/// The flag value is spelled per-OS because this crate carries no
/// `libc` dependency; unlisted Unixes fall back to a plain open and
/// rely on the handle re-stat.
pub(super) fn open_package_file(path: &str) -> Result<std::fs::File, BridgeError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NONBLOCK: i32 = 0x0004;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NONBLOCK: i32 = 0o4000;
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly",
            target_os = "linux",
            target_os = "android"
        )))]
        const O_NONBLOCK: i32 = 0;
        options.custom_flags(O_NONBLOCK);
    }
    options
        .open(path)
        .map_err(|e| BridgeError::Internal(format!("reading file: {e}")))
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
    let len = opened_package_len(path, file.metadata())?;
    read_package_reader(path, file, len)
}

/// The opened handle's verdict: its length when it is a regular
/// file, a named refusal otherwise. Split from the opened-file door
/// so the metadata fault arm is reachable in a test — `fstat` on a
/// live handle cannot be made to fail by a fixture, but the
/// decision over its result is pure, and swallowing the fault as
/// length 0 would hand the bounded reader a capacity hint that
/// lies about the package it is about to read.
pub(super) fn opened_package_len(
    path: &str,
    metadata: std::io::Result<std::fs::Metadata>,
) -> Result<u64, BridgeError> {
    let metadata =
        metadata.map_err(|e| BridgeError::Internal(format!("reading file metadata: {e}")))?;
    if !metadata.is_file() {
        return Err(BridgeError::Internal(format!(
            "reading file: {path} is not a regular file"
        )));
    }
    Ok(metadata.len())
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
