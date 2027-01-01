//! Encrypted `.kasirpkg` export/import commands.
//!
//! `run_export_kasirpkg` collects the requested data types and writes an
//! Argon2id + AES-256-GCM encrypted package; `run_import_kasirpkg` decrypts
//! and upserts everything inside a single transaction (CLI-1: sale rows
//! go through the tx-aware `Store::create_sale_in_tx`). `currency_to_utf8`
//! decodes a product's currency bytes recoverably (RUST-07).
//!
//! Settings rows are the one data type that is NOT whole-table portable:
//! both arms answer to the ONE sealed [`IngestPolicy::PortablePackage`],
//! the same policy the desktop bridge and the sync lane ask — egress
//! through [`is_portable_settings_key`] on the `load_all` rows, ingress
//! through the funnelled `Settings::set_with_policy` write. A `.kasirpkg` is carried to another install,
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
/// The ingress arm writes through the funnelled
/// `Settings::set_with_policy(.., IngestPolicy::PortablePackage)` (the
/// `kasirmu_core` delegation exists), so policy, key/value bounds and
/// table capacity are all enforced by the one accessor. This predicate
/// remains for the egress filter and for the ingress distinct-key
/// preflight, which must count admitted keys WITHOUT writing or
/// warning per row.
///
/// Deliberately NOT applied inside [`Settings::load_all`]: that accessor is
/// also internal (`Settings::load_features` and `prune_stale_features` read
/// through it), so filtering there would break feature pruning. The gate
/// belongs at this lane's call site.
fn is_portable_settings_key(key: &str) -> bool {
    IngestPolicy::PortablePackage.admits(key)
}

/// Egress arm: map `load_all` rows to export JSON, dropping every row the
/// portable gate refuses.
fn portable_settings_rows(rows: Vec<(String, String)>) -> Vec<serde_json::Value> {
    rows.into_iter()
        .filter(|(key, _)| is_portable_settings_key(key))
        .map(|(key, value)| serde_json::json!({ "key": key, "value": value }))
        .collect()
}

/// Ingress arm, the mirror of [`portable_settings_rows`]: the row's key
/// and value, or `None` when the row is unreadable. Admission is NOT
/// decided here — `Settings::set_with_policy` owns that verdict (and
/// the warn) at write time, so the bounds and capacity checks that
/// ride along with the policy cannot be bypassed by a lane-local gate.
fn settings_row(row: &serde_json::Value) -> Option<(&str, &str)> {
    let key = row.get("key").and_then(|v| v.as_str())?;
    let value = row.get("value").and_then(|v| v.as_str())?;
    Some((key, value))
}

/// Distinct admitted settings keys in a package arm, counted only up
/// to one past the table cap.
///
/// `set_with_policy` re-scans the settings table for its capacity
/// check on EVERY row, so feeding it a crafted arm with a million
/// distinct keys is quadratic work for rows the cap would refuse
/// anyway. The caller preflights with this count: past
/// [`kasirmu_core::settings::MAX_SETTINGS_KEYS`] distinct admitted
/// keys the whole arm is skipped aggregated (one refusal) instead.
/// Counting stops at cap + 1 — the exact excess is never needed.
fn distinct_admitted_settings_keys(settings: &[serde_json::Value]) -> usize {
    let cap = kasirmu_core::settings::MAX_SETTINGS_KEYS;
    let mut seen = std::collections::HashSet::new();
    for row in settings {
        if let Some((key, _value)) = settings_row(row)
            && is_portable_settings_key(key)
            && seen.insert(key)
            && seen.len() > cap
        {
            return seen.len();
        }
    }
    seen.len()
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
    let value =
        serde_json::to_value(rows).with_context(|| format!("serializing {arm} for export"))?;
    export_arm_value(value, arm)
}

/// The array-or-refuse decision of [`export_arm`], split out so the
/// refusal is reachable in tests: a slice always serializes to a JSON
/// array today, so without this seam the guard against a future arm
/// stopping being a `Vec` would be dead code no test could pin.
fn export_arm_value(value: serde_json::Value, arm: &'static str) -> Result<Vec<serde_json::Value>> {
    match value {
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

/// Refuse an export output path that already exists as something
/// other than a regular file.
///
/// `std::fs::write` to a FIFO blocks until a reader appears, so an
/// export pointed at a named pipe (or a symlink to one — metadata
/// follows the link) hung forever instead of refusing; a directory
/// or device is likewise never a package target. This is the export
/// twin of the import reader's regular-file refusal. A path that
/// does not exist yet is fine — the write creates it — and a symlink
/// to a regular file keeps the long-standing follow-and-truncate
/// behaviour.
fn refuse_non_regular_output(output: &str) -> Result<()> {
    if let Ok(metadata) = std::fs::metadata(output)
        && !metadata.is_file()
    {
        anyhow::bail!(
            "export output '{output}' is not a regular file; choose a different --output path"
        );
    }
    Ok(())
}

/// Write every byte, tolerating a non-blocking handle.
///
/// The package doors open with `O_NONBLOCK` so a FIFO swapped in
/// after the stat refuses instead of hanging (see
/// [`write_package_output`]), and that flag stays set for the I/O
/// that follows — nothing clears it once the handle is proven
/// regular. `write_all` retries `Interrupted` but not `WouldBlock`,
/// so a non-blocking write that is not ready yet would abort the
/// export, and a short write accepted as complete would leave a
/// truncated package that later reads as "wrong password or
/// corrupt data". Loop until every byte is out, pausing briefly on
/// `WouldBlock` instead of spinning.
fn write_all_tolerating_would_block<W: std::io::Write>(
    writer: &mut W,
    mut bytes: &[u8],
) -> std::io::Result<()> {
    while !bytes.is_empty() {
        match writer.write(bytes) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "failed to write the whole package",
                ));
            }
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Write the encrypted package without ever blocking on a FIFO.
///
/// [`refuse_non_regular_output`] runs before any data is collected,
/// but the path could still be swapped for a FIFO between that stat
/// and the write; a plain truncating open would then block waiting
/// for a reader. Opening with `O_NONBLOCK` (unix) makes that open
/// fail immediately instead, and the opened handle is re-statted so
/// a device swapped in is refused by name rather than written to.
/// The flag stays set for the write itself, so the bytes go out
/// through [`write_all_tolerating_would_block`], are synced, and
/// the on-disk length is verified: an export must never report
/// success over a short package that the next import can only
/// describe as a wrong password.
fn write_package_output(output: &str, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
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
    let mut file = options
        .open(output)
        .with_context(|| format!("writing {output}"))?;
    let metadata = file
        .metadata()
        .with_context(|| format!("writing {output}"))?;
    if !metadata.is_file() {
        anyhow::bail!(
            "export output '{output}' is not a regular file; choose a different --output path"
        );
    }
    write_all_tolerating_would_block(&mut file, bytes)
        .with_context(|| format!("writing {output}"))?;
    file.sync_all()
        .with_context(|| format!("writing {output}"))?;
    let written = file
        .metadata()
        .with_context(|| format!("writing {output}"))?
        .len();
    if written != bytes.len() as u64 {
        anyhow::bail!(
            "export output '{output}' holds {written} byte(s) after writing {} byte(s); refusing to report success over a truncated package",
            bytes.len()
        );
    }
    Ok(())
}

/// Encrypt a package and prove it reopens under the same password
/// before anything is written to disk.
///
/// A package that cannot be decrypted with the password it was just
/// encrypted under is a failed backup, however it got that way —
/// and reporting `exported to ...` over it defers the discovery to
/// restore time, where it reads as a wrong password. Verify the
/// ciphertext in memory, re-encrypt once with a fresh salt/nonce
/// if the first attempt does not reopen (a transient corruption
/// must not become a silently unopenable backup), and refuse
/// loudly — writing nothing — if the second attempt fails too.
fn encrypt_package_verified<F>(password: &str, mut encrypt: F) -> Result<Vec<u8>>
where
    F: FnMut() -> Result<Vec<u8>>,
{
    let bytes = encrypt()?;
    if kasirmu_core::kasirpkg::import_kasirpkg(&bytes, password).is_ok() {
        return Ok(bytes);
    }
    let bytes = encrypt()?;
    kasirmu_core::kasirpkg::import_kasirpkg(&bytes, password)
        .map(|_verified| bytes)
        .context(
            "verifying the encrypted export reopens under its password; \
             refusing to write a package that cannot be imported",
        )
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
            return Err(crate::error::CliError::Validation {
                field: "types",
                message: format!(
                    "--types all must be used on its own; remove it to select named types (got: {})",
                    requested.join(", ")
                ),
            }
            .into());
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
            return Err(crate::error::CliError::Validation {
                field: "types",
                message: format!(
                    "unknown --types value(s): {}; accepted types: all, {}",
                    unknown.join(", "),
                    known_types.join(", ")
                ),
            }
            .into());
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
            return Err(crate::error::CliError::Validation {
                field: "types",
                message: format!(
                    "duplicate --types value(s): {}; list each type once (accepted: all, {})",
                    duplicates.join(", "),
                    known_types.join(", ")
                ),
            }
            .into());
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

    // A FIFO/device/directory output must refuse before any data is
    // collected or encrypted — `std::fs::write` to a FIFO would block
    // forever waiting for a reader (see `refuse_non_regular_output`).
    refuse_non_regular_output(output)?;

    crate::output::status_line(format_args!("exporting data..."));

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

    crate::output::status_line(format_args!("  encrypting with Argon2id + AES-256-GCM..."));
    // `data_types` moves into the header inside `export_kasirpkg`; the JSON
    // result below still needs the same list.
    let exported_types = data_types.clone();
    // CLI-KASIRPKG-APP-VERSION-01: the version literal was frozen at
    // `0.0.1` long after the workspace moved past it, so every
    // `kasir export` package told whoever opened it that a `0.0.1`
    // build produced it. The header's `app_version` is documented
    // as "kasir.mu version that created this export"; the crate's
    // own compile-time version is the only truthful source.
    let kasirpkg_bytes = encrypt_package_verified(password, || {
        export_kasirpkg(
            password,
            &store_name,
            env!("CARGO_PKG_VERSION"),
            data_types.clone(),
            features.clone(),
            &payload,
        )
        .context("encrypting export")
    })?;

    // CLI-BACKUP-EXPORT-OUTPUT-PARENT-01: the parent directory of the output
    // path may not exist yet; `std::fs::write` used to fail with a raw
    // `No such file or directory (os error 2)`. Create it like the GUI export
    // does. The self-target guard above already ran, so creating a directory
    // can never race a live store here.
    super::ensure_output_parent(output)?;
    write_package_output(output, &kasirpkg_bytes)?;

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

mod import;

#[cfg(test)]
pub(crate) use import::run_import_kasirpkg;
pub(crate) use import::run_import_kasirpkg_with_owner_flag;

#[cfg(test)]
#[path = "kasirpkg_tests.rs"]
mod tests;
