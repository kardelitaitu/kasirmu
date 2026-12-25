//! Encrypted `.kasirpkg` export/import commands.
//!
//! `run_export_kasirpkg` collects the requested data types and writes an
//! Argon2id + AES-256-GCM encrypted package; `run_import_kasirpkg` decrypts
//! and upserts everything inside a single transaction (CLI-1: sale rows
//! go through the tx-aware `Store::create_sale_in_tx`). `currency_to_utf8`
//! decodes a product's currency bytes recoverably (RUST-07).
//!
//! Settings rows are the one data type that is NOT whole-table portable:
//! [`is_portable_settings_key`] gates BOTH arms — the `load_all` egress in
//! `run_export_kasirpkg` and the write in `run_import_kasirpkg` — through the ONE
//! sealed [`IngestPolicy::PortablePackage`], the same policy the desktop
//! bridge and the sync lane now ask. A `.kasirpkg` is carried to another install,
//! so per-install secrets (C-2), machine-bound identities and
//! lifecycle-manager keys must never travel in either direction.

use std::collections::HashMap;

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::Serialize;

use kasirmu_core::Settings;
use kasirmu_core::db::Store;
use kasirmu_core::settings::{IngestPolicy, IngestPolicyKind};

/// The ONE portable-package settings gate for the CLI `.kasirpkg` lane.
///
/// Returns `true` when a settings row may travel in — or be restored from —
/// a portable `.kasirpkg`. Asks the sealed [`IngestPolicy::PortablePackage`]
/// itself, reached through `kasirmu_core`'s re-export: this crate owns NO key list
/// and NO prefix rule, because a hand-copied predicate is exactly how the GUI
/// and CLI lanes drifted apart. The policy refuses `SECRET_KEY_DENY_LIST`
/// (credentials — `local_api.secret`, `sync_terminal_secret`, `license.api_key`,
/// the payment-gateway keys, …), `NON_EXPORTABLE_DEVICE_KEYS` (`machine_id`,
/// `sync_terminal_id`) AND the lifecycle-manager prefixes `local_api.*` /
/// `lan_server.*` — that last group is what the bare predicate this lane used
/// to call did NOT cover.
///
/// WHY THE POLICY AND NOT `Settings::set_with_policy`: `kasirmu-cli` has no
/// `platform-core` dependency edge and `kasirmu_core::Settings` does not yet
/// delegate `load_exportable` / `set_with_policy` / `set_batch_with_policy`,
/// so the funnelled accessors are unreachable from this crate. This boundary
/// is the one-line swap point: when the delegation lands, the egress arm
/// becomes `Settings::load_exportable(conn)` and the ingress arm becomes
/// `Settings::set_batch_with_policy(&tx, &rows, IngestPolicy::PortablePackage)`
/// — same decision, same warn-and-continue, no restructure.
///
/// Deliberately NOT applied inside [`Settings::load_all`]: that accessor is
/// also internal (`Settings::load_features` and `prune_stale_features` read
/// through it), so filtering there would break feature pruning. The gate
/// belongs at this lane's call site.
fn is_portable_settings_key(key: &str) -> bool {
    IngestPolicy::PortablePackage.admits(key)
}

/// Warn for one key the portable-package policy refused at ingress. Names the
/// key and the policy, NEVER the value — the same shape the funnelled
/// accessors use, so a hand-edited package cannot push a credential into the
/// log either.
fn warn_refused_settings_key(key: &str) {
    tracing::warn!(
        key = %key,
        policy = IngestPolicy::PortablePackage.label(),
        "settings key refused by portable-package policy (skipped, import continues)"
    );
}

/// Egress arm: map `load_all` rows to export JSON, dropping every row the
/// portable gate refuses.
fn portable_settings_rows(rows: Vec<(String, String)>) -> Vec<serde_json::Value> {
    rows.into_iter()
        .filter(|(key, _)| is_portable_settings_key(key))
        .map(|(key, value)| serde_json::json!({ "key": key, "value": value }))
        .collect()
}

/// Ingress arm, the mirror of [`portable_settings_rows`]: the row's key and
/// value, or `None` when the row is unreadable or must not be restored.
///
/// A `None` here is a REFUSAL by [`IngestPolicy::PortablePackage`], not an
/// error: the caller warns and continues, exactly as `set_with_policy` does.
fn importable_settings_row(row: &serde_json::Value) -> Option<(&str, &str)> {
    let key = row.get("key").and_then(|v| v.as_str())?;
    let value = row.get("value").and_then(|v| v.as_str())?;
    if is_portable_settings_key(key) {
        Some((key, value))
    } else {
        warn_refused_settings_key(key);
        None
    }
}

/// Serialize one export arm into the JSON array [`kasirmu_core::kasirpkg::KasirpkgPayload`] carries —
/// or fail, naming the arm.
///
/// O-M50. The arms used to read
/// `serde_json::to_value(&rows).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()`,
/// which has TWO silent failure modes and reported success through both:
///
/// * `to_value(..)` returned `Err` — e.g. a `Currency` whose three bytes are
///   not UTF-8, which is a REAL failure of its hand-written `Serialize` impl
///   (`foundation/src/money.rs`). A database-resident value made the arm a
///   silently EMPTY array: the package was written, the command exited 0, and
///   it reported an export containing zero products — indistinguishable from a
///   store that has none.
/// * `to_value(..)` returned `Ok` but not an array — unreachable while every
///   arm is a `Vec`, and `unwrap_or_default()` would have hidden the day one
///   stopped being one.
///
/// Both now propagate. The CLI reports failure the way the rest of this crate
/// does (see `main.rs` and `error.rs`): `anyhow::Result` travels out of `run()`,
/// `main` returns it, and the process exits NON-ZERO with Rust's default report
/// on stderr. The `.context` names the arm, so the operator learns which data
/// type failed without a backtrace.
///
/// The serde round-trip stays: the payload is `Vec<serde_json::Value>`, so
/// this helper serializes the rows by REFERENCE (no clone of them) and moves
/// the array in — the deep clone the ledger also names is gone, and
/// `ExportError` is the one thing `serde_json::ArrayFromIter`'s `FromIterator`
/// cannot express.
fn export_arm<T: Serialize>(rows: &[T], arm: &'static str) -> Result<Vec<serde_json::Value>> {
    match serde_json::to_value(rows).with_context(|| format!("serializing {arm} for export"))? {
        serde_json::Value::Array(items) => Ok(items),
        other => Err(anyhow::anyhow!(
            "serializing {arm} for export produced {}, not a JSON array — refusing to write \
             a package that would silently carry zero {arm} rows",
            json_kind(&other)
        )),
    }
}

/// The JSON kind of `value`, for the error message in [`export_arm`]. A bare
/// `{value:?}` would print a whole table into the terminal.
fn json_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}

/// Export store data to an encrypted .kasirpkg file.
pub(crate) fn run_export_kasirpkg(
    conn: &Connection,
    output: &str,
    types_str: &str,
    password: &str,
) -> Result<()> {
    use kasirmu_core::kasirpkg::{KasirpkgPayload, export_kasirpkg};

    let store = Store::new(conn);

    // Parse which data types to include.
    //
    // `all` is the only wildcard; every other token must name a known arm.
    // Treating unknown names as a non-match (the retired behaviour) wrote a
    // package with every arm empty and exited 0, so a typo like `--types
    // product` was indistinguishable from a valid export of an empty store.
    let normalized = types_str.trim().to_lowercase();
    let all_types = normalized == "all";
    let known_types = [
        "products",
        "categories",
        "sales",
        "customers",
        "users",
        "settings",
    ];
    let requested: Vec<String> = if all_types {
        vec![]
    } else {
        normalized
            .split(',')
            .map(|s| s.trim().to_string())
            .collect()
    };
    if !all_types {
        // CLI-EXPORT-ALL-MIXED-01: `--types all,products` was refused as
        // "unknown --types value(s): all; accepted types: all, products, …" —
        // the refusal named `all` as unknown while the very same line listed
        // `all` as accepted, so a caller reading the error could not tell
        // whether to drop `all` or keep it. `all` is the wildcard and is only
        // meaningful on its own (the bridge resolver refuses it beside a
        // named arm for the same reason); say that instead of calling it
        // unknown.
        if requested.iter().any(|name| name == "all") {
            anyhow::bail!(
                "--types all must be used on its own; remove it to select named types (got: {})",
                requested.join(", ")
            );
        }
        let unknown: Vec<&str> = requested
            .iter()
            .filter(|name| !known_types.contains(&name.as_str()))
            .map(|name| {
                if name.is_empty() {
                    "<empty>"
                } else {
                    name.as_str()
                }
            })
            .collect();
        if !unknown.is_empty() {
            anyhow::bail!(
                "unknown --types value(s): {}; accepted types: all, {}",
                unknown.join(", "),
                known_types.join(", ")
            );
        }

        // CLI-EXPORT-DUPLICATE-TYPES-01: `--types products,products` is
        // accepted (each arm is a membership test), but a duplicated token is
        // almost always a copy-paste slip — and it hides whether the caller
        // meant a third arm and lost it. Refuse the repeat by name rather
        // than silently deduplicating, matching the unknown-token arm above.
        let mut seen: Vec<&str> = Vec::new();
        let mut duplicates: Vec<&str> = Vec::new();
        for name in &requested {
            if seen.contains(&name.as_str()) {
                if !duplicates.contains(&name.as_str()) {
                    duplicates.push(name.as_str());
                }
            } else {
                seen.push(name.as_str());
            }
        }
        if !duplicates.is_empty() {
            anyhow::bail!(
                "duplicate --types value(s): {}; list each type once (accepted: all, {})",
                duplicates.join(", "),
                known_types.join(", ")
            );
        }
    }

    let wants = |name: &str| all_types || requested.iter().any(|r| r == name);

    // CLI-EXPORT-SELF-TARGET-01: the package is written with `std::fs::write`,
    // which truncates whatever is at `output` — and `--db live.db export -o
    // live.db` pointed it at the SQLite store itself, overwriting the database
    // with an encrypted package and exiting 0. Refuse BEFORE reading the store
    // or encrypting anything, comparing canonicalized paths so `./live.db` and
    // a symlink are caught too. CLI-EXPORT-SIDECAR-TARGET-01: the live `-wal`
    // / `-shm` sidecars belong to the store just as much — overwriting
    // `live.db-wal` with the package left the next connection failing with
    // `disk I/O error` — so the shared predicate covers them as well.
    if let Some(source) = conn.path().filter(|p| !p.is_empty()) {
        let source = std::path::Path::new(source);
        let output = std::path::Path::new(output);
        if kasirmu_core::db::recovery::path_targets_live_database(source, output) {
            anyhow::bail!(
                "export output '{}' is the same file as the live database (or one of its sidecars); choose a different --output path — writing the package here would overwrite the store",
                output.display()
            );
        }
    }

    eprintln!("exporting data...");

    // Collect data from the database.
    let products = if wants("products") {
        let prods = store.list_products()?;
        export_arm(&prods, "products")?
    } else {
        vec![]
    };

    let categories = if wants("categories") {
        let cats = store.list_categories()?;
        export_arm(&cats, "categories")?
    } else {
        vec![]
    };

    let sales = if wants("sales") {
        // CLI-EXPORT-SALES-LINES-01: `Store::list_sales()` returns headers with
        // `lines: Vec::new()` (its row mapper deliberately leaves the child
        // rows out). Serialising that list exported every sale with an empty
        // `lines` array while `line_count` still claimed N items, so a
        // restore/import produced a sale with `line_count = 5` and ZERO
        // `sale_lines` rows — the line detail was lost silently and the
        // total no longer matched what the receipt showed. Load each sale
        // through `get_sale`, whose query appends the ordered lines, so the
        // package carries the detail it promises. One query per sale is fine
        // for a CLI export; the alternative (a bulk line query) is a core API
        // change left for later.
        let sales_list = store.list_sales()?;
        let mut full = Vec::with_capacity(sales_list.len());
        for header in &sales_list {
            // The row can disappear between the two reads; skipping it beats
            // exporting a header with no lines again.
            if let Some(sale) = store.get_sale(&header.id)? {
                full.push(sale);
            }
        }
        Some(export_arm(&full, "sales")?)
    } else {
        None
    };

    let customers = if wants("customers") {
        let custs = store.list_customers()?;
        Some(export_arm(&custs, "customers")?)
    } else {
        None
    };

    let users = if wants("users") {
        let mut usrs = store.list_users()?;
        // The `pin_hash` column is selected by `Store::list_users` and the
        // `User` struct serializes it, so a wholesale `to_value` would carry
        // every staff account's Argon2 PHC verifier into a file designed to
        // travel between installs. The value is DEAD WEIGHT on import — both
        // import arms write `''` and land the user inactive — so it is blanked
        // rather than omitted: omitting it fails
        // `serde_json::from_value::<User>` (the field has no
        // `#[serde(default)]`). Since IMPORT-04 the import arms fail loudly
        // on a row they cannot decode, so omission would abort a restore of
        // this package; blanking keeps the key present and readable while the
        // import still writes `''`.
        for u in &mut usrs {
            u.pin_hash.clear();
        }
        Some(export_arm(&usrs, "users")?)
    } else {
        None
    };

    let settings = if wants("settings") {
        // MED-2 invariant, CLI arm: the whole settings table is read, but only
        // portable rows are kept — credentials, device-bound identities and
        // lifecycle-manager keys are dropped by the shared policy gate.
        // `load_all` is UNFILTERED on purpose (`load_features` /
        // `prune_stale_features` read through it), so the filtering has to
        // happen HERE: this is `Settings::load_exportable`'s job, and the line
        // below is where it moves once `kasirmu-core` delegates that accessor.
        let rows = kasirmu_core::Settings::load_all(conn)?;
        let total = rows.len();
        let kept = portable_settings_rows(rows);
        let dropped = total - kept.len();
        if dropped > 0 {
            eprintln!("  {dropped} secret/device-bound settings row(s) withheld from the package");
        }
        Some(kept)
    } else {
        None
    };

    // Collect feature flags for header metadata.
    let reg = store.load_features()?;
    let features: HashMap<String, String> = reg.to_settings_rows().into_iter().collect();

    // Build data_types list.
    let mut data_types: Vec<String> = Vec::new();
    if wants("products") {
        data_types.push("products".into());
    }
    if wants("categories") {
        data_types.push("categories".into());
    }
    if wants("sales") {
        data_types.push("sales".into());
    }
    if wants("customers") {
        data_types.push("customers".into());
    }
    if wants("users") {
        data_types.push("users".into());
    }
    if wants("settings") {
        data_types.push("settings".into());
    }

    // Capture the per-arm counts before the payload takes ownership of the
    // vectors; the JSON result is printed after the package is encrypted.
    let arm_counts = serde_json::json!({
        "products": products.len(),
        "categories": categories.len(),
        "sales": sales.as_ref().map(Vec::len),
        "customers": customers.as_ref().map(Vec::len),
        "users": users.as_ref().map(Vec::len),
        "settings": settings.as_ref().map(Vec::len),
    });

    let payload = KasirpkgPayload {
        products,
        categories,
        sales,
        customers,
        users,
        settings,
    };

    let store_name = store
        .get_store_name()?
        .unwrap_or_else(|| "kasir.mu Store".into());

    eprintln!("  encrypting with Argon2id + AES-256-GCM...");
    // `data_types` moves into the header inside `export_kasirpkg`; the JSON
    // result below still needs the same list.
    let exported_types = data_types.clone();
    let kasirpkg_bytes = export_kasirpkg(
        password,
        &store_name,
        // CLI-KASIRPKG-APP-VERSION-01: this literal was frozen at `0.0.1`
        // long after the workspace moved past it, so every `kasir export`
        // package told whoever opened it that a `0.0.1` build produced it.
        // The header's `app_version` is documented as "kasir.mu version
        // that created this export"; the crate's own compile-time version is
        // the only truthful source.
        env!("CARGO_PKG_VERSION"),
        data_types,
        features,
        &payload,
    )
    .context("encrypting export")?;

    // CLI-BACKUP-EXPORT-OUTPUT-PARENT-01: the parent directory of the output
    // path may not exist yet; `std::fs::write` used to fail with a raw
    // `No such file or directory (os error 2)`. Create it like the GUI export
    // does. The self-target guard above already ran, so creating a directory
    // can never race a live store here.
    super::ensure_output_parent(output)?;
    std::fs::write(output, &kasirpkg_bytes).with_context(|| format!("writing {output}"))?;

    eprintln!("exported to {output} ({} bytes)", kasirpkg_bytes.len());
    if crate::output::is_json() {
        crate::output::json(&serde_json::json!({
            "ok": true,
            "output": output,
            "bytes": kasirpkg_bytes.len(),
            "types": exported_types,
            "products": arm_counts["products"].clone(),
            "categories": arm_counts["categories"].clone(),
            "sales": arm_counts["sales"].clone(),
            "customers": arm_counts["customers"].clone(),
            "users": arm_counts["users"].clone(),
            "settings": arm_counts["settings"].clone(),
        }))?;
    }
    Ok(())
}

/// Decode a product's raw currency bytes as UTF-8, returning a recoverable
/// error instead of panicking when an imported `.kasirpkg` carries non-UTF-8
/// currency bytes (RUST-07: recoverable user-supplied input).
pub(crate) fn currency_to_utf8(product: &kasirmu_core::Product) -> Result<String> {
    std::str::from_utf8(&product.price.currency.0)
        .map(|s| s.to_owned())
        .map_err(|e| {
            anyhow::anyhow!(
                "product {} has invalid (non-UTF-8) currency: {e}",
                product.sku
            )
        })
}

/// Decode one row of an import arm, naming the arm and the 1-based row
/// position when the JSON does not match the current row shape.
///
/// IMPORT-04: the five import arms used to be `if let Ok(row) =
/// serde_json::from_value::<T>(val)`, which turned a drifted or hand-edited
/// row into a silent skip. The whole type then imported zero rows, the
/// counters said zero, and the command exited 0 — indistinguishable from a
/// package that never carried that type. The export side was hardened
/// against this shape by O-M50; the import side now fails the same way: the
/// `?` aborts the import transaction, so nothing from a package that cannot
/// be decoded is committed, and the error names the arm and row.
fn decode_import_row<T: serde::de::DeserializeOwned>(
    val: serde_json::Value,
    arm: &'static str,
    row: usize,
) -> Result<T> {
    serde_json::from_value(val)
        .with_context(|| format!("decoding {arm} row {row} of the import package"))
}

/// Require the target store to carry the schema the import writes into.
///
/// The read lanes refuse a `--db` path they would have to create, but an
/// empty SQLite file (or a stray SQLite database) passes that check; the
/// import then fails on the first table it touches with `no such table:
/// categories`. CLI-FOREIGN-SETTINGS-TABLE-01: checking only for `settings`
/// let any foreign SQLite file with a table of that name pass, and the import
/// then died inside the transaction or on a role lookup. The shared
/// `require_migrated_schema` now requires every core store table.
fn require_migrated_store(conn: &Connection) -> Result<()> {
    let path = conn
        .path()
        .map(|p| p.to_string())
        .unwrap_or_else(|| "<unknown path>".to_string());
    let missing = crate::commands::missing_core_store_tables(conn, &path)?;
    if missing.is_empty() {
        return Ok(());
    }
    let note = crate::commands::missing_core_tables_note(&missing);
    anyhow::bail!(
        "the database at {path} is not a migrated kasir.mu store ({note}); import writes into an existing seeded store and never creates the schema. Run `kasir init-db --db {path}` (it applies the pending migrations and seeds the built-in roles and admin user), or point --db at a real store, and retry. Nothing was imported."
    );
}

/// CLI-IMPORT-MIGRATED-ONLY-ROLES-MISSING-01: `require_migrated_store` only
/// checks the `settings` table, so a store created by `kasir migrate` alone
/// passes it — with a completely empty `roles` table. A package user then hits
/// `resolve_import_role` inside the transaction and the import aborts with
/// "the import package assigns role 'role-owner' ... the built-in fallback
/// role 'role-custom' is also missing", which never says how to fix the
/// target. Resolve every package user's role BEFORE the transaction opens:
/// when an unknown role cannot fall back because `role-custom` is absent, name
/// the real remedy (`kasir init-db --db <path>` seeds the built-in presets on a
/// fresh store, and the app's first-run provisioning seeds them on an
/// initialised one). Returns Ok when the target has the roles (or when the
/// package carries no users), keeping the existing in-transaction error for a
/// malformed user row.
fn require_import_roles_resolvable(
    conn: &Connection,
    users: &Option<Vec<serde_json::Value>>,
) -> Result<()> {
    let Some(users) = users else {
        return Ok(());
    };
    let store = Store::new(conn);
    for val in users {
        let Some(role_id) = val.get("role_id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if let Err(e) = store.resolve_import_role(role_id) {
            let path = conn
                .path()
                .map(|p| p.to_string())
                .unwrap_or_else(|| "<unknown path>".to_string());
            anyhow::bail!(
                "the import package assigns role '{role_id}', which this store does not have, and the built-in fallback role 'role-custom' is missing too (the store has the migrated schema but its built-in role presets were never seeded). Seed them by running `kasir init-db --db {path}` on a fresh store (it applies the migrations and seeds the presets), or open the store once in the app so its first-run provisioning runs, then retry. Nothing was imported. ({e})"
            );
        }
    }
    Ok(())
}

/// Outcome counters of one import run.
///
/// `records_written` counts rows the transaction actually INSERTED or UPDATED;
/// `sales_skipped` counts package sales that already existed in the target and
/// were left untouched (the sales arm never updates an existing sale). A
/// skipped sale used to be incremented into the written total too, so a
/// re-import reported "62 records written" while writing zero rows
/// (CLI-IMPORT-SKIPPED-SALES-COUNT-01).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImportSummary {
    /// Rows actually inserted or updated by this import.
    pub(crate) records_written: i64,
    /// Package sales skipped because the target already carried that id.
    pub(crate) sales_skipped: i64,
}

impl ImportSummary {
    /// The sentence printed after a committed import.
    pub(crate) fn completion_line(&self) -> String {
        format!(
            "import complete — {} records written.",
            self.records_written
        )
    }
}

/// The JSON summary of one package, shared by the dry-run and committed paths.
fn package_summary_json(
    header: &kasirmu_core::kasirpkg::KasirpkgHeader,
    payload: &kasirmu_core::kasirpkg::KasirpkgPayload,
    dry_run: bool,
) -> serde_json::Value {
    serde_json::json!({
        "ok": true,
        "dry_run": dry_run,
        "store_name": header.store_name,
        "app_version": header.app_version,
        "created_at": header.created_at,
        "types": header.data_types,
        "products": payload.products.len(),
        "categories": payload.categories.len(),
        "sales": payload.sales.as_ref().map(Vec::len),
        "customers": payload.customers.as_ref().map(Vec::len),
        "users": payload.users.as_ref().map(Vec::len),
        "settings": payload.settings.as_ref().map(Vec::len),
    })
}

/// Import data from an encrypted .kasirpkg file.
pub(crate) fn run_import_kasirpkg(
    conn: &Connection,
    input: &str,
    password: &str,
    dry_run: bool,
) -> Result<ImportSummary> {
    use kasirmu_core::kasirpkg::import_kasirpkg;

    eprintln!("reading {input}...");
    let data = std::fs::read(input).with_context(|| format!("reading {input}"))?;

    eprintln!("  decrypting...");
    let (header, payload) = import_kasirpkg(&data, password).context("decrypting import file")?;
    // Counts must be taken before the write arms consume the payload vectors.
    let summary_base = package_summary_json(&header, &payload, false);

    // Metadata is human output; JSON consumers get the same facts from the
    // summary object printed on the dry-run and committed paths below.
    if !crate::output::is_json() {
        println!();
        println!("Store:      {}", header.store_name);
        println!("Version:    {}", header.app_version);
        println!("Created:    {}", header.created_at);
        println!("Types:      {}", header.data_types.join(", "));
        println!("Products:   {}", payload.products.len());
        println!("Categories: {}", payload.categories.len());
        if let Some(sales) = &payload.sales {
            println!("Sales:      {}", sales.len());
        }
        if let Some(customers) = &payload.customers {
            println!("Customers:  {}", customers.len());
        }
        if let Some(users) = &payload.users {
            println!("Users:      {}", users.len());
        }
        if let Some(settings) = &payload.settings {
            println!("Settings:   {}", settings.len());
        }
        println!();
    }

    // CLI-IMPORT-UNMIGRATED-STORE-01: an import into a file that exists but
    // has not been migrated (an empty SQLite database, or any other SQLite
    // file) died with `no such table: categories` / "Error code 1: SQL error
    // or missing database", while `--dry-run` exited 0 because it never
    // touches a table. Refuse the non-dry-run import BEFORE the transaction
    // opens, naming the missing schema instead of the first table the
    // payload happens to hit; `--dry-run` keeps printing the package
    // metadata (it is a read of the package, not of the target).
    if !dry_run {
        require_migrated_store(conn)?;
        require_import_roles_resolvable(conn, &payload.users)?;
    }

    if dry_run {
        if crate::output::is_json() {
            crate::output::json(&package_summary_json(&header, &payload, true))?;
        } else {
            println!("Dry-run mode — no data written.");
        }
        return Ok(ImportSummary::default());
    }

    // Write data to the database inside a single transaction.
    let store = Store::new(conn);
    let tx = conn
        .unchecked_transaction()
        .context("starting import transaction")?;

    // O-M49: ONE timestamp for the whole import. Previously every row of
    // every table minted its own `chrono::Utc::now()` RFC-3339 string — up to
    // three per row on the insert paths. That was never a semantic: the value
    // only reaches `created_at` / `updated_at`, which are NOT part of any
    // conflict target (the targets are `categories.id`, `products.sku`,
    // `customers.id` and `users.id`) and are never compared for ordering
    // within an import, since every row here is stamped at the same instant by
    // construction. Hoisting also makes a bulk import's `updated_at` monotone
    // in row order instead of racing the clock row by row.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // `i64`, not `usize`: the counters live inside the `if let Ok(..)` arms
    // below, several of them inside statements that borrow `tx` mutably, so
    // they are `Cell`s. `Cell<i64>` needs no `Copy` trick and mirrors the rest
    // of this crate's row counters.
    let total = std::cell::Cell::new(0i64);
    // Products whose package category reference is satisfiable by neither the
    // package nor the target store: they are imported uncategorised (the
    // foreign key would otherwise abort the whole import) and reported after
    // the commit.
    let mut products_without_category = 0usize;
    // CLI-IMPORT-SALE-TAX-RATE-FK-01: `sale_lines.tax_rate_id` is a foreign
    // key to `tax_rates(id)`, and tax rates are NOT an exported arm. A package
    // from a store that applied a tax rate (e.g. tax-ppn-11) imported into a
    // freshly migrated store (which has no tax_rates rows) died with
    // `FOREIGN KEY constraint failed` and rolled the whole import back. Null
    // the dangling reference on the line and report the count after commit,
    // mirroring `products_without_category` above.
    let mut lines_without_tax_rate = 0usize;
    // CLI-IMPORT-SALE-CUSTOMER-FK-01: `sales.customer_id` is a foreign key to
    // `customers(id)`. A `--types sales`-only package (or any package whose
    // customer arm does not carry the referenced customer) imported into a
    // store without that customer died with `FOREIGN KEY constraint failed`
    // and rolled back the whole import. Null the dangling link and report the
    // count after commit, mirroring `products_without_category` and
    // `lines_without_tax_rate`.
    let mut sales_without_customer = 0usize;
    // F10 (round 113): the header's `line_count` is package data too, and nothing
    // compared it with the lines actually written. A package whose header claims
    // 5 lines while carrying 2 (an older export, a hand-edited file) imported a
    // sale whose history row says 5 and whose detail shows 2 -- the exact
    // disagreement CLI-EXPORT-SALES-LINES-01 recorded on the export side. The
    // rows written are the truth, so the count is reconciled to them here and
    // the drift is reported rather than imported silently.
    let mut sales_with_line_count_drift = 0usize;
    // F11 (round 114): captured before the arms are consumed, so the post-commit
    // notes can talk about what this package actually carried.
    let payload_had_products = !payload.products.is_empty();
    let payload_had_sales = payload.sales.is_some();
    // IMPORT-05: package roles this install does not have, substituted with
    // the built-in zero-grant `role-custom` preset. Reported after the commit,
    // like the uncategorised products above.
    let mut roles_substituted: Vec<(String, String)> = Vec::new();
    // CLI-IMPORT-SKIPPED-SALES-COUNT-01: existing sales skipped by the probe,
    // kept out of the written total and reported after the commit.
    let mut sales_skipped_total = 0i64;

    // ══ O-M49: one prepared upsert per row, not probe-then-write ═══════
    //
    // Every arm below used to run TWO statements per row — a `SELECT 1 … WHERE
    // <key>` existence probe and then an INSERT or an UPDATE chosen from its
    // result — against a statement that was re-compiled each time. The
    // conflict behaviour of that shape is REPLACE-ONLY: the INSERT branch ran
    // exactly when the row was absent, and the UPDATE branch wrote a FIXED
    // column list. So a re-import of the same package UPDATES an existing row
    // and never a second row, and each ON CONFLICT arm below preserves the
    // UPDATE branch's column list verbatim — DO UPDATE, never DO NOTHING.
    //
    // Each statement is hoisted out of its loop and prepared ONCE per table,
    // not once per row. The categories/products arms sit in their own scope so
    // their statement is dropped before the next arm prepares its own; the
    // remaining arms keep their statement alive until the end of the block,
    // because `payload.sales` / `.customers` / `.users` are moved out of it.
    //
    // The error contract is unchanged too. A unique-constraint violation
    // aborts the statement with `Err` and never runs the UPDATE branch, so
    // propagating it with `?` matches the pre-change control flow exactly —
    // including the fact that the whole transaction then rolls back.
    //
    // `now` (hoisted above) is bound once per row as an OWNED `String` clone
    // rather than re-formatted; one `Utc::now()` + RFC-3339 format for the
    // whole import instead of up to three per row.

    // ── Categories ──────────────────────────────────────────────
    {
        // Conflict target: `categories.id` (TEXT PRIMARY KEY). NOTE the other
        // unique key on this table is `categories.name` (NOT NULL UNIQUE): a
        // row whose id is new but whose name collides still fails with
        // SQLITE_CONSTRAINT_UNIQUE — same as the old INSERT branch, which had
        // no ON CONFLICT clause at all.
        let mut upsert = tx.prepare_cached(
            "INSERT INTO categories (id, name, colour) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, colour = excluded.colour",
        )?;
        for (row, val) in payload.categories.into_iter().enumerate() {
            let cat: kasirmu_core::Category = decode_import_row(val, "categories", row + 1)?;
            let colour = if cat.colour.is_empty() {
                "#6366f1"
            } else {
                cat.colour.as_str()
            };
            upsert.execute(rusqlite::params![cat.id, cat.name, colour])?;
            total.set(total.get() + 1);
        }
    }

    // ── Products ────────────────────────────────────────────────
    {
        // Conflict target: `products.sku`. The PRIMARY KEY is `id` and the
        // per-tenant unique index is `(tenant_id, sku)` — but `sku` carries no
        // unique index of its own any more, so the old `WHERE sku = ?` probe
        // already treated sku as the row identity and the inserted `id` was
        // never checked. DO UPDATE on (tenant_id, sku) keeps that: the import
        // writes only `tenant_id = 'default'` rows (the column is omitted from
        // the INSERT, so its DEFAULT applies), and within that tenant the
        // upsert matches the probe's answer for "the row with this sku".
        //
        // The UPDATE arm writes the payload catalogue columns plus
        // `updated_at`. `id`, `created_at`, `is_active` and `version` are
        // CREATE-only: `created_at` records when this install first saw the
        // row, and whether a retired product stays retired is a local
        // merchandising decision the package must not overrule (the IMPORT-01
        // policy for `users.is_active`). `price_updated_at` follows the local
        // price: it moves only when this import actually changes price_minor or
        // currency, mirroring create_product's CASE.
        //
        // IMPORT-03: the export serialises the whole Product struct, so writing
        // only the eight legacy columns reset product_type to 'retail',
        // track_serial and cost_minor to 0, and dropped brand, rack_location,
        // notes, unit and price_updated_at. `ProductType::tracks_inventory()`
        // is true only for Retail, so a restaurant catalogue restored this way
        // demanded finished-goods stock it never tracks, and cost_minor = 0
        // zeroed COGS on every future sale.
        //
        // `default_supplier_id` is deliberately absent from BOTH arms:
        // suppliers are not a package type, so the id may name a row that does
        // not exist here and the foreign key would abort the whole import.
        let mut upsert = tx.prepare_cached(
            "INSERT INTO products (
                 id, sku, name, price_minor, currency, category_id, barcode,
                 created_at, updated_at, price_updated_at, track_serial, product_type,
                 cost_minor, brand, rack_location, notes, unit, is_active, version
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
             ON CONFLICT(tenant_id, sku) DO UPDATE SET
                 name = excluded.name,
                 price_minor = excluded.price_minor,
                 currency = excluded.currency,
                 category_id = excluded.category_id,
                 barcode = excluded.barcode,
                 updated_at = excluded.updated_at,
                 product_type = excluded.product_type,
                 track_serial = excluded.track_serial,
                 cost_minor = excluded.cost_minor,
                 brand = excluded.brand,
                 rack_location = excluded.rack_location,
                 notes = excluded.notes,
                 unit = excluded.unit,
                 price_updated_at = CASE
                     WHEN products.price_minor <> excluded.price_minor
                       OR products.currency <> excluded.currency
                     THEN excluded.price_updated_at
                     ELSE products.price_updated_at
                 END",
        )?;
        // The categories arm above has already written the package rows, so
        // this set is the target catalog AFTER the import half that can create
        // categories. A product referencing anything else is written with a
        // NULL category instead of tripping the foreign key.
        let existing_categories: std::collections::HashSet<String> = {
            let mut stmt = tx.prepare_cached("SELECT id FROM categories")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let collected: std::result::Result<std::collections::HashSet<String>, _> =
                rows.collect();
            collected?
        };
        for (row, val) in payload.products.into_iter().enumerate() {
            let product: kasirmu_core::Product = decode_import_row(val, "products", row + 1)?;
            {
                // `?` on purpose: a non-UTF-8 currency is still a hard error
                // and still aborts the whole import (RUST-07), and the old
                // code only reached the conversion after the probe succeeded —
                // now it runs unconditionally, one `from_utf8` earlier.
                let cur_str = currency_to_utf8(&product)?;
                let category_id = match product.category_id {
                    Some(id) if existing_categories.contains(&id) => Some(id),
                    Some(id) => {
                        products_without_category += 1;
                        tracing::warn!(
                            sku = %product.sku,
                            category = %id,
                            "product references a category the package and target do not have; importing it uncategorised"
                        );
                        None
                    }
                    None => None,
                };
                // An older package (or Product::new) carries an empty
                // price_updated_at; the row is being created now, so stamp the
                // import time instead of the empty sentinel.
                let price_updated_at = if product.price_updated_at.is_empty() {
                    now.clone()
                } else {
                    product.price_updated_at.clone()
                };
                upsert.execute(rusqlite::params![
                    product.id,
                    product.sku.to_string(),
                    product.name,
                    product.price.minor_units,
                    cur_str,
                    category_id,
                    product.barcode.as_ref().map(|b| b.as_str()),
                    now,
                    now,
                    &price_updated_at,
                    product.track_serial,
                    product.product_type.as_str(),
                    product.cost_minor,
                    product.brand,
                    product.rack_location,
                    product.notes,
                    product.unit,
                    product.is_active,
                    product.version,
                ])?;
                total.set(total.get() + 1);
            }
        }
    }

    // ── Customers ───────────────────────────────────────────────
    if let Some(customers) = payload.customers {
        // Conflict target: `customers.id` (TEXT PRIMARY KEY). The only unique
        // index on the table; email/phone/store are merely indexed.
        //
        // CLI-KASIRPKG-FRESH-CUSTOMER-BALANCE-01: the INSERT path carries the
        // package's balance (`loyalty_points`, `total_spent_minor`, `currency`)
        // — a fresh restore must not wipe the customer's lifetime spend or
        // points to the schema defaults ("loyalty_points=0, total_spent_minor=0,
        // currency='USD'" is what the packaged Customer carries when it never
        // had any, so the fixture values still round-trip). The UPDATE arm
        // writes name/email/phone/notes/updated_at and nothing else: a
        // re-import over a live customer must not overwrite a balance that
        // moved on this install, exactly as before.
        let mut upsert = tx.prepare_cached(
            "INSERT INTO customers (id, name, email, phone, notes, loyalty_points, total_spent_minor, currency, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 email = excluded.email,
                 phone = excluded.phone,
                 notes = excluded.notes,
                 updated_at = excluded.updated_at",
        )?;
        for (row, val) in customers.into_iter().enumerate() {
            let cust: kasirmu_core::Customer = decode_import_row(val, "customers", row + 1)?;
            let email_str = cust.email.map(|e| e.to_string());
            let phone_str = cust.phone.map(|p| p.to_string());
            let currency = if cust.currency.trim().is_empty() {
                "USD".to_owned()
            } else {
                cust.currency
            };
            upsert.execute(rusqlite::params![
                cust.id,
                cust.name,
                email_str,
                phone_str,
                cust.notes,
                cust.loyalty_points,
                cust.total_spent_minor,
                currency,
                now,
                now,
            ])?;
            total.set(total.get() + 1);
        }
    }

    // ── Sales ───────────────────────────────────────────────────
    if let Some(sales) = payload.sales {
        // Sales are the ONE type that still probes, and deliberately: the
        // write path is `Store::create_sale_in_tx` (CLI-1), which owns the
        // 22-column INSERT *and* the sale-lines loop behind a money validator.
        // A bare `INSERT … ON CONFLICT` here would have to duplicate that
        // private SQL or silently drop the lines. The skip semantics are also
        // not a conflict target's to decide: a sale already present is NOT
        // updated at all, so this stays DO NOTHING-by-probe rather than
        // DO UPDATE. Removing this probe is a change to `kasirmu-core`'s API,
        // not to this file.
        let mut exists = tx.prepare_cached("SELECT 1 FROM sales WHERE id = ?1")?;
        let mut sales_skipped = 0i64;
        let existing_tax_rates: std::collections::HashSet<String> = {
            let mut stmt = tx.prepare_cached("SELECT id FROM tax_rates")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let collected: std::result::Result<std::collections::HashSet<String>, _> =
                rows.collect();
            collected?
        };
        let existing_customers: std::collections::HashSet<String> = {
            let mut stmt = tx.prepare_cached("SELECT id FROM customers")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let collected: std::result::Result<std::collections::HashSet<String>, _> =
                rows.collect();
            collected?
        };
        for (row, val) in sales.into_iter().enumerate() {
            let mut sale: kasirmu_core::Sale = decode_import_row(val, "sales", row + 1)?;
            if exists.exists(rusqlite::params![sale.id])? {
                // The sales arm is probe-and-skip by design: an existing sale
                // is never updated and no line is written. Count it as
                // skipped, never as a written record.
                sales_skipped += 1;
                continue;
            }
            {
                if sale
                    .customer_id
                    .as_ref()
                    .is_some_and(|id| !existing_customers.contains(id))
                {
                    sale.customer_id = None;
                    sales_without_customer += 1;
                }
                for line in &mut sale.lines {
                    if let Some(rate_id) = line.tax_rate_id.take() {
                        if existing_tax_rates.contains(&rate_id) {
                            line.tax_rate_id = Some(rate_id);
                        } else {
                            lines_without_tax_rate += 1;
                        }
                    }
                }
                // CLI-1 fix: use the tx-aware variant — the previous
                // `store.create_sale` opened a nested transaction on the
                // same connection ("cannot start a transaction within a
                // transaction") and rolled the whole import back.
                // The row goes through the same money validators every settlement
                // door uses, so a package whose sale carries an incoherent
                // tender-currency triple is refused here rather than poisoning this
                // store's base-currency reports. Name the sale: a bare field name
                // would not tell the operator which row of a multi-thousand-sale
                // package to repair.
                let carried_lines = sale.lines.len() as i64;
                if sale.line_count != carried_lines {
                    sales_with_line_count_drift += 1;
                    sale.line_count = carried_lines;
                }
                store
                    .create_sale_in_tx(&tx, &sale)
                    .map_err(|e| anyhow::anyhow!("importing sale {}: {e}", sale.id))?;
            }
            total.set(total.get() + 1);
        }
        sales_skipped_total = sales_skipped;
    }

    // ── Users ───────────────────────────────────────────────────
    if let Some(users) = payload.users {
        // Conflict target: `users.id` (TEXT PRIMARY KEY). `users.username` is
        // NOT plain-UNIQUE any more — migration 20260815 replaced it with
        // `(tenant_id, username)` — so as with products the row identity the
        // old `WHERE id = ?` probe used is preserved by keying the upsert on
        // id, and a username collision from a DIFFERENT id still errors
        // (SQLITE_CONSTRAINT_UNIQUE) instead of being absorbed — which is what
        // the old INSERT branch did too.
        //
        // TWO column lists, on purpose, and the asymmetry is the OLD
        // asymmetry, not a new one:
        //   * INSERT path writes `pin_hash = ''` and `is_active = 0` — the
        //     exported verifier is NEVER restored and the account lands
        //     inactive (PIN reset required). See the long note below.
        //   * DO UPDATE path does NOT touch either column. It writes
        //     username/display_name/role_id/updated_at only, so an existing
        //     local account keeps its verifier AND its active flag — the old
        //     UPDATE arm wrote exactly this list, so a re-import has never
        //     deactivated a logged-in user and must not start now.
        //
        // The INSERT-path note that used to live here, kept verbatim:
        //
        // The export DOES carry `pin_hash` — the users arm above serializes
        // `Store::list_users()` wholesale, whose SELECT includes the column,
        // and the payload is a pass-through. (A comment here previously
        // claimed the hash was absent from the export; it is not.)
        //
        // The INSERT path deliberately does NOT use the exported value: a
        // fresh install must not inherit another install's credential
        // verifier, so the column is written empty and the account lands
        // INACTIVE.
        //
        // Removing `pin_hash` from the export therefore needs
        // `#[serde(default)]` on `User::pin_hash` FIRST: the field has no
        // default, so `serde_json::from_value::<User>` fails on a row that
        // omits it, and since IMPORT-04 that failure aborts the import —
        // pinned by
        // `platform/core/src/staff_tests.rs::user_deserialization_requires_pin_hash`.
        let mut upsert = tx.prepare_cached(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES (?1, ?2, '', ?3, ?4, 0, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                 username = excluded.username,
                 display_name = excluded.display_name,
                 role_id = excluded.role_id,
                 updated_at = excluded.updated_at",
        )?;
        // IMPORT-02: the assignment is what the permission gate reads first
        // (`crates/kasirmu-core/src/db/staff.rs:484`), so the `role_id` written
        // above must reach it too. Mirrors `update_user_in_tx`: ON CONFLICT
        // moves ONLY the role and `updated_at`, leaving any branch/workspace
        // scope alone, and the INSERT form seeds the global/all/all default.
        let mut assignments = tx.prepare_cached(
            "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, updated_at)
             VALUES (?1, ?2, 'global', 'all', 'all', ?3)
             ON CONFLICT(user_id) DO UPDATE SET role_id = excluded.role_id, updated_at = excluded.updated_at",
        )?;
        for (row, val) in users.into_iter().enumerate() {
            let user: kasirmu_core::User = decode_import_row(val, "users", row + 1)?;
            // IMPORT-05: roles are not an exported arm, so a package role the
            // target lacks (an install-authored custom role) would otherwise
            // make `users.role_id` / `assignments.role_id` fail the foreign
            // key and abort the WHOLE restore. Resolve against this install's
            // live roles and fall back to the zero-grant built-in `role-custom`.
            let role = Store::new(&tx).resolve_import_role(&user.role_id)?;
            if let Some(original) = role.fallback.as_deref() {
                roles_substituted.push((original.to_owned(), role.role_id.clone()));
            }
            upsert.execute(rusqlite::params![
                user.id,
                user.username,
                user.display_name,
                role.role_id,
                now,
                now,
            ])?;
            assignments.execute(rusqlite::params![user.id, role.role_id, now])?;
            total.set(total.get() + 1);
        }
    }

    // ── Settings ────────────────────────────────────────────────
    // Symmetric with the export arm above: a package written by an OLDER
    // build (or hand-edited, or built by an attacker who knows the shared
    // password) still carries credentials, device ids and manager-owned keys,
    // and restoring one must not silently swap this install's signing secret,
    // license key or machine fingerprint. Every row is therefore admitted or
    // refused by [`IngestPolicy::PortablePackage`] inside
    // [`importable_settings_row`] BEFORE any write is attempted — a refused
    // row writes NOTHING and the batch continues; only an admitted row
    // reaches `Settings::set`. No raw `Settings::set` on this path is ever
    // reached by a key the policy would refuse.
    let mut settings_skipped = 0usize;
    let mut settings_failed = 0usize;
    if let Some(ref settings) = payload.settings {
        for val in settings {
            match importable_settings_row(val) {
                Some((key, value)) => {
                    // CLI-A: a FAILED write must not be counted as imported. The
                    // previous `let _ = Settings::set(...)` discarded the error
                    // and still incremented `total`, so the summary reported a
                    // record the database never received. Every other data type
                    // in this function propagates with `?`; a settings row is
                    // admitted by policy and then may still fail, which is
                    // neither a refusal nor a success.
                    match Settings::set(&tx, key, value) {
                        Ok(()) => total.set(total.get() + 1),
                        Err(e) => {
                            settings_failed += 1;
                            tracing::warn!(
                                key = %key,
                                error = %e,
                                "settings row admitted by policy but failed to write"
                            );
                        }
                    }
                }
                None => settings_skipped += 1,
            }
        }
    }

    tx.commit().context("committing import transaction")?;

    if products_without_category > 0 {
        eprintln!(
            "  {products_without_category} product(s) imported WITHOUT a category: the package referenced a category row that neither the package nor this store carries. Assign them in the catalog after the import."
        );
    }
    if sales_without_customer > 0 {
        eprintln!(
            "  {sales_without_customer} sale(s) imported WITHOUT a customer_id: the package referenced a customer row that neither the package nor this store carries. The sale's money is intact; relink the customer in the history view if it matters."
        );
    }
    if sales_with_line_count_drift > 0 {
        eprintln!(
            "  {sales_with_line_count_drift} sale(s) imported with a line count reconciled to the rows: the package header claimed a different number of lines than it carried. The detail rows are authoritative; the history count now matches them."
        );
    }
    // F11 (round 114): the six arms are catalogue, sales, customers, staff and
    // settings -- NOT stock. The README calls the package a "backup snapshot",
    // and an operator restoring one is owed the truth before they trust an empty
    // shelf count: stock levels, inventory movements, purchases/payables, shifts
    // and refunds are not exported types, so a restore starts the inventory at
    // zero. This note prints only when the package carried catalogue or sales,
    // which are the arms that make an operator assume stock came with it.
    if payload_had_products || payload_had_sales {
        eprintln!(
            "  NOTE: a .kasirpkg carries catalogue and history, NOT stock. Stock levels, inventory movements, purchases, shifts and refunds are not exported types, so this store starts its inventory at zero for the imported catalogue. Re-count or receive stock after the restore; for a full database snapshot use `kasir backup`."
        );
    }
    if lines_without_tax_rate > 0 {
        eprintln!(
            "  {lines_without_tax_rate} sale line(s) imported WITHOUT a tax_rate_id: the package referenced a tax_rate row this store does not carry (tax rates are not an exported arm). The line's tax amount is still recorded; re-apply the rate in the catalog if it matters."
        );
    }
    if !roles_substituted.is_empty() {
        eprintln!(
            "  {} user(s) imported under role-custom: the package assigned a role this install does not have ({}). The role has no permissions; assign the right permissions in Staff after the import.",
            roles_substituted.len(),
            roles_substituted
                .iter()
                .map(|(original, fallback)| format!("{original} -> {fallback}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if settings_failed > 0 {
        eprintln!(
            "  {settings_failed} settings row(s) FAILED to write (admitted by policy, rejected by \
             the database) — the import is committed but those rows are missing; see the warnings above."
        );
    }
    if settings_skipped > 0 {
        eprintln!(
            "  {settings_skipped} settings row(s) skipped: secrets, device-bound ids \n             (machine_id, sync_terminal_id, local_api.secret, license.*, \n             gateway keys) and lifecycle-manager keys (local_api.*, lan_server.*) \n             never travel in a portable package (MED-2 / ingest policy)."
        );
    }
    if sales_skipped_total > 0 {
        eprintln!(
            "  {sales_skipped_total} sale(s) already present in this store and left untouched (an existing sale is never updated by an import; it is not counted as written)."
        );
    }
    let summary = ImportSummary {
        records_written: total.get(),
        sales_skipped: sales_skipped_total,
    };
    if crate::output::is_json() {
        let mut value = summary_base;
        value["records_written"] = serde_json::json!(summary.records_written);
        value["sales_skipped"] = serde_json::json!(summary.sales_skipped);
        crate::output::json(&value)?;
    }
    eprintln!("{}", summary.completion_line());
    Ok(summary)
}

#[cfg(test)]
#[path = "kasirpkg_tests.rs"]
mod tests;
