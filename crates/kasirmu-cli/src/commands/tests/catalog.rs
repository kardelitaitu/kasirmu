#[allow(unused_imports)]
use super::super::user::validate_phc_pin_hash;
use super::*;
#[allow(unused_imports)]
use kasirmu_core::ProductType;
#[allow(unused_imports)]
use rusqlite::{Connection, params};

#[test]
fn update_status_invalid_string() {
    let result = SaleStatus::from_stored_str("bogus");
    assert!(result.is_none());
}

#[test]
fn update_status_valid_strings() {
    assert!(SaleStatus::from_stored_str("pending").is_some());
    assert!(SaleStatus::from_stored_str("active").is_some());
    assert!(SaleStatus::from_stored_str("completed").is_some());
    assert!(SaleStatus::from_stored_str("voided").is_some());
}

// ── Currency parsing for product create ───────────────────────────

#[test]
fn currency_from_str_valid() {
    let currency = Currency::from_str("USD").unwrap();
    assert_eq!(currency, Currency(*b"USD"));
}

#[test]
fn currency_from_str_invalid() {
    let result = Currency::from_str("INVALID");
    assert!(result.is_err());
}

// ── Init-db ───────────────────────────────────────────────────────

#[test]
fn run_init_db_simple_retail() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };
    let result = run_init_db(&mut conn, &args);
    assert!(result.is_ok());
    let name = kasirmu_core::Settings::get_store_name(&conn).unwrap();
    assert_eq!(name, Some("My Store".into()));
}

#[test]
fn run_init_db_unknown_preset_refuses_without_touching_the_database() {
    // CLI-INITDB-PRESET-DRIFT-01: a typo used to take the "unknown preset"
    // arm and exit 0 after seeding a store with ZERO features enabled. The
    // refusal must land before the transaction, leaving the fresh database
    // without settings, roles or users.
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "unknown-preset".into(),
    };
    let err = run_init_db(&mut conn, &args).expect_err("an unknown preset must be refused");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("unknown preset 'unknown-preset'"),
        "the refusal must name the bad slug, got: {msg}"
    );
    assert!(
        msg.contains("simple-retail") && msg.contains("franchise"),
        "the refusal must list the six known presets, got: {msg}"
    );
    let settings: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(settings, 0, "a refused preset must write no settings row");
}

#[test]
fn open_for_command_refuses_an_unknown_init_db_preset_before_creating_the_file() {
    let dir = std::env::temp_dir().join(format!("kasir-initdb-preset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ghost.db");
    let path_s = path.to_str().unwrap().to_owned();
    let _ = std::fs::remove_file(&path);

    let command = crate::cli::Command::InitDb(crate::cli::InitDbArgs {
        preset: "resturant".into(),
    });
    let err = crate::commands::open_for_command(&command, &path_s)
        .expect_err("a mistyped preset must be refused before the database is opened");
    assert!(format!("{err:#}").contains("unknown preset 'resturant'"));
    assert!(
        !path.exists() && !std::path::Path::new(&format!("{path_s}-wal")).exists(),
        "a refused preset must create no database and no sidecar"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn run_init_db_accepts_every_slug_its_owner_knows() {
    // The match in init-db knew only four of core's six presets, so `cafe`
    // and `franchise` — both offered by the Setup flow — silently seeded zero
    // features. Every slug `preset_registry` accepts must resolve to that
    // registry's own feature rows.
    for slug in [
        "simple-retail",
        "restaurant",
        "full-store",
        "cafe",
        "franchise",
        "custom",
    ] {
        let mut conn = kasirmu_core::migrations::fresh_db();
        let args = InitDbArgs {
            preset: slug.into(),
        };
        run_init_db(&mut conn, &args).unwrap_or_else(|e| panic!("preset {slug} must seed: {e:#}"));
        let mut expected = kasirmu_core::features::preset_registry(slug)
            .expect("owner must know the slug")
            .to_settings_rows();
        expected.sort();
        let mut rows: Vec<(String, String)> = conn
            .prepare("SELECT key, value FROM settings WHERE key LIKE 'feature.%'")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        rows.sort();
        assert_eq!(
            rows, expected,
            "init-db --preset {slug} seeded a different feature set than preset_registry"
        );
    }
}

#[test]
fn run_init_db_full_store() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "full-store".into(),
    };
    let result = run_init_db(&mut conn, &args);
    assert!(result.is_ok());
}

#[test]
fn run_init_db_restaurant() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "restaurant".into(),
    };
    let result = run_init_db(&mut conn, &args);
    assert!(result.is_ok());
}

#[test]
fn run_init_db_custom() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "custom".into(),
    };
    let result = run_init_db(&mut conn, &args);
    assert!(result.is_ok());
}

#[test]
fn run_init_db_is_one_transaction() {
    // `run_init_db` writes settings, feature rows, roles and the admin user as
    // separate autocommit statements / their own transactions. A failure at the
    // last write (the admin user insert) therefore left a database that is
    // marked setup-complete, has seeded roles and currencies, and has NO admin
    // user to log in with — a first-run lockout from a half-init.
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "CREATE TRIGGER init_db_refuse_admin BEFORE INSERT ON users \
         BEGIN SELECT RAISE(ABORT, 'admin user insert refused'); END;",
    )
    .unwrap();
    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };

    let err = run_init_db(&mut conn, &args).expect_err("a refused admin insert must fail init-db");
    assert!(
        !format!("{err:#}").is_empty(),
        "init-db must report the refused write"
    );

    for table in ["settings", "roles", "users"] {
        let rows: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap_or_else(|e| panic!("counting {table}: {e}"));
        assert_eq!(
            rows, 0,
            "{table} kept {rows} row(s) from an init-db that failed — init-db is not atomic"
        );
    }
}

#[test]
fn run_init_db_seeds_every_builtin_role_preset() {
    // `db init` used to seed a hand-written three-row role table: only owner,
    // manager and staff, with grants that already differed from the presets,
    // and none of admin/auditor/custom. The `role-custom` fallback that
    // IMPORT-05 relies on (an unknown package role resolves to the zero-grant
    // built-in) therefore did not exist in a CLI-initialised database. Seed
    // from ROLE_PRESETS like every other bootstrap path.
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "custom".into(),
    };
    run_init_db(&mut conn, &args).expect("init-db must seed the roles");

    let store = Store::new(&conn);
    let roles = store.list_roles().expect("list roles");

    // Oracle: a DB seeded through `Store::seed_default_roles` is the
    // canonical preset set, so the CLI's init-db rows must match it exactly.
    let canonical_conn = kasirmu_core::migrations::fresh_db();
    Store::new(&canonical_conn)
        .seed_default_roles()
        .expect("seed canonical presets");
    let canonical = Store::new(&canonical_conn)
        .list_roles()
        .expect("list canonical roles");
    for preset in &canonical {
        let role = roles
            .iter()
            .find(|r| r.id == preset.id)
            .unwrap_or_else(|| panic!("init-db did not seed preset role {}", preset.id));
        assert_eq!(
            role.permissions, preset.permissions,
            "init-db wrote stale grants for {}",
            preset.id
        );
    }
    assert!(roles.iter().any(|r| r.id == "role-custom"));
}

// ── Migrate ───────────────────────────────────────────────────────

#[test]
fn run_migrate_on_fresh_db() {
    let conn = Connection::open_in_memory().unwrap();
    let result = run_migrate(conn);
    assert!(result.is_ok());
}

/// CLI-MIGRATE-UP-TO-DATE-LIE-01: the first migrate over a fresh database
/// applied every migration and then printed `migrations up to date` — a
/// no-op message about a run that changed the schema. The outcome line must
/// name the applied count when there was one and keep the up-to-date wording
/// only for a genuine no-op.
#[test]
fn migrate_outcome_line_distinguishes_applied_from_up_to_date() {
    assert_eq!(
        migrate_outcome_line(0, 84),
        "applied 84 migration(s)",
        "a first run names what it applied"
    );
    assert_eq!(
        migrate_outcome_line(84, 84),
        "migrations up to date",
        "a rerun with nothing pending keeps the up-to-date wording"
    );
}

/// The counter the outcome line is built from: on a fresh database
/// `schema_migrations` does not exist yet (zero applied), and after
/// `migrations::run` the count equals the registry length.
#[test]
fn applied_migration_count_tracks_the_registry_from_zero() {
    let mut conn = Connection::open_in_memory().unwrap();
    assert_eq!(
        applied_migration_count(&conn).unwrap(),
        0,
        "no schema_migrations table means zero applied"
    );
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let after = applied_migration_count(&conn).unwrap();
    assert_eq!(
        after,
        kasirmu_core::migrations::ALL.len() as i64,
        "every registered migration is recorded after a fresh run"
    );
    assert!(
        migrate_outcome_line(0, after).starts_with("applied "),
        "the first pass must not claim it was already up to date"
    );
}

/// CLI-MIGRATE-FOREIGN-FILE-01: `migrate` was the last provisioning lane
/// that ran the whole migration chain into whatever SQLite file `--db`
/// named. A foreign file with a `settings` table got 84 migrations applied
/// (safe only by luck), and one with a `products(id, name)` table failed
/// half-way with `no such column: category_id in CREATE INDEX …` after
/// leaving partial kasir tables behind. A non-empty file with no ledger and
/// missing core tables is now refused before anything is applied.
#[test]
fn migrate_refuses_a_foreign_sqlite_file_and_writes_nothing() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-migrate-foreign");
    let path = dir.path().join("foreign.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE products(id TEXT PRIMARY KEY, name TEXT);
             INSERT INTO products VALUES ('x', 'Foreign');
             CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
             INSERT INTO settings VALUES ('store.name', 'Other App');",
        )
        .unwrap();
    }

    let conn = super::open_db(path.to_str().unwrap()).unwrap();
    let err = run_migrate(conn).expect_err("migrate must refuse a foreign SQLite file");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("not a kasir.mu store") && rendered.contains("missing core table(s)"),
        "the refusal must name the real problem: {rendered}"
    );
    assert!(
        rendered.contains("foreign.db"),
        "the refusal must name the file: {rendered}"
    );
    assert!(
        !rendered.contains("category_id") && !rendered.contains("no such column"),
        "the raw SQL chain must not be what the operator sees: {rendered}"
    );

    // No migration ran: no schema_migrations ledger was created, the foreign
    // tables and rows are intact, and no pre-migration snapshot was written.
    let check = Connection::open(&path).unwrap();
    let ledger: i64 = check
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ledger, 0, "the refused migrate must create no ledger");
    let tables: i64 = check
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 2, "the refused migrate must create no table");
    let name: String = check
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Other App");
    let product: String = check
        .query_row("SELECT name FROM products WHERE id = 'x'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(product, "Foreign");
    assert!(
        !path.with_file_name("foreign.pre-migration.bak").exists(),
        "the refused migrate must take no pre-migration snapshot"
    );
}

/// A real store mid-upgrade (the ledger has rows, even though core tables may
/// be incomplete after an interrupted run) must still be resumable by
/// `migrate`; the foreign-file refusal is only for files with no ledger.
#[test]
fn migrate_still_runs_on_a_store_with_a_ledger() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-migrate-resume");
    let path = dir.path().join("store.db");
    let conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut Connection::open(&path).unwrap()).unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let before = applied_migration_count(&Connection::open(&path).unwrap()).unwrap();
    let conn = super::open_db(path.to_str().unwrap()).unwrap();
    run_migrate(conn).expect("a migrated store must still run migrate (no-op)");
    let after = applied_migration_count(&Connection::open(&path).unwrap()).unwrap();
    assert_eq!(after, before, "a rerun applies nothing new");
}

// ── CLI-3: PHC pin-hash validation ────────────────────────────────

#[test]
fn cli3_phc_validation_accepts_real_argon2_hash() {
    // Produce a genuine argon2id PHC string through the project's own
    // hashing helper, then confirm the validator accepts it.
    let hash = kasirmu_core::auth::hash_pin("4321").unwrap();
    validate_phc_pin_hash(&hash).unwrap();
}

#[test]
fn cli3_phc_validation_rejects_placeholder_garbage() {
    // The old seeded placeholder value must be rejected up front.
    let err = validate_phc_pin_hash("hashed_pin_placeholder").unwrap_err();
    assert!(err.to_string().contains("not a valid PHC string"));
}

#[test]
fn cli3_phc_validation_rejects_non_argon2_algorithm() {
    // A well-formed PHC envelope with a foreign algorithm is rejected too.
    let err = validate_phc_pin_hash("$pbkdf2-sha256$v=19$abc$def").unwrap_err();
    // Either the PHC parse or the algorithm check rejects it; both name --pin-hash.
    assert!(err.to_string().contains("--pin-hash"));
}

/// CLI-USER-CREATE-BOGUS-ARGON2-VARIANT-01: a `$argon2x$…` hash passed the old
/// prefix check, was stored by `user create`, and could never verify — the
/// argon2 crate accepts only argon2d/argon2i/argon2id. Each real identifier
/// still passes; made-up argon2-prefixed names are refused.
#[test]
fn cli3_phc_validation_rejects_unknown_argon2_prefixed_algorithm() {
    let real = kasirmu_core::auth::hash_pin("1234").unwrap();
    for bogus in ["argon2x", "argon2id2", "argon2"] {
        let candidate = real.replacen("argon2id", bogus, 1);
        let err = validate_phc_pin_hash(&candidate).unwrap_err();
        assert!(
            err.to_string().contains("--pin-hash"),
            "bogus algorithm '{bogus}' must fail naming --pin-hash: {err}"
        );
    }
    for valid in ["argon2d", "argon2i", "argon2id"] {
        let candidate = real.replacen("argon2id", valid, 1);
        validate_phc_pin_hash(&candidate)
            .unwrap_or_else(|e| panic!("'{valid}' is a real argon2 identifier: {e}"));
    }
}

/// CLI-USER-CREATE-BOGUS-ARGON2-VARIANT-01: every remaining PHC shape that a
/// verifier rejects must be refused at creation, because `verify_pin` treats
/// an unverifiable hash as a clean mismatch (a permanent lockout). Shapes
/// measured against the CLI: a salt-only string, an unknown version, and
/// argon2 parameters the verifier refuses.
#[test]
fn cli3_phc_validation_rejects_shapes_the_verifier_cannot_verify() {
    let real = kasirmu_core::auth::hash_pin("1234").unwrap();
    let salt_only = format!(
        "{}$",
        real.rsplit_once('$')
            .map(|(head, _)| head)
            .expect("a real hash has a salt separator")
    );
    let cases = [
        salt_only.trim_end_matches('$').to_string(),
        real.replacen("$v=19$", "$v=99$", 1),
        real.replacen(",t=2,p=1", ",t=2,p=99999999", 1),
    ];
    for candidate in &cases {
        let err = validate_phc_pin_hash(candidate)
            .expect_err(&format!("'{candidate}' must be refused at creation"));
        assert!(
            err.to_string().contains("--pin-hash"),
            "the refusal must name --pin-hash: {err}"
        );
    }
    // A missing version defaults to v=19 at verify time and a missing `m`
    // falls back to ParamsBuilder's default, so both still verify.
    for ok in [
        real.replacen("$v=19$", "$", 1),
        real.replacen("$m=19456,", "$", 1),
        // Mutation survivor: v=16 (0x10) is a version the verifier
        // computes, so creation must accept it; only v=19 was exercised.
        real.replacen("$v=19$", "$v=16$", 1),
    ] {
        validate_phc_pin_hash(&ok).unwrap_or_else(|e| panic!("'{ok}' still verifies: {e}"));
    }
}

// ── CLI-4: restore removes WAL sidecars before copy ───────────────

/// A restore candidate a real backup could produce: the full migration
/// chain applied, so the core `settings`/`users` tables candidate
/// validation requires are present in their real shape, plus a marker row
/// distinguishing this snapshot's content from the live store's. A
/// marker-only file is not a store snapshot and validation rightly
/// refuses it (pinned by
/// `restore_refuses_a_candidate_missing_the_core_settings_table` below);
/// the success-path fixtures build real snapshots instead of asking that
/// gate to weaken for them.
/// Damage a page SQLite actually reads, wherever the schema has put it.
///
/// The old fixture flipped 64 bytes at a fixed offset (`2 * 4096 + 100`)
/// on the assumption that they were live payload. Schema growth moved
/// that offset into the unallocated region of an interior index page
/// (one cell, thousands of unused bytes), which `integrity_check`
/// rightly ignores — so `db check` and `backup --verify` both passed
/// over the "damage" and the pins failed on a healthy CLI. A fixed
/// offset will drift again; a located one cannot.
///
/// This walks the `schema_migrations` autoindex b-tree (one entry per
/// applied migration, no foreign keys, untouched by the backup key
/// strip) to its fullest leaf and flips that leaf's cell-pointer
/// array: every pointer then lands outside the page, which the
/// integrity scan must report. The WAL is checkpointed first so the
/// flipped bytes are the ones a reader sees, not a shadowed copy.
fn damage_a_live_index_page(db_path: &std::path::Path) {
    let (rootpage, page_size) = {
        let conn = rusqlite::Connection::open(db_path).expect("open scratch store");
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .expect("checkpoint the WAL into the main file");
        let rootpage: i64 = conn
            .query_row(
                "SELECT rootpage FROM sqlite_master \
                 WHERE name = 'sqlite_autoindex_schema_migrations_1'",
                [],
                |row| row.get(0),
            )
            .expect("a migrated store carries the schema_migrations autoindex");
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .expect("read page size");
        (rootpage, page_size)
    };
    let page_size = usize::try_from(page_size).expect("page size fits usize");
    let mut bytes = std::fs::read(db_path).unwrap();
    let header = |page: usize| (page - 1) * page_size + if page == 1 { 100 } else { 0 };
    let u16_at = |bytes: &[u8], at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |bytes: &[u8], at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };

    // Interior index pages (0x02) point at child pages from the header's
    // rightmost pointer and from each cell's first four bytes; leaf
    // index pages (0x0a) carry an 8-byte header then the cell-pointer
    // array this fixture damages.
    let mut stack = vec![usize::try_from(rootpage).expect("rootpage fits usize")];
    let mut fullest_leaf: Option<(u16, usize)> = None;
    while let Some(page) = stack.pop() {
        let at = header(page);
        let cells = u16_at(&bytes, at + 3);
        match bytes[at] {
            0x0a => {
                if fullest_leaf.is_none_or(|(fullest, _)| cells > fullest) {
                    fullest_leaf = Some((cells, page));
                }
            }
            0x02 => {
                stack.push(u32_at(&bytes, at + 8) as usize);
                for cell in 0..usize::from(cells) {
                    let pointer = usize::from(u16_at(&bytes, at + 12 + 2 * cell));
                    let child = (page - 1) * page_size + pointer;
                    stack.push(u32_at(&bytes, child) as usize);
                }
            }
            other => panic!("autoindex page {page} has unexpected b-tree type {other:#04x}"),
        }
    }
    let (cells, leaf) = fullest_leaf.expect("the autoindex has a leaf page");
    assert!(
        cells >= 32,
        "the fullest autoindex leaf holds {cells} cells; 32 are needed for a \
         64-byte cell-pointer array to damage"
    );
    let start = header(leaf) + 8;
    for byte in &mut bytes[start..start + 64] {
        *byte ^= 0xFF;
    }
    std::fs::write(db_path, bytes).unwrap();
}

fn write_store_snapshot(path: &std::path::Path, marker: &str) {
    let mut conn = Connection::open(path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE marker(x); INSERT INTO marker VALUES ('{marker}');"
    ))
    .unwrap();
}

/// The oldest genuine snapshot: the init migration's store tables
/// (`settings`/`users` included) with no `schema_migrations` ledger yet.
/// Validation admits it as older-but-acceptable; restore must then run
/// the chain forward over it.
fn write_unmigrated_store_snapshot(path: &std::path::Path, marker: &str) {
    let conn = Connection::open(path).unwrap();
    let init = kasirmu_core::migrations::ALL
        .first()
        .expect("the migration registry starts with the init migration");
    assert!(
        init.id.contains("init"),
        "ALL[0] must be the init migration, got {}",
        init.id
    );
    conn.execute_batch(init.sql).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE marker(x); INSERT INTO marker VALUES ('{marker}');"
    ))
    .unwrap();
}

#[test]
fn restore_refuses_a_connection_without_a_file_on_disk() {
    // The retired fallback assumed a cwd `kasir.db` when `conn.path()` was
    // empty (in-memory or temporary database): the restore "succeeded" by
    // swapping a file the caller never opened, and reported replacement of a
    // database that stayed untouched in memory.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-memory");
    let backup_path = dir.path().join("backup.db");
    write_store_snapshot(&backup_path, "backup");
    let conn = Connection::open_in_memory().unwrap();
    let err = super::run_restore(conn, backup_path.to_str().unwrap())
        .expect_err("restore must refuse an in-memory database");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("in-memory") || rendered.contains("no file"),
        "the refusal must explain the connection has no file: {rendered}"
    );
    // Nothing may have been written into the working directory either.
    assert!(!dir.path().join("kasir.db").exists());
}

/// The other half of the fixture repair: a marker-only file carries no
/// core `settings` table, so it is not a backup snapshot of any store and
/// restore must refuse it before touching the live database. (Core pins
/// the same verdict in
/// `validate_candidate_refuses_a_candidate_missing_core_tables`; this pins
/// that the CLI lane leaves the live store in place and takes no
/// pre-restore snapshot on refusal.)
#[test]
fn restore_refuses_a_candidate_missing_the_core_settings_table() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-no-settings");
    let db_path = dir.path().join("live.db");
    let backup_path = dir.path().join("backup.db");
    write_store_snapshot(&db_path, "live");
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('backup');")
            .unwrap();
    }

    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();
    let err = super::run_restore(conn, backup_path.to_str().unwrap())
        .expect_err("a candidate without the core settings table must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("missing the core table settings"),
        "the refusal must name the missing core table: {rendered}"
    );
    let check = Connection::open(&db_path).unwrap();
    let value: String = check
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        value, "live",
        "a refused candidate must not replace the live store"
    );
    assert!(
        !kasirmu_core::db::pre_restore_snapshot_path(&db_path).exists(),
        "a refused candidate must take no pre-restore snapshot"
    );
}

#[test]
fn restore_removes_wal_sidecars_and_replaces_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore");
    let db_path = dir.path().join("live.db");
    let backup_path = dir.path().join("backup.db");

    // Seed a live store (`migrations::run` leaves it in WAL mode).
    write_store_snapshot(&db_path, "live");
    // Simulate a crashed process: hot sidecars left on disk (a clean
    // close would have removed them).
    std::fs::write(db_path.with_extension("db-wal"), b"hot wal frames").unwrap();
    std::fs::write(db_path.with_extension("db-shm"), b"hot shm").unwrap();

    // A backup snapshot with different content.
    write_store_snapshot(&backup_path, "backup");

    let conn = Connection::open(&db_path).unwrap();
    super::run_restore(conn, backup_path.to_str().unwrap()).unwrap();

    // Sidecars are gone.
    assert!(
        !db_path.with_extension("db-wal").exists(),
        "-wal must be removed"
    );
    assert!(
        !db_path.with_extension("db-shm").exists(),
        "-shm must be removed"
    );

    // The database content is the backup's.
    let check = Connection::open(&db_path).unwrap();
    let value: String = check
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(value, "backup");
    // No explicit cleanup: `dir` is a ScratchDir and removes itself on drop.
}

/// A WAL checkpoint that cannot run must not block the restore: the
/// checkpoint in `restore_database` is belt and braces (core's snapshot
/// reads through the WAL itself), so its failure is a note, not an error.
/// An open transaction on the destination connection makes
/// `PRAGMA wal_checkpoint(TRUNCATE)` fail with "database table is locked";
/// the restore must still swap in the candidate, and the uncommitted row
/// must neither survive the swap nor leak into the pre-restore snapshot.
#[test]
fn restore_proceeds_when_the_wal_checkpoint_cannot_run() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-checkpoint");
    let db_path = dir.path().join("live.db");
    let backup_path = dir.path().join("backup.db");
    write_store_snapshot(&db_path, "live");
    write_store_snapshot(&backup_path, "backup");

    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch("BEGIN; INSERT INTO marker VALUES ('uncommitted');")
        .unwrap();
    // Precondition: the checkpoint really does fail on this connection, so
    // the success below exercises the note-and-continue arm, not a
    // checkpoint that quietly worked.
    assert!(
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .is_err(),
        "precondition: wal_checkpoint must fail inside an open transaction"
    );

    super::run_restore(conn, backup_path.to_str().unwrap())
        .expect("a failed wal_checkpoint must not block the restore");

    let check = Connection::open(&db_path).unwrap();
    let value: String = check
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        value, "backup",
        "the candidate must replace the live store despite the checkpoint failure"
    );
    let snapshot = kasirmu_core::db::pre_restore_snapshot_path(&db_path);
    let snap = Connection::open(&snapshot).unwrap();
    let snap_value: String = snap
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        snap_value, "live",
        "the pre-restore snapshot must hold the committed live store,          not the rolled-back uncommitted row"
    );
}

/// CLI-RESTORE-OLDER-CANDIDATE-NOT-MIGRATED-01: `validate_candidate` accepts
/// an older/unmigrated snapshot and says migrations bring it forward; the CLI
/// restore must honour that promise. Before the fix the file was swapped and
/// the next read lane failed with `no such table: sales`.
#[test]
fn restore_migrates_an_unmigrated_candidate_forward() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-unmigrated");
    let db_path = dir.path().join("live.db");
    let backup_path = dir.path().join("pre-migration.bak");
    write_store_snapshot(&db_path, "live");
    // The oldest genuine snapshot: init-migration store tables (the core
    // `settings`/`users` validation requires) but no schema_migrations
    // ledger — the pre-chain state a marker-only file only pretended to be.
    write_unmigrated_store_snapshot(&backup_path, "old");
    {
        let candidate = Connection::open(&backup_path).unwrap();
        let ledger: i64 = candidate
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master \
                 WHERE type = 'table' AND name = 'schema_migrations'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ledger, 0, "precondition: the candidate carries no ledger");
    }

    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();
    let migrated = super::run_restore(conn, backup_path.to_str().unwrap()).unwrap();
    assert_eq!(
        migrated,
        kasirmu_core::migrations::ALL.len() as i64,
        "restore must report every migration it applied to the candidate"
    );

    let check = Connection::open(&db_path).unwrap();
    let applied: i64 = check
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
        .expect("the restored database must carry its migration ledger");
    assert_eq!(
        applied,
        kasirmu_core::migrations::ALL.len() as i64,
        "restore must bring the candidate forward to this build's schema"
    );
    let sales: i64 = check
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'sales'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        sales, 1,
        "the restored database must be usable by the read lanes"
    );
    let value: String = check
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(value, "old", "the candidate's own data is what remains");
}

/// CLI-BACKUP-EXPORT-OUTPUT-PARENT-01: `kasir backup --output backups/live.db`
/// against a missing directory died with `internal error: failed to open
/// backup temporary file '<path>.tmp-<uuid>': unable to open database file`,
/// while `--db` and the GUI export already create the missing parent. Both
/// write lanes now create the output directory first.
#[test]
fn backup_and_export_create_a_missing_output_parent_directory() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-output-parent");
    let db_path = dir.path().join("live.db");
    {
        let mut conn = Connection::open(&db_path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();

    // backup: nested parent two levels deep.
    let backup = dir.path().join("backups").join("2026").join("live.db");
    assert!(
        !backup.parent().unwrap().exists(),
        "precondition: backup parent is absent"
    );
    super::run_backup(&conn, backup.to_str().unwrap(), false)
        .expect("backup must create its output directory");
    assert!(
        backup.is_file(),
        "backup file must exist under the created directory"
    );

    // export: same shape.
    let export = dir.path().join("exports").join("pkg.kasirpkg");
    assert!(
        !export.parent().unwrap().exists(),
        "precondition: export parent is absent"
    );
    super::run_export_kasirpkg(
        &conn,
        export.to_str().unwrap(),
        "settings",
        "correct-horse-battery-staple",
    )
    .expect("export must create its output directory");
    assert!(
        export.is_file(),
        "package file must exist under the created directory"
    );
}

/// `kasir backup --verify` reopens the snapshot read-only and runs the
/// integrity check before reporting success: a healthy store verifies, and
/// the verified file is a usable snapshot carrying the live content.
#[test]
fn backup_verify_passes_on_a_healthy_store_and_keeps_the_snapshot() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-backup-verify");
    let db_path = dir.path().join("live.db");
    write_store_snapshot(&db_path, "live");
    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();

    let backup = dir.path().join("verified.db");
    super::run_backup(&conn, backup.to_str().unwrap(), true)
        .expect("a healthy backup must pass verification");
    assert!(backup.is_file(), "the verified snapshot is kept");

    let check = Connection::open(&backup).unwrap();
    let value: String = check
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(value, "live", "the snapshot carries the live content");
}

/// The verify second belt: a snapshot damaged after promotion (or a core
/// check that ever narrows) must surface as findings, not a clean pass, and
/// a snapshot that cannot even be reopened refuses naming the reopen step.
/// Through `run_backup` alone this arm is unreachable — core verifies
/// before promotion — so it is pinned at the extracted seam.
#[test]
fn verify_backup_snapshot_reports_a_damaged_snapshot_and_a_missing_one() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-backup-verify-findings");
    let snapshot = dir.path().join("snapshot.db");
    write_store_snapshot(&snapshot, "live");

    let healthy = super::verify_backup_snapshot(snapshot.to_str().unwrap())
        .expect("a healthy snapshot reopens");
    assert!(
        healthy.is_empty(),
        "healthy snapshot has no findings: {healthy:?}"
    );

    // Same damaged-page shape as the black-box damaged-store pin, so
    // the file still opens as SQLite and the scan reaches the damage.
    damage_a_live_index_page(&snapshot);
    let findings = super::verify_backup_snapshot(snapshot.to_str().unwrap())
        .expect("a damaged snapshot still reopens for inspection");
    // The integrity scan itself errors on this damage shape, so the
    // finding carries SQLite's malformed-image verdict rather than the
    // corruption wrapper a completed scan produces; either way it is a
    // finding, never a clean pass.
    assert!(
        findings
            .iter()
            .any(|f| f.contains("malformed") || f.contains("corruption")),
        "damage must be reported as a finding: {findings:?}"
    );

    let missing = dir.path().join("no-such-snapshot.db");
    let err = super::verify_backup_snapshot(missing.to_str().unwrap())
        .expect_err("a missing snapshot cannot verify");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("reopening the backup at"),
        "the refusal must name the reopen step: {rendered}"
    );
}

/// Findings turn the backup into a `Finding` error (exit 1) that counts the
/// problems and names where the file was kept — the snapshot is evidence,
/// never deleted on a failed verify. No findings is a clean success.
#[test]
fn backup_findings_are_a_finding_error_and_the_file_is_kept() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-backup-findings-kept");
    let output = dir.path().join("kept.db");
    std::fs::write(&output, b"snapshot bytes").unwrap();

    let err = super::finish_backup(
        output.to_str().unwrap(),
        true,
        vec!["first problem".to_string(), "second problem".to_string()],
    )
    .expect_err("findings must fail the backup");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Finding(_)), "got {cli:?}");
    assert_eq!(cli.exit_code(), 1);
    let rendered = cli.to_string();
    assert!(
        rendered.contains("2 problem(s)"),
        "the error counts the findings: {rendered}"
    );
    assert!(
        rendered.contains(output.to_str().unwrap()),
        "the error names where the file was kept: {rendered}"
    );
    assert_eq!(
        std::fs::read(&output).unwrap(),
        b"snapshot bytes",
        "a failed verify keeps the snapshot file untouched"
    );

    super::finish_backup(output.to_str().unwrap(), true, Vec::new())
        .expect("no findings is a clean backup");
}

/// A blank `--output` is a typed validation refusal (exit 4), and an output
/// parent that is an existing file refuses naming the directory it could
/// not create — neither may fall through to a raw snapshot-open error or
/// create anything.
#[test]
fn backup_refuses_a_blank_output_and_a_parent_that_is_a_file() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-backup-refusals");
    let db_path = dir.path().join("live.db");
    write_store_snapshot(&db_path, "live");
    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();

    let blank =
        super::run_backup(&conn, "   ", false).expect_err("a blank output path must be refused");
    let cli = blank.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert_eq!(cli.exit_code(), 4);

    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let nested = blocker.join("live.db");
    let err = super::run_backup(&conn, nested.to_str().unwrap(), false)
        .expect_err("a parent that is a file must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("creating output directory"),
        "the refusal must name the directory step: {rendered}"
    );
    assert_eq!(
        std::fs::read(&blocker).unwrap(),
        b"not a directory",
        "the blocking file is untouched"
    );
}

/// CLI-BACKUP-OUTPUT-BLANK-NAME-01: the blank output guard only
/// refused a wholly-whitespace string, so an output of backups/ plus three spaces
/// created a real backup file whose name is spaces — invisible in a
/// listing, exactly the blank-named file CLI-DB-BLANK-PATH-01 refuses
/// for the db path. An output naming an existing directory (or ending in a
/// slash, naming a directory that does not exist yet) likewise fell
/// through to a raw snapshot/write error. Every lane sharing
/// ensure_output_parent (backup, export-csv, package export) must
/// refuse these up front as typed validation and create nothing.
#[test]
fn output_paths_that_name_no_findable_file_are_refused() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-output-blank-name");
    let db_path = dir.path().join("live.db");
    write_store_snapshot(&db_path, "live");
    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();

    let blank_named = dir.path().join("backups").join("   ");
    let err = super::run_backup(&conn, blank_named.to_str().unwrap(), false)
        .expect_err("a blank final component must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert_eq!(cli.exit_code(), 4);
    assert!(
        !blank_named.exists(),
        "no blank-named backup file may be created"
    );
    assert!(
        !dir.path().join("backups").exists(),
        "the refusal runs before the output directory is created"
    );

    // The export-csv lane shares the guard.
    let blank_csv = dir.path().join("reports").join("\t");
    let err = super::run_export_window(
        &conn,
        "daily-summary",
        None,
        None,
        Some(blank_csv.to_str().unwrap()),
    )
    .expect_err("a blank export filename must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert!(!blank_csv.exists(), "no blank-named report may be created");

    // An existing directory is not an output file.
    let existing_dir = dir.path().join("snapshots");
    std::fs::create_dir(&existing_dir).unwrap();
    let err = super::run_backup(&conn, existing_dir.to_str().unwrap(), false)
        .expect_err("a directory output must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert!(
        std::fs::read_dir(&existing_dir).unwrap().next().is_none(),
        "nothing may be written into the named directory"
    );

    // A trailing slash names a directory, existing or not.
    let slash = format!("{}/", dir.path().join("newdir").display());
    let err = super::run_backup(&conn, &slash, false)
        .expect_err("a trailing-slash output must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert!(
        !dir.path().join("newdir").exists(),
        "the named directory must not be created"
    );

    // Dot segments name a directory, not a file inside it.
    for dot in [dir.path().join("."), dir.path().join("sub").join("..")] {
        let err = super::run_backup(&conn, dot.to_str().unwrap(), false)
            .expect_err("a dot-segment output must be refused");
        let cli = err.downcast::<CliError>().expect("typed CliError");
        assert!(matches!(
            cli,
            CliError::Validation {
                field: "output",
                ..
            }
        ));
    }
    assert!(
        !dir.path().join("sub").exists(),
        "the dot-segment refusal creates no directory"
    );
}

/// CLI-RESTORE-FRESH-SNAPSHOT-01: restoring into a path that did not exist
/// opens (and so creates) an empty destination first. The pre-restore snapshot
/// of that empty file used to be kept and announced — `pre-restore snapshot:
/// <db>.pre-restore.db` — presenting a 4 KiB empty file as an operator's
/// recovery point. A fresh destination has nothing to preserve, so the empty
/// snapshot must be removed.
#[test]
fn restore_into_a_fresh_destination_leaves_no_empty_pre_restore_snapshot() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-fresh");
    let backup_path = dir.path().join("backup.db");
    write_store_snapshot(&backup_path, "backup");
    let db_path = dir.path().join("fresh.db");
    assert!(!db_path.exists(), "precondition: destination absent");
    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();
    assert!(db_path.exists(), "precondition: open_db created the file");

    let (_report, destination_was_empty) =
        super::restore_database(conn, backup_path.to_str().unwrap()).unwrap();
    assert!(
        destination_was_empty,
        "the fresh destination had no schema before the swap"
    );
    let snapshot = kasirmu_core::db::pre_restore_snapshot_path(&db_path);
    assert!(
        !snapshot.exists(),
        "an empty snapshot must not be left behind at {}",
        snapshot.display()
    );
    let check = Connection::open(&db_path).unwrap();
    let value: String = check
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(value, "backup");
}

/// The live-destination half of CLI-RESTORE-FRESH-SNAPSHOT-01: a store that
/// DID hold schema keeps its pre-restore snapshot (the operator recovery
/// point) and the flag tells the CLI to print its path.
#[test]
fn restore_over_a_live_destination_keeps_its_pre_restore_snapshot() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-live");
    let backup_path = dir.path().join("backup.db");
    write_store_snapshot(&backup_path, "backup");
    let db_path = dir.path().join("live.db");
    write_store_snapshot(&db_path, "live");

    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();
    let (_report, destination_was_empty) =
        super::restore_database(conn, backup_path.to_str().unwrap()).unwrap();
    assert!(
        !destination_was_empty,
        "the live destination held schema and must be treated as live"
    );
    let snapshot = kasirmu_core::db::pre_restore_snapshot_path(&db_path);
    assert!(
        snapshot.exists(),
        "the live pre-restore snapshot must survive at {}",
        snapshot.display()
    );
    let snap = Connection::open(&snapshot).unwrap();
    let value: String = snap
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        value, "live",
        "the snapshot holds the replaced store's data"
    );
}

/// The schema probe behind CLI-RESTORE-FRESH-SNAPSHOT-01 counts user
/// tables, nothing else: the live-destination fixture is a fully migrated
/// store, which also carries indexes and `sqlite_sequence`, so counting
/// either of those instead of user tables survived mutation testing. A
/// destination holding one bare user table — no index, no AUTOINCREMENT
/// ledger — is a live store whose pre-restore snapshot must be kept.
#[test]
fn restore_over_a_bare_table_destination_keeps_its_pre_restore_snapshot() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-bare-table");
    let backup_path = dir.path().join("backup.db");
    write_store_snapshot(&backup_path, "backup");
    let db_path = dir.path().join("live.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('live');")
            .unwrap();
    }

    let conn = Connection::open(&db_path).unwrap();
    let (_report, destination_was_empty) =
        super::restore_database(conn, backup_path.to_str().unwrap()).unwrap();
    assert!(
        !destination_was_empty,
        "a destination holding a user table is not empty, index or no index"
    );
    let snapshot = kasirmu_core::db::pre_restore_snapshot_path(&db_path);
    assert!(
        snapshot.exists(),
        "the bare-table destination's snapshot must survive at {}",
        snapshot.display()
    );
    let snap = Connection::open(&snapshot).unwrap();
    let value: String = snap
        .query_row("SELECT x FROM marker", [], |r| r.get(0))
        .unwrap();
    assert_eq!(value, "live", "the snapshot holds the replaced data");
}

// ── CLI-READ-GHOST-01: a read lane must not create the database ──────

/// CLI-SEED-DEMO-NO-SLICE-01: a bare `seed-demo` is refused before the
/// database is opened, so a mistyped --db creates no file and no sidecars.
#[test]
fn seed_demo_without_a_slice_refuses_before_opening_a_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-seed-noslice");
    let path = dir.path().join("ghost.db");
    let command = Command::SeedDemo(SeedDemoArgs {
        retail: false,
        restaurant: false,
        all: false,
        days: 1,
    });
    let err = match super::open_for_command(&command, path.to_str().unwrap()) {
        Ok(_) => panic!("bare seed-demo must refuse"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("--retail"),
        "names the slices: {err}"
    );
    assert!(!path.exists(), "no database file may be created");
    for sidecar in ["ghost.db-wal", "ghost.db-shm"] {
        assert!(
            !dir.path().join(sidecar).exists(),
            "no {sidecar} may be created"
        );
    }
}

/// CLI-SEED-DEMO-ZERO-DAYS-01: `--days 0` is refused before the database is
/// opened, so a mistyped --db creates no file and no sidecars.
#[test]
fn seed_demo_with_zero_days_refuses_before_opening_a_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-seed-zerodays");
    let path = dir.path().join("ghost.db");
    let command = Command::SeedDemo(SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 0,
    });
    let err = match super::open_for_command(&command, path.to_str().unwrap()) {
        Ok(_) => panic!("seed-demo --days 0 must refuse"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("--days must be at least 1"),
        "names the minimum: {err}"
    );
    assert!(!path.exists(), "no database file may be created");
    for sidecar in ["ghost.db-wal", "ghost.db-shm"] {
        assert!(
            !dir.path().join(sidecar).exists(),
            "no {sidecar} may be created"
        );
    }
}

/// CLI-SEED-DEMO-DAYS-OVERFLOW-01: a `--days` above the cap is refused before
/// the database is opened, so a mistyped --db creates no file and no sidecars
/// (the old run migrated the file and then panicked in chrono).
#[test]
fn seed_demo_with_an_overflowing_days_window_refuses_before_opening_a_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-seed-hugedays");
    let path = dir.path().join("ghost.db");
    let command = Command::SeedDemo(SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 4_000_000_000,
    });
    let err = match super::open_for_command(&command, path.to_str().unwrap()) {
        Ok(_) => panic!("seed-demo --days 4000000000 must refuse"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("--days must be at most"),
        "names the cap: {err}"
    );
    assert!(!path.exists(), "no database file may be created");
    for sidecar in ["ghost.db-wal", "ghost.db-shm"] {
        assert!(
            !dir.path().join(sidecar).exists(),
            "no {sidecar} may be created"
        );
    }
}

/// A read/inspection lane pointed at a path that does not exist must refuse
/// BEFORE opening anything: `open_db` would create a ghost database (and its
/// sidecars), and the very next statement would report "no such table" about
/// a file the command itself had just made.
#[test]
fn read_lanes_refuse_a_missing_database_and_create_nothing() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-read-ghost");
    let path = dir.path().join("typo.db");
    assert!(!path.exists(), "precondition: fresh dir has no db");

    let commands: Vec<Command> = vec![
        Command::Product(ProductArgs {
            action: ProductAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::Category(CategoryArgs {
            action: CategoryAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::Inventory(InventoryArgs {
            action: InventoryAction::Get {
                sku: "SKU-1".to_string(),
            },
        }),
        Command::Sale(SaleArgs {
            action: SaleAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::Customer(CustomerArgs {
            action: CustomerAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::User(UserArgs {
            action: UserAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::ExportCsv {
            kind: "daily-summary".to_string(),
            from: None,
            to: None,
            output: None,
        },
        Command::Backup {
            output: "backup.db".to_string(),
            verify: false,
        },
        Command::Export {
            output: "pkg.kasirpkg".to_string(),
            types: "all".to_string(),
            password: "secret".to_string(),
        },
    ];

    for command in &commands {
        let err = match super::open_for_command(command, path.to_str().unwrap()) {
            Ok(_) => panic!("{} must refuse a missing database", command_label(command)),
            Err(e) => e,
        };
        let msg = err.to_string();
        assert!(
            msg.contains("typo.db"),
            "{}: refusal must name the path: {msg}",
            command_label(command)
        );
        assert!(
            msg.contains("never creates one") || msg.contains("would have to create"),
            "{}: refusal must say the create is the reason: {msg}",
            command_label(command)
        );
        assert!(
            !path.exists(),
            "{}: refused call must not create the database",
            command_label(command)
        );
        for sidecar in ["typo.db-wal", "typo.db-shm"] {
            assert!(
                !dir.path().join(sidecar).exists(),
                "{}: no {sidecar} may be created beside a refused path",
                command_label(command)
            );
        }
    }
}

/// The read-lane ghost guard above pins product/category/inventory/sale/
/// customer/user/export-csv/backup/export. The remaining lanes routed
/// through open_for_command -- settings, audit and report (the generic
/// existing-store arm), db status/check/vacuum (the diagnostics split)
/// and import (path guard only, so dry-run stays available on an
/// unmigrated file) -- must refuse a missing database the same way,
/// naming their own lane, and create neither the file nor sidecars.
/// A lane accidentally routed to the provisioning open would create the
/// ghost and then report on a store it had just made.
#[test]
fn remaining_lanes_refuse_a_missing_database_and_create_nothing() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-read-ghost-rest");
    let path = dir.path().join("typo.db");
    let path_s = path.to_str().unwrap();

    let cases: Vec<(Command, &str)> = vec![
        (
            Command::Settings(SettingsArgs {
                action: SettingsAction::List,
            }),
            "settings",
        ),
        (
            Command::Audit(AuditArgs {
                action: AuditAction::List {
                    limit: None,
                    offset: None,
                    since: None,
                    until: None,
                    actor: None,
                    action: None,
                    outcome: None,
                },
            }),
            "audit",
        ),
        (
            Command::Report(ReportArgs {
                action: ReportAction::Margin {
                    from: "2026-12-01".to_string(),
                    to: "2026-12-27".to_string(),
                },
            }),
            "report",
        ),
        (
            Command::Db(DbArgs {
                action: DbAction::Status,
            }),
            "db",
        ),
        (
            Command::Db(DbArgs {
                action: DbAction::Check { quick: false },
            }),
            "db",
        ),
        (
            Command::Db(DbArgs {
                action: DbAction::Vacuum { confirm: false },
            }),
            "db",
        ),
        (
            Command::Import {
                input: "pkg.kasirpkg".to_string(),
                password: "unused".to_string(),
                dry_run: true,
                allow_owner_import: false,
            },
            "import",
        ),
    ];

    for (command, lane) in &cases {
        let err = match super::open_for_command(command, path_s) {
            Ok(_) => panic!("{lane} must refuse a missing database"),
            Err(e) => e,
        };
        let msg = format!("{err:#}");
        assert!(
            msg.contains(&format!("kasir {lane}")),
            "{lane}: refusal must name its own lane: {msg}"
        );
        assert!(
            msg.contains("typo.db"),
            "{lane}: refusal must name the path: {msg}"
        );
        assert!(
            !path.exists(),
            "{lane}: refused call must not create the database"
        );
        for sidecar in ["typo.db-wal", "typo.db-shm"] {
            assert!(
                !dir.path().join(sidecar).exists(),
                "{lane}: no {sidecar} may be created beside a refused path"
            );
        }
    }
}
