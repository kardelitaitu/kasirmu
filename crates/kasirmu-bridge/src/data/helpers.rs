//! Pure helpers the data-management commands share: path derivation and
//! containment, size rendering, the exportable-settings projection, and the two
//! import batch quota gates.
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

use std::path::PathBuf;

use kasirmu_core::db::Store;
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
