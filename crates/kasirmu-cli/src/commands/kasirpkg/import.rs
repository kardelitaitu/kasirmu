//! Encrypted `.kasirpkg` import: decrypt, validate the target, write in one transaction.
//!
//! The import is split from `commands/kasirpkg.rs` purely for size (the parent
//! crossed the 1,000-line production guideline). Behaviour is unchanged: the
//! shared portability gate, the arm decoders' error shape and the JSON summary
//! all come from the parent module through `use super::*`.
//!
//! Invariants kept here: the target must be a migrated store (and carry
//! resolvable roles when the package ships users) BEFORE the transaction opens;
//! every row of every arm is written inside one transaction; a decode failure
//! aborts that transaction instead of silently skipping the type.

use super::*;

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

/// Refuse a repeated identity inside one import arm.
///
/// CLI-IMPORT-DUPLICATE-IDENTITY-01: an export reads each arm from a table
/// whose identity is unique, so the same identity twice (with conflicting
/// content) is a hand-edited or corrupt package. The upsert arms applied
/// both rows in order -- the last row silently won while the summary counted
/// both as written -- and a second conflicting sale was reported as merely
/// already present. Which row was meant is unknowable, so the duplicate
/// refuses by name and the `?` rolls the whole import transaction back,
/// like a row that cannot be decoded.
fn refuse_duplicate_identity(
    seen: &mut std::collections::HashSet<String>,
    arm: &'static str,
    identity: &str,
) -> Result<()> {
    if seen.insert(identity.to_owned()) {
        return Ok(());
    }
    anyhow::bail!(
        "duplicate {arm} identity '{identity}' in the import package; each {arm} identity may appear once. Nothing was imported."
    )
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

/// Refuse a package that would mint an Owner (see
/// [`run_import_kasirpkg_with_owner_flag`]). Owner-equivalent means the
/// resolved role grants the global wildcard. A row naming an existing
/// account already holding that exact role changes nothing and passes.
fn require_no_owner_mint(conn: &Connection, users: &Option<Vec<serde_json::Value>>) -> Result<()> {
    let Some(users) = users else { return Ok(()) };
    let store = Store::new(conn);
    for val in users {
        let (Some(id), Some(role_id)) = (
            val.get("id").and_then(serde_json::Value::as_str),
            val.get("role_id").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        let resolved = store.resolve_import_role(role_id)?;
        let owner_equivalent = store
            .get_role(&resolved.role_id)?
            .is_some_and(|role| role.permission_keys().iter().any(|grant| grant == "*"));
        if !owner_equivalent {
            continue;
        }
        let unchanged = store
            .get_user(id)?
            .is_some_and(|existing| existing.role_id == resolved.role_id);
        if !unchanged {
            anyhow::bail!(
                "the import package would create or promote user '{id}' into the owner-equivalent role '{}'; re-run with --allow-owner-import if an Owner authorised this. Nothing was imported.",
                resolved.role_id
            );
        }
    }
    Ok(())
}

/// Open the package path and refuse a non-regular opened handle.
///
/// Split out of [`read_package_file`] so the open itself is reachable
/// in a test: the caller stats the path first, but the path may be
/// swapped between that stat and this open, and the handle is what
/// will actually be read — so the regular-file verdict is taken from
/// the opened handle, not the earlier stat. The open is
/// `O_NONBLOCK` on unix (mirroring the export door and the plugin
/// archive door): a plain `File::open` of a FIFO swapped in after
/// the caller's stat blocks forever waiting for a writer, before
/// the handle re-stat could refuse it. With `O_NONBLOCK` that open
/// returns immediately and the re-stat refuses it by name; a
/// directory or device swapped in refuses the same way. The flag
/// stays set for the read that follows, so [`read_package_bytes`]
/// tolerates `WouldBlock` and verifies completeness instead of
/// assuming a regular file reads in one go.
pub(super) fn open_package_file(input: &str) -> Result<(std::fs::File, std::fs::Metadata)> {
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
    let file = options
        .open(input)
        .with_context(|| format!("reading {input}"))?;
    let metadata = file
        .metadata()
        .with_context(|| format!("reading {input}"))?;
    if !metadata.is_file() {
        anyhow::bail!("reading {input}: not a regular file");
    }
    Ok((file, metadata))
}

/// Read a package body completely, tolerating a non-blocking
/// handle, and refuse a short read by name.
///
/// The handle arrives `O_NONBLOCK` (see [`open_package_file`]) and
/// nothing clears that flag, so `read_to_end` is the wrong tool:
/// it retries `Interrupted` but not `WouldBlock`, and it accepts
/// however many bytes arrived before EOF. A truncated buffer then
/// reached the decryptor and surfaced as "wrong password or
/// corrupt data" — indistinguishable from an operator typo, for a
/// package the export side had just reported writing successfully.
/// Loop until EOF, pausing briefly on `WouldBlock`, enforce the
/// package cap as bytes arrive (a file that grows between the stat
/// and the read still cannot pull more than a chunk past the cap
/// into memory), and require at least `expected_len` bytes — the
/// opened handle's own metadata length. Fewer means the file was
/// truncated or changed while reading, and the refusal says so.
pub(super) fn read_package_bytes<R: std::io::Read>(
    mut reader: R,
    expected_len: u64,
    input: &str,
) -> Result<Vec<u8>> {
    let cap = kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES;
    let mut data = Vec::with_capacity(expected_len.min(cap) as usize);
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                data.extend_from_slice(&chunk[..read]);
                kasirmu_core::kasirpkg::check_package_size(data.len() as u64)
                    .with_context(|| format!("reading {input}"))?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(error) => {
                return Err(error).with_context(|| format!("reading {input}"));
            }
        }
    }
    if (data.len() as u64) < expected_len {
        anyhow::bail!(
            "reading {input}: package file is {expected_len} byte(s) but only {} byte(s) could be read; the file was truncated or changed while reading, so nothing was imported",
            data.len()
        );
    }
    Ok(data)
}

/// Read a `.kasirpkg` file through a bounded reader.
///
/// The package cap is enforced BEFORE the body is materialised: the
/// input must be a regular file (a directory, FIFO or device is
/// refused by name instead of being read) and its metadata size is
/// checked against [`kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES`].
/// The body then goes through [`read_package_bytes`], which keeps
/// enforcing the cap as bytes arrive and refuses a short read, so
/// the parser's own size check only ever sees a complete buffer
/// this reader already bounded.
fn read_package_file(input: &str) -> Result<Vec<u8>> {
    let metadata = std::fs::metadata(input).with_context(|| format!("reading {input}"))?;
    if !metadata.is_file() {
        anyhow::bail!("reading {input}: not a regular file");
    }
    kasirmu_core::kasirpkg::check_package_size(metadata.len())
        .with_context(|| format!("reading {input}"))?;

    let (file, metadata) = open_package_file(input)?;
    read_package_bytes(file, metadata.len(), input)
}

/// Import data from an encrypted .kasirpkg file (test/default door:
/// owner-mint refused).
#[cfg(test)]
pub(crate) fn run_import_kasirpkg(
    conn: &Connection,
    input: &str,
    password: &str,
    dry_run: bool,
) -> Result<ImportSummary> {
    run_import_kasirpkg_with_owner_flag(conn, input, password, dry_run, false)
}

/// IMPORT-NEW-OWNER-01 (CLI twin of the bridge gate): the CLI has no
/// caller identity, so a package may not silently create a new
/// owner-equivalent account or move an existing account into one.
/// That needs the operator's explicit `--allow-owner-import`; an
/// unchanged Owner re-import stays a routine restore. New accounts
/// still land inactive with no credential either way.
pub(crate) fn run_import_kasirpkg_with_owner_flag(
    conn: &Connection,
    input: &str,
    password: &str,
    dry_run: bool,
    allow_owner_import: bool,
) -> Result<ImportSummary> {
    use kasirmu_core::kasirpkg::import_kasirpkg;

    crate::output::status_line(format_args!("reading {input}..."));
    let data = read_package_file(input)?;

    crate::output::status_line(format_args!("  decrypting..."));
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
        if !allow_owner_import {
            require_no_owner_mint(conn, &payload.users)?;
        }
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
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_names = std::collections::HashSet::new();
        for (row, val) in payload.categories.into_iter().enumerate() {
            let cat: kasirmu_core::Category = decode_import_row(val, "categories", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "categories", &cat.id)?;
            refuse_duplicate_identity(&mut seen_names, "categories", &cat.name)?;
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
        let mut seen_skus = std::collections::HashSet::new();
        let mut seen_ids = std::collections::HashSet::new();
        for (row, val) in payload.products.into_iter().enumerate() {
            let product: kasirmu_core::Product = decode_import_row(val, "products", row + 1)?;
            refuse_duplicate_identity(&mut seen_skus, "products", &product.sku.to_string())?;
            refuse_duplicate_identity(&mut seen_ids, "products", &product.id)?;
            // IMPORT-MONEY-SIGN-01 twin gap: the bridge import refuses a
            // negative product price/cost by name, but this arm wrote both
            // verbatim — price only stopped unnamed at the schema CHECK and
            // cost (no CHECK) planted a negative margin basis. Refuse by
            // name like the customer-balance gate below; the `?` rolls the
            // whole import transaction back.
            if product.price.minor_units < 0 {
                anyhow::bail!(
                    "package product {} carries negative price ({}); a product price cannot be negative. Nothing was imported.",
                    product.sku,
                    product.price.minor_units
                );
            }
            if product.cost_minor < 0 {
                anyhow::bail!(
                    "package product {} carries negative cost ({}); a product cost cannot be negative. Nothing was imported.",
                    product.sku,
                    product.cost_minor
                );
            }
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
        // CLI-KASIRPKG-CUSTOMER-CURRENCY-01: `currency` labels the
        // carried `total_spent_minor`, so a blank package code resolves
        // from THIS store's `currency.default` — mirroring core
        // `create_customer` (CLI-CUSTOMER-CURRENCY-DEFAULT-01) — not
        // the schema's hardcoded USD, which re-denominated an IDR
        // store's imported balances. Unset/unparseable default falls
        // back to USD, exactly like the create door.
        let blank_currency = match Settings::get_default_currency(&tx)? {
            Some(code) => code
                .trim()
                .parse::<foundation::Currency>()
                .map(|parsed| parsed.to_string())
                .unwrap_or_else(|_| "USD".to_owned()),
            None => "USD".to_owned(),
        };
        let mut seen_ids = std::collections::HashSet::new();
        for (row, val) in customers.into_iter().enumerate() {
            let cust: kasirmu_core::Customer = decode_import_row(val, "customers", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "customers", &cust.id)?;
            // IMPORT-CUSTOMER-BALANCE-SIGN-01 (bridge twin in
            // `refuse_negative`): the INSERT arm below
            // carries the package balance verbatim, and export reads
            // through the floored customer projection, so a negative
            // loyalty/total-spent value is a hand-edited package, never a
            // real balance. Refuse by name like IMPORT-MONEY-SIGN-01
            // instead of planting a stored negative every read must floor;
            // the `?` rolls the whole import transaction back.
            if cust.loyalty_points < 0 {
                anyhow::bail!(
                    "package customer {} carries negative loyalty points ({}); a customer balance cannot be negative. Nothing was imported.",
                    cust.id,
                    cust.loyalty_points
                );
            }
            if cust.total_spent_minor < 0 {
                anyhow::bail!(
                    "package customer {} carries negative total spent ({}); a customer balance cannot be negative. Nothing was imported.",
                    cust.id,
                    cust.total_spent_minor
                );
            }
            let email_str = cust.email.map(|e| e.to_string());
            let phone_str = cust.phone.map(|p| p.to_string());
            // Carried-code handling delegates to the shared
            // `modules_currency::customer_currency_code` helper the
            // bridge twin uses (CLI-KASIRPKG-CUSTOMER-CURRENCY-01
            // adoption): blank resolves from the store default above,
            // a carried code lands canonical (trimmed, uppercased),
            // and a non-blank code no reader can parse refuses the
            // whole import instead of planting verbatim beside the
            // balance; the `?` rolls the transaction back, like the
            // negative-balance gates above.
            let currency = modules_currency::customer_currency_code(&cust.id, &cust.currency)
                .map_err(anyhow::Error::msg)?
                .unwrap_or_else(|| blank_currency.clone());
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
        let mut seen_ids = std::collections::HashSet::new();
        for (row, val) in sales.into_iter().enumerate() {
            let mut sale: kasirmu_core::Sale = decode_import_row(val, "sales", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "sales", &sale.id)?;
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
                // CLI-IMPORT-SALE-NEGATIVE-UNIT-PRICE-01: the shared
                // `validate_sale_money` behind `create_sale_in_tx` refuses a
                // negative line total/tax/header total by name, but never
                // sign-checks `unit_price` (only the +/- ceiling), and
                // `sale_lines.unit_minor` has no CHECK -- so a hand-edited
                // package planted a negative unit price under a positive
                // line total, poisoning the receipt, margin reporting
                // (`(unit_minor - cost) * qty`) and the sync payload. Every
                // checkout door refuses a negative unit price (zero is a
                // legitimate comped line); refuse by name here too. The
                // bridge twin shares the core door and still accepts it --
                // the durable fix belongs in `validate_sale_money`.
                for line in &sale.lines {
                    if line.unit_price.minor_units < 0 {
                        anyhow::bail!(
                            "importing sale {}: package sale line {} carries negative unit price ({}); a unit price cannot be negative. Nothing was imported.",
                            sale.id,
                            line.sku,
                            line.unit_price.minor_units
                        );
                    }
                }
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
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_usernames = std::collections::HashSet::new();
        for (row, val) in users.into_iter().enumerate() {
            let user: kasirmu_core::User = decode_import_row(val, "users", row + 1)?;
            refuse_duplicate_identity(&mut seen_ids, "users", &user.id)?;
            refuse_duplicate_identity(&mut seen_usernames, "users", &user.username)?;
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
    // license key or machine fingerprint. Every row therefore goes through
    // the funnelled `Settings::set_with_policy` under
    // [`IngestPolicy::PortablePackage`] — never the raw `Settings::set`,
    // which would bypass the policy AND the key/value bounds and table
    // capacity that ride with it. `Ok(false)` is a refusal (nothing
    // written, the accessor warned with key + policy, the batch
    // continues); `Err` is a real write failure.
    //
    // Preflight: `set_with_policy` re-scans the table for capacity on
    // every row, so an arm carrying more distinct admitted keys than
    // the table may hold is skipped AGGREGATED (one refusal, no
    // per-row work) rather than turning quadratic.
    //
    // CLI-IMPORT-TYPED-SETTINGS-01: `set_with_policy` then checked
    // the KEY (policy, bounds, capacity) but never the typed VALUE,
    // so this door admitted values the local tracked funnel and sync
    // receiving door both refuse through `Settings::validated_value`:
    // a negative `credit.max_limit` parses in the getter and checkout
    // only enforces a ceiling above zero, so it read as NO ceiling; a
    // non-numeric one errored the getter and blocked credit sales; a
    // garbage `currency.default` re-denominated the store. An admitted
    // row therefore asks the SAME typed-value gate first and stores
    // its canonical value; a refusal is skipped with a warn naming
    // the key (never the value), exactly like a policy refusal, so
    // one bad row cannot abort the restore or be counted as written.
    // Hazard keys are not asked: the policy refusal in
    // `set_with_policy` keeps its established semantics and ordering,
    // mirroring the sync receiving door. The terminal id is only the
    // gate's non-empty identity check -- a package carries no origin
    // terminal and nothing here stamps one. The funnel has since
    // gained the same gate for filtering policies (its bridge twin
    // still planted typed garbage), so this ask is now defence in
    // depth with identical semantics, not the only barrier.
    let mut settings_skipped = 0usize;
    let mut settings_failed = 0usize;
    let mut settings_over_cap = false;
    if let Some(ref settings) = payload.settings {
        if distinct_admitted_settings_keys(settings) > kasirmu_core::settings::MAX_SETTINGS_KEYS {
            settings_over_cap = true;
            settings_skipped += settings.len();
            tracing::warn!(
                rows = settings.len(),
                cap = kasirmu_core::settings::MAX_SETTINGS_KEYS,
                policy = IngestPolicy::PortablePackage.label(),
                "settings arm skipped aggregated: package carries more distinct portable settings keys than the table cap"
            );
        } else {
            let mut seen_keys = std::collections::HashSet::new();
            for val in settings {
                match settings_row(val) {
                    Some((key, value)) => {
                        if is_portable_settings_key(key) {
                            refuse_duplicate_identity(&mut seen_keys, "settings", key)?;
                        }
                        let value = if is_portable_settings_key(key) {
                            match Settings::validated_value(key, value, "kasirpkg-import") {
                                Ok(canonical) => canonical,
                                Err(_e) => {
                                    // The gate error embeds the value;
                                    // the warn names the key only, like
                                    // every other settings refusal.
                                    settings_skipped += 1;
                                    tracing::warn!(
                                        key = %key,
                                        "settings row refused by the typed-value gate (skipped, batch continues)"
                                    );
                                    continue;
                                }
                            }
                        } else {
                            value.to_string()
                        };
                        // CLI-A: a FAILED write must not be counted as
                        // imported, and a REFUSED row is not a failure
                        // either — the three outcomes stay distinct.
                        match Settings::set_with_policy(
                            &tx,
                            key,
                            &value,
                            IngestPolicy::PortablePackage,
                        ) {
                            Ok(true) => total.set(total.get() + 1),
                            Ok(false) => settings_skipped += 1,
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
    if settings_over_cap {
        eprintln!(
            "  settings arm skipped aggregated: the package carries more than {} distinct portable settings keys (the settings table cap), so no settings row was restored.",
            kasirmu_core::settings::MAX_SETTINGS_KEYS
        );
    } else if settings_skipped > 0 {
        eprintln!(
            "  {settings_skipped} settings row(s) skipped: secrets, device-bound ids \n             (machine_id, sync_terminal_id, local_api.secret, license.*, \n             gateway keys) and lifecycle-manager keys (local_api.*, lan_server.*) \n             never travel in a portable package (MED-2 / ingest policy), and \n             typed values the readers cannot use (e.g. a negative \n             credit.max_limit) are refused rather than stored verbatim."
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
