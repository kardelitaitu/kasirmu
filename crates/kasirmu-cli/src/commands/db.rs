//! Database lifecycle commands — open, migrate, and first-run seeding.
//!
//! `run_migrate` applies pending `kasirmu_core` migrations; `run_init_db`
//! seeds default settings, a feature preset, ISO-4217 currencies,
//! default roles, and the admin user (with a real argon2 hash of the
//! one-time random PIN printed once).

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

use kasirmu_core::Settings;
use kasirmu_core::db::Store;

use crate::cli::InitDbArgs;

/// One-time 6-digit admin PIN from the OS CSPRNG (rejection-sampled,
/// never a documented default).
fn generate_admin_pin() -> String {
    use rand::Rng;
    loop {
        let mut b = [0u8; 4];
        rand::rng().fill_bytes(&mut b);
        let n = u32::from_le_bytes(b);
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

/// Count the migrations this database has recorded as applied.
///
/// `schema_migrations` does not exist on a fresh database; that is zero
/// applied, not an error.
pub(crate) fn applied_migration_count(conn: &Connection) -> Result<i64> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
        [],
        |row| row.get(0),
    )?;
    if exists == 0 {
        return Ok(0);
    }
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
        row.get(0)
    })?;
    Ok(count)
}

/// Report pending migrations without writing anything (`migrate --check`).
///
/// The file is opened `SQLITE_OPEN_READ_ONLY` and is never created: a missing
/// path is a runtime error (exit 1), not a fresh store. A file without a
/// `schema_migrations` ledger counts every registry migration as pending.
pub(crate) fn run_migrate_check(db_path: &str) -> Result<()> {
    let path = std::path::Path::new(db_path);
    if path.exists() && !path.is_file() {
        return Err(crate::error::CliError::Runtime(anyhow::anyhow!(
            "{db_path} is not a file; migrate --check inspects a database file and never creates one"
        ))
        .into());
    }
    if !path.is_file() {
        return Err(crate::error::CliError::Runtime(anyhow::anyhow!(
            "no database at {db_path}; run `kasir migrate` first (this check never creates a file)"
        ))
        .into());
    }
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("opening {db_path} read-only"))?;

    // Context on every read: this is the diagnostic an operator runs on a
    // suspect file, and a raw rusqlite error ("file is not a database",
    // "no such column: id") naming no path sends them hunting.
    let has_ledger: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |row| row.get(0),
        )
        .with_context(|| format!("inspecting the database at {db_path}"))?;
    let applied: Vec<String> = if has_ledger == 0 {
        Vec::new()
    } else {
        let mut stmt = conn
            .prepare("SELECT id FROM schema_migrations")
            .with_context(|| format!("reading the migration ledger in {db_path}"))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .with_context(|| format!("reading the migration ledger in {db_path}"))?;
        rows.collect::<std::result::Result<_, _>>()
            .with_context(|| format!("reading the migration ledger in {db_path}"))?
    };
    let pending: Vec<&str> = kasirmu_core::migrations::ALL
        .iter()
        .map(|migration| migration.id)
        .filter(|id| !applied.iter().any(|applied_id| applied_id == id))
        .collect();
    let total = kasirmu_core::migrations::ALL.len();

    let document = migrate_check_document(db_path, total, &pending);
    if crate::output::is_json() {
        crate::output::json(&document)?;
    } else if pending.is_empty() {
        println!("migrations up to date ({total} applied)");
    } else {
        println!(
            "{} migration(s) pending: {}",
            pending.len(),
            pending.join(", ")
        );
    }

    if pending.is_empty() {
        Ok(())
    } else {
        Err(
            crate::error::CliError::Finding(format!("{} migration(s) pending", pending.len()))
                .into(),
        )
    }
}

/// The JSON document `migrate --check` reports.
///
/// Split out of [`run_migrate_check`] so the counts are pinnable: a
/// mutation reporting the pending count as `applied` survived every
/// test, because they asserted the typed Finding and the untouched
/// file, never the document a machine consumer reads.
pub(crate) fn migrate_check_document(
    db_path: &str,
    total: usize,
    pending: &[&str],
) -> serde_json::Value {
    serde_json::json!({
        "ok": pending.is_empty(),
        "database": db_path,
        "applied": total - pending.len(),
        "total": total,
        "pending": pending,
    })
}

/// The line `migrate` prints after the run.
///
/// CLI-MIGRATE-UP-TO-DATE-LIE-01: the command printed `migrations up to date`
/// after EVERY successful run — including the first run against a fresh
/// database, where it had just applied every migration in the registry
/// (measured: 84 applied, message `migrations up to date`). An operator could
/// not tell a fresh provision from a no-op rerun. Compare the count before and
/// after: a non-zero delta names how many migrations were applied, and only a
/// genuine no-op keeps the up-to-date wording.
pub(crate) fn migrate_outcome_line(applied_before: i64, applied_after: i64) -> String {
    let applied = applied_after - applied_before;
    if applied > 0 {
        format!("applied {applied} migration(s)")
    } else {
        "migrations up to date".to_string()
    }
}

/// Tables that hold merchant/operational data and are NOT written by
/// `init-db` itself. A store with rows in any of these has been used: it is
/// past first-run provisioning and `init-db` must not touch it.
///
/// Deliberately excludes the four tables init-db owns (`settings`, `roles`,
/// `currencies`, `users`) — a fresh `init-db` run fills those, and a
/// pre-existing migrated-only store (all zero rows) must still be seedable.
/// Also excludes schema/seed tables every migrated store carries populated
/// (schema_migrations, workspace_*, loyalty_tiers, inventory_locations).
const INIT_DB_OCCUPIED_TABLES: &[&str] = &[
    "products",
    "categories",
    "customers",
    "sales",
    "sale_lines",
    "payments",
    "inventory",
    "stock_movements",
    "stock_summary",
    "tax_rates",
    "tables",
    "suppliers",
    "shifts",
];

/// Tables from [`INIT_DB_OCCUPIED_TABLES`] that hold at least one row.
///
/// CLI-INITDB-RESEEDS-DATA-STORE-01. A table absent from this build's schema
/// is skipped rather than failing the count (older stores may predate some).
pub(crate) fn init_db_occupied_tables(conn: &Connection) -> Result<Vec<(&'static str, i64)>> {
    // COUNT(*), not SELECT 1: query_row on a bare SELECT errors with
    // QueryReturnedNoRows for an absent table, which made the skip arm
    // below dead code and errored the whole probe on partial schemas.
    let mut stmt =
        conn.prepare("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1")?;
    let mut occupied = Vec::new();
    for table in INIT_DB_OCCUPIED_TABLES {
        let present: i64 = stmt.query_row([table], |row| row.get(0))?;
        if present == 0 {
            continue;
        }
        let rows: i64 =
            conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })?;
        if rows > 0 {
            occupied.push((*table, rows));
        }
    }
    Ok(occupied)
}

/// Apply pending database migrations.
pub(crate) fn run_migrate(mut conn: Connection) -> Result<()> {
    // CLI-MIGRATE-FOREIGN-FILE-01: `migrate` was the last provisioning lane
    // that ran the whole chain into whatever SQLite file `--db` named. On an
    // unrelated application's database that happened to have a `settings`
    // table, the init migration's `CREATE TABLE IF NOT EXISTS` skipped the
    // foreign table and the remaining statements/triggers failed on missing
    // columns — after partially creating kasir tables, leaving the foreign
    // file damaged and the error naming no file. A file that already holds
    // tables but is not a kasir.mu store (and carries no migration ledger
    // that would mark it as a store mid-upgrade) is refused before anything
    // is applied. A fresh/empty file and a real store (ledger present, or
    // all core tables present) still migrate.
    require_migratable_target(&conn)?;
    crate::output::status_line(format_args!("applying migrations..."));
    let before = applied_migration_count(&conn)?;
    kasirmu_core::migrations::run(&mut conn).context("applying migrations")?;
    let after = applied_migration_count(&conn)?;
    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "before": before,
        "after": after,
        "applied": after - before,
    }))? {
        eprintln!("{}", migrate_outcome_line(before, after));
    }
    Ok(())
}

/// Refuse `migrate` on a non-empty SQLite file that is not a kasir.mu store.
///
/// A store mid-upgrade (the ledger has rows, or every core table is already
/// present) is allowed through so a previously interrupted real migration can
/// resume; only a file with tables, no ledger rows and missing core tables —
/// another application's database — is refused.
fn require_migratable_target(conn: &Connection) -> Result<()> {
    // `schema_migrations` is the runner's own bookkeeping table; a database
    // holding ONLY that (an interrupted first migration) has no user tables
    // and must stay resumable.
    let table_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name <> 'schema_migrations'",
            [],
            |row| row.get(0),
        )
        .with_context(|| format!("inspecting the schema of the database at {}", path_label(conn)))?;
    if table_count == 0 {
        return Ok(());
    }
    let path = path_label(conn);
    let missing = crate::commands::missing_core_store_tables(conn, &path)?;
    if missing.is_empty() {
        return Ok(());
    }
    let ledger_rows = applied_migration_count(conn)?;
    if ledger_rows > 0 {
        return Ok(());
    }
    anyhow::bail!(
        "kasir migrate refuses to migrate the database at {path}: it already contains tables but is not a kasir.mu store ({}) and carries no schema_migrations ledger. Running this build's migrations here would modify another application's database. Nothing was migrated or written by this command. Point --db at a new path for a fresh store, or at a real kasir.mu store.",
        crate::commands::missing_core_tables_note(&missing)
    );
}

/// Human-readable path of the opened database for messages.
fn path_label(conn: &Connection) -> String {
    conn.path()
        .map(|p| p.to_string())
        .unwrap_or_else(|| "<unknown path>".to_string())
}

/// Seed the database with default settings and a feature preset.
///
/// Every write lands in ONE transaction (started below and committed at the
/// end): the settings, feature rows, currencies, preset roles and admin user
/// are one unit of work. The retired code issued them as separate autocommit
/// statements / their own transactions, so a failure at the admin-user insert
/// — the last write — left a database marked setup-complete with roles and
/// currencies seeded and NO admin user to log in with. `Settings::save_features`
/// cannot be used here because it opens its own transaction; the in-tx form
/// `set_batch_with_policy(&tx, .., TrustedLocal)` writes the same rows inside
/// the caller's transaction.
pub(crate) fn run_init_db(conn: &mut Connection, args: &InitDbArgs) -> Result<()> {
    // --- Feature preset ---
    // CLI-INITDB-PRESET-DRIFT-01: this match was a second copy of the
    // preset→features fact and knew only four slugs. Core's
    // `features::preset_registry` owns SIX (`simple-retail`, `restaurant`,
    // `full-store`, `cafe`, `franchise`, `custom`) and first-run provisioning
    // reads the same owner, so `--preset cafe` or `--preset franchise` — two of
    // the store types the Setup flow asks the merchant to pick — fell into the
    // "unknown" arm and seeded a store with ZERO features enabled while
    // exiting 0. A typo (`--preset resturant`) took the same arm and silently
    // produced a custom store. Resolve through the one owner instead of
    // restating its lists: a slug this build does not know is refused before
    // anything is migrated or seeded, so the refusal's "nothing was
    // changed" promise holds on a fresh database too (resolution used
    // to run after the fresh-database migration arm).
    let registry = match kasirmu_core::features::preset_registry(&args.preset) {
        Some(registry) => registry,
        None => {
            return Err(crate::error::CliError::Validation {
                field: "preset",
                message: format!(
                    "unknown preset '{}'; expected one of: simple-retail, restaurant, full-store, cafe, franchise, custom. Nothing was changed — init-db refuses a preset this build does not know instead of silently seeding a store with every feature disabled.",
                    args.preset
                ),
            }
            .into());
        }
    };

    crate::output::status_line(format_args!(
        "seeding database with preset: {}",
        args.preset
    ));

    // CLI-INIT-DB-NEEDS-MIGRATE-01: this command seeds `settings`,
    // `feature_flags`, `currencies` and `roles`, and the lane guard in
    // `open_for_command` says it "legitimately PROVISION[s] a database on first
    // run". It did not: on an empty `--db` path it made the file, then died on
    // `no such table: settings`, leaving a 4 KiB ghost the very lane boundary
    // promises to have provisioned — and the CLI-READ-GHOST-01 doc already
    // tells every read lane that `init-db` "creates". Applying the pending
    // migrations here makes the promise true and removes the ordering trap
    // (`kasir migrate` then `kasir init-db`) that the message never named. An
    // already-migrated store pays one sqlite_master lookup.
    // CLI-INITDB-FOREIGN-FILE-01: the probe above is `settings`-only, so an
    // unrelated SQLite file with a table named `settings` (a common name)
    // skipped the migration — it was treated as already migrated — and the
    // next Settings read died on a raw `no such column: updated_at` (or
    // `no such column: value`), naming neither the file nor the real problem.
    // When the file is not empty (any table at all) and is NOT a kasir.mu
    // store (missing core tables), refuse it before touching anything, so
    // `init-db` never "provisions" another application's database and never
    // reports success against a store that is not one. An empty / brand-new
    // file still migrates and seeds; an existing migrated-only store still
    // seeds.
    let table_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
        [],
        |row| row.get(0),
    )?;
    let missing = crate::commands::missing_core_store_tables(conn, &path_label(conn))?;
    let has_schema = table_count > 0 && missing.is_empty();
    if table_count > 0 && !missing.is_empty() {
        anyhow::bail!(
            "kasir init-db refuses to provision the database at {}: it already contains tables but is not a kasir.mu store ({}); running migrations and seeding here would modify another application's database. Nothing was created, migrated or written. Point --db at a new path for a fresh store, or at a real kasir.mu store.",
            path_label(conn),
            crate::commands::missing_core_tables_note(&missing)
        );
    }
    if !has_schema {
        crate::output::status_line(format_args!(
            "applying migrations before seeding (fresh database)"
        ));
        kasirmu_core::migrations::run(conn).context("applying migrations before seeding")?;
    }

    // CLI-INITDB-RESETS-LIVE-STORE-01: `init-db` is a FIRST-RUN provisioner,
    // but it unconditionally wrote `store.name = My Store`, `currency.default
    // = USD` and re-applied the requested feature preset. Re-running it on a
    // live store (a plausible typo: `--db live.db init-db --preset restaurant`)
    // silently re-denominated the store to USD and reset its name while
    // printing "database initialised successfully". Refuse a store that is
    // already initialised (setup complete or a store name already set) before
    // touching anything.
    let setup_complete = Settings::get(conn, kasirmu_core::settings::keys::SETUP_COMPLETE)
        .context("reading setup-complete flag")?;
    let store_name = Settings::get_store_name(conn).context("reading store name")?;
    if setup_complete.as_deref() == Some("true") || store_name.is_some() {
        anyhow::bail!(
            "kasir init-db refuses to re-seed an already initialised store (setup complete = {:?}, store name = {:?}). Re-running would reset store.name to 'My Store', currency.default to 'USD' and the feature preset to the one requested, overwriting the live configuration. Nothing was changed. If you really want a fresh store, point --db at a new path.",
            setup_complete.as_deref().unwrap_or("<unset>"),
            store_name.as_deref()
        );
    }

    // CLI-INITDB-RESEEDS-DATA-STORE-01: the guard above only looks at the two
    // markers init-db itself sets. A store already carrying business data but
    // neither marker — e.g. a `seed-demo` store (65 products, 184 IDR sales,
    // currency.default=IDR, no store name, setup_complete unset) — passed the
    // guard, and `init-db` printed "database initialised successfully" after
    // silently re-denominating it: currency.default IDR -> USD and
    // store.name -> 'My Store'. Later CLI-created products and customers read
    // currency.default, so existing IDR stock was priced 100x off. init-db is a
    // FIRST-RUN provisioner: refuse any store that already holds rows in the
    // tables it does not own (it owns settings, currencies, roles and the admin
    // user only), before the transaction starts.
    let occupied = init_db_occupied_tables(conn)?;
    if !occupied.is_empty() {
        let shown = occupied
            .iter()
            .take(6)
            .map(|(table, rows)| format!("{table}: {rows} row(s)"))
            .collect::<Vec<_>>()
            .join(", ");
        let more = if occupied.len() > 6 {
            format!(" and {} more table(s)", occupied.len() - 6)
        } else {
            String::default()
        };
        anyhow::bail!(
            "kasir init-db refuses to provision a store that already holds data ({shown}{more}). Re-running would reset store.name to 'My Store', currency.default to 'USD' and the feature preset to the one requested, overwriting the live configuration. Nothing was changed. If you really want a fresh store, point --db at a new path."
        );
    }

    // One transaction for the whole init: a failed step must leave nothing
    // behind, not a half-initialised store. Everything below writes through
    // `tx` (which derefs to `&Connection`), and the single commit is last.
    let tx = conn
        .unchecked_transaction()
        .context("starting init-db transaction")?;
    let store = Store::new(&tx);

    // --- Default settings ---
    Settings::set_store_name(&tx, "My Store").context("setting store name")?;
    Settings::set_default_currency(&tx, "USD").context("setting default currency")?;
    Settings::set(&tx, kasirmu_core::settings::keys::SETUP_COMPLETE, "true")
        .context("marking setup complete")?;

    let feature_count = registry.count();
    // In-tx form of `Settings::save_features` (which opens its own
    // transaction and would be a nested BEGIN here). TrustedLocal because
    // init-db owns the database it is provisioning.
    kasirmu_core::Settings::set_batch_with_policy(
        &tx,
        &registry.to_settings_rows(),
        kasirmu_core::settings::IngestPolicy::TrustedLocal,
    )
    .context("saving feature flags")?;
    crate::output::status_line(format_args!("  enabled {feature_count} feature(s)"));

    // --- ISO-4217 Currencies ---
    crate::output::status_line(format_args!("  seeding currencies..."));
    tx.execute_batch(
        "INSERT OR IGNORE INTO currencies (code, numeric_code, name, minor_exponent, symbol) VALUES
            ('USD', '840', 'US Dollar',               2, '$'),
            ('EUR', '978', 'Euro',                    2, '\u{20ac}'),
            ('GBP', '826', 'British Pound',           2, '\u{a3}'),
            ('JPY', '392', 'Japanese Yen',            0, '\u{a5}'),
            ('CAD', '124', 'Canadian Dollar',         2, 'CA$'),
            ('AUD', '036', 'Australian Dollar',       2, 'A$'),
            ('CHF', '756', 'Swiss Franc',             2, 'Fr'),
            ('CNY', '156', 'Chinese Yuan',            2, '\u{5143}'),
            ('INR', '356', 'Indian Rupee',            2, '\u{20b9}'),
            ('BRL', '986', 'Brazilian Real',          2, 'R$'),
            ('MXN', '484', 'Mexican Peso',            2, 'Mex$'),
            ('KRW', '410', 'South Korean Won',        0, '\u{20a9}'),
            ('SEK', '752', 'Swedish Krona',           2, 'kr'),
            ('NOK', '578', 'Norwegian Krone',         2, 'kr'),
            ('DKK', '208', 'Danish Krone',            2, 'kr'),
            ('NZD', '554', 'New Zealand Dollar',      2, 'NZ$'),
            ('SGD', '702', 'Singapore Dollar',        2, 'S$'),
            ('HKD', '344', 'Hong Kong Dollar',        2, 'HK$'),
            ('MYR', '458', 'Malaysian Ringgit',       2, 'RM'),
            ('THB', '764', 'Thai Baht',               2, '\u{e3f}'),
            ('PHP', '608', 'Philippine Peso',         2, '\u{20b1}'),
            ('IDR', '360', 'Indonesian Rupiah',       0, 'Rp'),
            ('VND', '704', 'Vietnamese Dong',         0, '\u{20ab}'),
            ('ZAR', '710', 'South African Rand',      2, 'R'),
            ('RUB', '643', 'Russian Ruble',           2, '\u{20bd}'),
            ('TRY', '949', 'Turkish Lira',            2, '\u{20ba}'),
            ('SAR', '682', 'Saudi Riyal',             2, '\u{fdfc}'),
            ('AED', '784', 'UAE Dirham',              2, '\u{62f}.\u{625}'),
            ('ILS', '376', 'Israeli Shekel',          2, '\u{20aa}'),
            ('PLN', '985', 'Polish Zloty',            2, 'z\u{142}'),
            ('CZK', '203', 'Czech Koruna',            2, 'K\u{10d}'),
            ('HUF', '348', 'Hungarian Forint',        0, 'Ft'),
            ('CLP', '152', 'Chilean Peso',            0, 'CLP$'),
            ('COP', '170', 'Colombian Peso',          2, 'COL$'),
            ('PEN', '604', 'Peruvian Sol',            2, 'S/'),
            ('ARS', '032', 'Argentine Peso',          2, 'AR$'),
            ('NGN', '566', 'Nigerian Naira',          2, '\u{20a6}'),
            ('KES', '404', 'Kenyan Shilling',         2, 'KSh'),
            ('EGP', '818', 'Egyptian Pound',          2, '\u{a3}');",
    )
    .context("seeding currencies")?;

    // --- Default Roles ---
    // Seed from the same `ROLE_PRESETS` table every other bootstrap path uses
    // (Store::seed_default_roles): this used to be a hand-written three-row
    // table whose manager/staff grants had drifted from the presets and which
    // omitted admin, auditor and the zero-grant `role-custom` placeholder that
    // IMPORT-05's unknown-role fallback resolves to.
    crate::output::status_line(format_args!("  seeding roles..."));
    store.seed_default_roles().context("seeding roles")?;

    // --- Admin User ---
    crate::output::status_line(format_args!("  seeding admin user..."));
    // Seed a REAL argon2 hash of a one-time random PIN. A documented
    // default PIN is a known Owner credential on every install whose
    // operator skipped the change-it note; the random PIN is printed
    // once below and exists nowhere else.
    let default_admin_pin = generate_admin_pin();
    let admin_pin_hash = kasirmu_core::auth::hash_pin(&default_admin_pin)
        .map_err(|e| anyhow::anyhow!("hashing default admin PIN: {e}"))?;
    let inserted = tx
        .execute(
            "INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params!["user-admin", "admin", admin_pin_hash, "Admin", "role-owner"],
        )
        .context("seeding admin user")?;
    if inserted == 0 {
        // A pre-existing admin row (id or username conflict) made the
        // INSERT OR IGNORE a no-op: the generated PIN below would log
        // nobody in, yet setup would be marked complete. Refuse inside
        // the transaction so the whole init rolls back and no dead PIN
        // is ever printed.
        anyhow::bail!(
            "kasir init-db refuses to provision a store that already has an admin user row (user-admin/admin): the one-time admin PIN it generates would not match the stored credential. Nothing was changed. If you really want a fresh store, point --db at a new path."
        );
    }
    eprintln!(
        "  NOTE: one-time admin PIN is '{default_admin_pin}' — shown once, change it after first login."
    );

    tx.commit().context("committing init-db transaction")?;

    if !crate::output::mutation(serde_json::json!({
        "ok": true,
        "preset": args.preset,
    }))? {
        eprintln!("database initialised successfully");
    }
    Ok(())
}

#[cfg(test)]
mod admin_pin_tests {
    #[test]
    fn generated_admin_pin_is_six_digits_and_not_a_known_default() {
        let pins: std::collections::HashSet<String> =
            (0..500).map(|_| super::generate_admin_pin()).collect();
        assert!(
            pins.iter()
                .all(|p| p.len() == 6 && p.chars().all(|c| c.is_ascii_digit()))
        );
        assert!(pins.len() > 40, "PINs must be random, got {pins:?}");
        // The full six-digit space must be reachable: a modulus of 100_000
        // still formats as six digits but pins every PIN to 0xxxxx, a
        // tenfold smaller space for the one-time admin credential
        // (mutation survivor). 500 samples make a false failure ~10^-500.
        assert!(
            pins.iter().any(|p| !p.starts_with('0')),
            "PINs must span the full 000000-999999 space, got {pins:?}"
        );
    }
}
