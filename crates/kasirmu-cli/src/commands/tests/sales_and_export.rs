#[allow(unused_imports)]
use super::super::user::validate_phc_pin_hash;
use super::*;
#[allow(unused_imports)]
use kasirmu_core::ProductType;
#[allow(unused_imports)]
use rusqlite::{Connection, params};

#[test]
fn import_dry_run_still_opens_an_existing_unmigrated_file() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-unmigrated-dryrun");
    let path = dir.path().join("foreign.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE t(x INTEGER);").unwrap();
    }
    let command = Command::Import {
        input: dir
            .path()
            .join("pkg.kasirpkg")
            .to_string_lossy()
            .into_owned(),
        password: "pw".into(),
        dry_run: true,
        allow_owner_import: false,
    };
    super::open_for_command(&command, path.to_str().unwrap())
        .expect("import --dry-run must still open an existing file; the schema guard is for non-dry-run import");
}

/// CLI-FOREIGN-SETTINGS-TABLE-01: a foreign SQLite file that happens to carry
/// a table named `settings` (a common name in other apps) passed the old
/// `settings`-only schema probe, and every read lane then died with a raw
/// `no such table: products` / `no such table: sales` /
/// `no such table: stock_movements` chain — the exact CLI-READ-UNMIGRATED-LANE-
/// SCHEMA-01 symptom, narrowed to files that happen to have that one table.
/// The guard now requires every core store table from the initial migration.
#[test]
fn foreign_settings_table_does_not_pass_the_migrated_schema_guard() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-foreign-settings");
    let path = dir.path().join("foreign.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT, updated_at TEXT);
             INSERT INTO settings VALUES ('store.name', 'Other App', '2020-01-01');
             CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (7);",
        )
        .unwrap();
    }

    let commands: Vec<Command> = vec![
        Command::Product(ProductArgs {
            action: ProductAction::List {
                limit: None,
                offset: None,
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
        Command::ExportCsv {
            kind: "daily-summary".to_string(),
            from: None,
            to: None,
            output: None,
        },
        Command::StockVariance(StockVarianceArgs {
            min_difference: 1,
            limit: 100,
        }),
    ];

    for command in &commands {
        let err = match super::open_for_command(command, path.to_str().unwrap()) {
            Ok(_) => panic!(
                "{} must refuse a foreign SQLite file with a settings table",
                command_label(command)
            ),
            Err(e) => e,
        };
        let msg = format!("{err:#}");
        assert!(
            msg.contains("not a migrated kasir.mu store")
                && msg.contains("missing core table(s)")
                && msg.contains("products"),
            "{}: refusal must name the missing core schema: {msg}",
            command_label(command)
        );
        assert!(
            !msg.contains("database error: no such table") && !msg.contains("Error code 1"),
            "{}: the raw SQL chain must not be what the operator sees: {msg}",
            command_label(command)
        );
    }

    // The foreign database is untouched apart from the WAL pragma.
    let conn = Connection::open(&path).unwrap();
    let value: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(value, "Other App");
    let kasir_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('products','sales','stock_movements')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kasir_tables, 0, "the refusal must create no kasir table");
}

/// CLI-READ-UNMIGRATED-LANE-SCHEMA-01 (second half): a file that is not a
/// SQLite database at all used to die at `enabling WAL` with the raw rusqlite
/// chain "file is not a database / Error code 26". Name the file and the real
/// problem — on every lane, provisioning included (migrate cannot migrate a
/// text file either).
#[test]
fn a_non_sqlite_file_is_refused_with_a_named_error_not_a_wal_chain() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-not-sqlite");
    let path = dir.path().join("text.db");
    std::fs::write(&path, b"hello, not a database\n").unwrap();
    let before = std::fs::read(&path).unwrap();

    for command in [
        Command::Product(ProductArgs {
            action: ProductAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::Migrate(MigrateArgs { check: false }),
    ] {
        let err = match super::open_for_command(&command, path.to_str().unwrap()) {
            Ok(_) => panic!("{command:?} must refuse a non-SQLite file"),
            Err(e) => e,
        };
        let msg = format!("{err:#}");
        assert!(
            msg.contains("is not a SQLite database") && msg.contains("text.db"),
            "the refusal must name the file and the real problem: {msg}"
        );
        assert!(
            !msg.contains("enabling WAL"),
            "the raw WAL chain must not be what the operator sees: {msg}"
        );
    }

    // The file is untouched: same bytes, no sidecars.
    assert_eq!(std::fs::read(&path).unwrap(), before);
    for sidecar in ["text.db-wal", "text.db-shm"] {
        assert!(!dir.path().join(sidecar).exists());
    }
}

// ── CLI-PRODUCT-UPDATE-WIPE-01: omitted flags must not clear fields ──

/// `kasir product update SKU Name Price` without `--category-id` or
/// `--barcode` must leave those columns alone. The clap help says
/// "empty to clear", so omitted and empty have always been documented as
/// different — the CLI collapsed both to `None`, which `Store::update_product`
/// writes as SQL NULL, silently wiping a product's category and barcode on
/// every plain price/name edit.
#[test]
fn product_update_with_omitted_optional_flags_keeps_category_and_barcode() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let usd = Currency::from_str("USD").unwrap();
    store
        .create_category("cat-1", "Drinks", "#fff", "")
        .unwrap();
    store
        .create_product(
            "SKU-1",
            "Widget",
            Money {
                minor_units: 500,
                currency: usd,
            },
            Some("cat-1"),
            Some("12345"),
            0,
            None,
        )
        .unwrap();

    // Plain edit: name and price only, no category/barcode flags.
    run_product_update(
        &store,
        "SKU-1",
        "Widget v2",
        600,
        Some("USD"),
        None,
        None,
        None,
    )
    .unwrap();

    let p = store.get_product("SKU-1").unwrap().unwrap();
    assert_eq!(p.product.name, "Widget v2");
    assert_eq!(p.product.price.minor_units, 600);
    assert_eq!(
        p.product.category_id.as_deref(),
        Some("cat-1"),
        "an omitted --category-id must not wipe the category"
    );
    assert_eq!(
        p.product.barcode.as_ref().map(|b| b.as_str()),
        Some("12345"),
        "an omitted --barcode must not wipe the barcode"
    );

    // Explicit empty still clears, as the clap help promises.
    run_product_update(
        &store,
        "SKU-1",
        "Widget v2",
        600,
        Some("USD"),
        Some(""),
        Some(""),
        None,
    )
    .unwrap();
    let p = store.get_product("SKU-1").unwrap().unwrap();
    assert_eq!(
        p.product.category_id, None,
        "explicit empty clears category"
    );
    assert_eq!(p.product.barcode, None, "explicit empty clears barcode");
}

// ── CLI-PRODUCT-UPDATE-CONFLICT-CASE-01: a duplicate barcode on `update`
//    must fail with the same `Conflict:` wording as `create`.

/// `product create` renders a duplicate as `Conflict: product already exists
/// (…)`; `update` fell through to the core Display (`conflict: …`). Both verbs
/// surface the same CoreError::Conflict and a script matching on the message
/// must see one casing.
#[test]
fn product_update_conflict_uses_the_same_casing_as_create() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let usd = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 1000,
        currency: usd,
    };
    store
        .create_product("SKU-1", "Widget", money, None, Some("BC-1"), 0, None)
        .unwrap();
    store
        .create_product("SKU-2", "Gadget", money, None, Some("BC-2"), 0, None)
        .unwrap();

    let err = run_product_update(
        &store,
        "SKU-2",
        "Gadget",
        1000,
        Some("USD"),
        None,
        Some("BC-1"),
        None,
    )
    .expect_err("a duplicate barcode must be refused");
    let msg = err.to_string();
    assert!(
        msg.starts_with("Conflict: product already exists"),
        "update must use the capitalised Conflict wording, got: {msg}"
    );
    assert!(
        !msg.starts_with("conflict:"),
        "the raw core Display spelling must not leak through update, got: {msg}"
    );
}

// ── CLI-PRODUCT-UPDATE-CURRENCY-01: an omitted --currency must not rewrite
//    the money unit. The category/barcode fix above taught the command layer
//    that omitted ≠ empty; `--currency` kept a clap `default_value = "USD"`,
//    so a plain edit of an IDR product silently re-denominated its price.

/// Parse the way the binary parses (`kasir product update …` with NO
/// `--currency` flag) and run the command through the real dispatcher. The
/// product is priced in IDR; the plain edit must leave it in IDR.
#[test]
fn product_update_without_currency_flag_keeps_the_products_currency() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    store
        .create_product(
            "SKU-IDR",
            "Kopi",
            Money {
                minor_units: 15000,
                currency: Currency::from_str("IDR").unwrap(),
            },
            None,
            None,
            0,
            None,
        )
        .unwrap();

    let cli = Cli::try_parse_from([
        "kasir",
        "product",
        "update",
        "SKU-IDR",
        "Kopi Susu",
        "18000",
    ])
    .expect("a plain update parses without --currency");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-IDR").unwrap().unwrap();
    assert_eq!(p.product.name, "Kopi Susu");
    assert_eq!(p.product.price.minor_units, 18000);
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "IDR",
        "omitting --currency must not re-denominate the price (IDR → USD)"
    );
}

/// CLI-PRODUCT-CREATE-CURRENCY-DEFAULT-01: `product create` without
/// `--currency` used to pin the new product to USD via clap's
/// `default_value = "USD"`, so in an IDR store `kasir product create SKU Name
/// 15000` stored `15000 USD` (a 100x wrong amount, and 1000x in a KWD store).
/// Omitted must resolve from the store's `currency.default`.
#[test]
fn product_create_without_currency_flag_uses_the_store_default_currency() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();
    let store = make_store(&conn);

    let cli = Cli::try_parse_from(["kasir", "product", "create", "SKU-NOCUR", "Kopi", "15000"])
        .expect("product create parses without --currency");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-NOCUR").unwrap().unwrap();
    assert_eq!(p.product.price.minor_units, 15000);
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "IDR",
        "omitting --currency must use the store's default currency, not USD"
    );
}

/// With no `currency.default` configured (a migrated-but-never-provisioned
/// store), the historical USD fallback still applies so the command stays
/// usable.
#[test]
fn product_create_without_currency_flag_falls_back_to_usd_when_default_is_unset() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    let cli = Cli::try_parse_from(["kasir", "product", "create", "SKU-NODEFAULT", "Teh", "8000"])
        .expect("product create parses without --currency");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-NODEFAULT").unwrap().unwrap();
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "USD"
    );
}

/// An explicit `--currency` still wins and overrides the store default.
#[test]
fn product_create_with_explicit_currency_overrides_the_store_default() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();
    let store = make_store(&conn);

    let cli = Cli::try_parse_from([
        "kasir",
        "product",
        "create",
        "SKU-EXPLICIT",
        "Kopi",
        "15000",
        "--currency",
        "SGD",
    ])
    .expect("product create parses with --currency");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-EXPLICIT").unwrap().unwrap();
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "SGD"
    );
}

/// The explicit flag still wins, and an explicit empty is a parse error
/// rather than a silent currency change.
#[test]
fn product_update_with_explicit_currency_switches_it() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    store
        .create_product(
            "SKU-IDR2",
            "Teh",
            Money {
                minor_units: 8000,
                currency: Currency::from_str("IDR").unwrap(),
            },
            None,
            None,
            0,
            None,
        )
        .unwrap();

    let cli = Cli::try_parse_from([
        "kasir",
        "product",
        "update",
        "SKU-IDR2",
        "Teh",
        "8000",
        "--currency",
        "USD",
    ])
    .expect("an explicit --currency parses");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-IDR2").unwrap().unwrap();
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "USD",
        "an explicit --currency must switch the unit"
    );
}

#[test]
fn product_update_missing_sku_without_optional_flags_still_reports_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let err = run_product_update(&store, "NOPE", "X", 100, Some("USD"), None, None, None)
        .expect_err("an unknown SKU must fail");
    assert!(
        format!("{err:#}").contains("Product not found"),
        "error must name the not-found: {err:#}"
    );
}

// ── CLI-LIST-CURRENCY-CODE-01: list rows must name their currency ────

#[test]
fn list_rows_format_money_with_its_currency_code() {
    // The two lists used to print `format_minor(...)` alone, so 1200 USD and
    // 1200 IDR both read as `1200`/`12.00` with nothing to tell them apart.
    // `product get` / `sale get` already print the code; the list now matches.
    assert_eq!(
        format_money_with_code(1200, Currency::from_str("USD").unwrap()),
        "12.00 USD"
    );
    assert_eq!(
        format_money_with_code(1200, Currency::from_str("IDR").unwrap()),
        "1200 IDR"
    );
    assert_eq!(
        format_money_with_code(1200, Currency::from_str("KWD").unwrap()),
        "1.200 KWD"
    );
    // Negative sub-major amounts keep their sign and code.
    assert_eq!(
        format_money_with_code(-12, Currency::from_str("USD").unwrap()),
        "-0.12 USD"
    );
}

// ── CLI-CUSTOMER-SPENT-MINOR-01: spent is minor units, not major ────

#[test]
fn customer_spent_formats_minor_units_using_the_stored_currency() {
    assert_eq!(format_customer_spent(12345, "USD"), "123.45 USD");
    assert_eq!(format_customer_spent(12345, "IDR"), "12345 IDR");
    assert_eq!(format_customer_spent(12345, "KWD"), "12.345 KWD");
    // Stored currency is free-form: an unparseable code must not panic,
    // and the value is still reported as minor units with its code.
    assert_eq!(format_customer_spent(12345, "US"), "12345 US");
}

// ── CLI-SALE-LIST-UTF8-SLICE-01: `created_at` is free-form TEXT ─────

#[test]
fn sale_list_date_prefix_never_panics_on_a_multibyte_boundary() {
    // "abcdefgh1é9": byte 10 falls INSIDE 'é' (bytes 9..11), which made the
    // retired `&date_str[..10]` panic the whole `sale list` command.
    assert_eq!(sale_date_prefix("abcdefgh1é9"), "abcdefgh1é");
    // Ordinary RFC-3339 rows keep the YYYY-MM-DD prefix.
    assert_eq!(sale_date_prefix("2026-12-22T11:00:00.000Z"), "2026-12-22");
    assert_eq!(sale_date_prefix("2026-12-22"), "2026-12-22");
    assert_eq!(sale_date_prefix(""), "");
}

// ── CLI-INITDB-RESETS-LIVE-STORE-01: init-db must not overwrite a live store ──

/// Re-running `init-db` against an already-seeded store overwrote its
/// identity (`store.name`, `currency.default`) back to `My Store` / `USD`
/// and re-applied the requested feature preset, while printing success. The
/// command is a first-run PROVISIONER; a populated store must be refused.
#[test]
fn init_db_refuses_to_reseed_an_already_initialised_store() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };
    run_init_db(&mut conn, &args).expect("first run provisions the store");

    kasirmu_core::Settings::set_store_name(&conn, "Warung Sedap").unwrap();
    kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();

    let err = run_init_db(&mut conn, &args)
        .expect_err("init-db must refuse a store that is already initialised");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("already") || rendered.contains("initialis"),
        "the refusal must say the store is already initialised: {rendered}"
    );
    assert_eq!(
        kasirmu_core::Settings::get_store_name(&conn)
            .unwrap()
            .as_deref(),
        Some("Warung Sedap"),
        "a refused init-db must leave the store name untouched"
    );
    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn)
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "a refused init-db must leave the default currency untouched"
    );
}

/// Mutation survivor: the already-initialised guard is an OR — either
/// marker alone (a store name with no setup flag, or the setup flag with
/// no store name) must refuse, or re-running init-db would reset the
/// live name/currency to My Store/USD. The reseed test above sets both
/// markers (a completed first run), so an AND mutant passed it.
#[test]
fn init_db_refuses_when_either_initialised_marker_is_set_alone() {
    for marker in ["store-name", "setup-complete"] {
        let mut conn = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();
        if marker == "store-name" {
            kasirmu_core::Settings::set_store_name(&conn, "Warung Sedap").unwrap();
        } else {
            kasirmu_core::Settings::set(
                &conn,
                kasirmu_core::settings::keys::SETUP_COMPLETE,
                "true",
            )
            .unwrap();
        }
        let args = InitDbArgs {
            preset: "simple-retail".into(),
        };
        run_init_db(&mut conn, &args)
            .expect_err("init-db must refuse when either marker is set alone");
        assert_eq!(
            kasirmu_core::Settings::get_default_currency(&conn)
                .unwrap()
                .as_deref(),
            Some("IDR"),
            "{marker}: a refused init-db must not re-denominate the store"
        );
        if marker == "setup-complete" {
            assert_eq!(
                kasirmu_core::Settings::get_store_name(&conn).unwrap(),
                None,
                "a refused init-db must not seed the default store name"
            );
        }
    }
}

/// CLI-INITDB-RESEEDS-DATA-STORE-01: the "already initialised" guard only
/// looked at `setup_complete` and `store.name` — the two markers init-db
/// itself sets. A store carrying business data but neither marker (measured:
/// a `seed-demo` store with 65 products, 64 IDR sales, currency.default IDR,
/// no store name, setup_complete unset) passed the guard and `init-db`
/// printed "database initialised successfully" after silently re-denominating
/// it: currency.default IDR -> USD, store.name -> "My Store". Later product
/// and customer creates read currency.default, pricing new stock 100x off.
#[test]
fn init_db_refuses_a_seed_demo_store_and_keeps_its_currency() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-initdb-data-store");
    let path = dir.path().join("demo.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let seed_args = crate::cli::SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    crate::seed_demo::run_seed_demo(&conn, &seed_args).expect("seed-demo must seed the store");
    let before_currency = kasirmu_core::Settings::get_default_currency(&conn).unwrap();
    assert_eq!(
        before_currency.as_deref(),
        Some("IDR"),
        "precondition: the demo store is in IDR"
    );
    assert_eq!(
        kasirmu_core::Settings::get_store_name(&conn).unwrap(),
        None,
        "precondition: no store name set (the marker guard alone does not catch it)"
    );

    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };
    let err = run_init_db(&mut conn, &args).expect_err("init-db must refuse a store holding data");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("already holds data") && rendered.contains("products:"),
        "the refusal must say the store holds data and name a table: {rendered}"
    );
    assert!(
        rendered.contains("currency.default") && rendered.contains("My Store"),
        "the refusal must say what would have been overwritten: {rendered}"
    );
    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn)
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "a refused init-db must leave the live currency untouched"
    );
    assert_eq!(
        kasirmu_core::Settings::get_store_name(&conn).unwrap(),
        None,
        "a refused init-db must not rename the store"
    );
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert!(sales > 0, "the demo data must still be there");
}

/// The occupied-table refusal names at most six tables and counts the
/// rest: a store holding data in eight of the tables `init-db` does not
/// own must be refused with the first six named (with their row counts)
/// and the remaining two summarised, not listed — and nothing may be
/// seeded or reset by the refused run.
#[test]
fn init_db_refusal_counts_occupied_tables_beyond_the_first_six() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES
             ('p1','COFFEE','Coffee',350,'IDR'),
             ('p2','TEA','Tea',300,'IDR');
         INSERT INTO categories (id, name, colour) VALUES ('cat-1','Drinks','#000000');
         INSERT INTO customers (id, name, email, phone, notes, loyalty_points,
                                total_spent_minor, currency, created_at, updated_at)
             VALUES ('cust-1','Sari','','','',0,0,'IDR',
                     '2026-12-22T11:00:00.000Z','2026-12-22T11:00:00.000Z');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-1','u1','completed',350,'cash','IDR',1,350,0,
                     '2026-12-22T11:00:00.000Z','2026-12-22T11:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                 line_position)
             VALUES ('l1','sale-1','COFFEE',1,350,350,'IDR',0);
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
             VALUES ('pay-1','sale-1','cash',350,'IDR','2026-12-22T11:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 2, '2026-12-22T11:00:00.000Z');
         INSERT INTO stock_movements (id, item_id, delta, reason, created_at)
             VALUES ('mov-1','p1',2,'opening','2026-12-22T11:00:00.000Z');",
    )
    .unwrap();
    kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();
    let occupied_before = init_db_occupied_tables(&conn).unwrap();
    assert_eq!(
        occupied_before.len(),
        8,
        "precondition: eight occupied tables, got {occupied_before:?}"
    );
    let roles_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM roles", [], |r| r.get(0))
        .unwrap();

    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };
    let err = run_init_db(&mut conn, &args)
        .expect_err("init-db must refuse a store holding data in eight tables");
    let rendered = format!("{err:#}");
    for shown in [
        "products: 2 row(s)",
        "categories: 1 row(s)",
        "customers: 1 row(s)",
        "sales: 1 row(s)",
        "sale_lines: 1 row(s)",
        "payments: 1 row(s)",
    ] {
        assert!(
            rendered.contains(shown),
            "the refusal must name {shown}: {rendered}"
        );
    }
    assert!(
        rendered.contains("and 2 more table(s)"),
        "the refusal must count the tables beyond the first six: {rendered}"
    );
    for hidden in ["inventory:", "stock_movements:"] {
        assert!(
            !rendered.contains(hidden),
            "the refusal must summarise, not list, {hidden}: {rendered}"
        );
    }
    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn)
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "a refused init-db must leave the live currency untouched"
    );
    assert_eq!(
        kasirmu_core::Settings::get_store_name(&conn).unwrap(),
        None,
        "a refused init-db must not rename the store"
    );
    assert_eq!(
        init_db_occupied_tables(&conn).unwrap(),
        occupied_before,
        "a refused init-db must leave every occupied table untouched"
    );
    let roles_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM roles", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        roles_after, roles_before,
        "a refused init-db must seed no roles"
    );
}

/// A migrated-only store (every business table empty) is exactly what
/// `init-db` is for; the data guard must let it through and seed it.
#[test]
fn init_db_still_seeds_a_migrated_only_store() {
    let mut conn = kasirmu_core::migrations::fresh_db();
    let before = init_db_occupied_tables(&conn).unwrap();
    assert!(
        before.is_empty(),
        "precondition: a migrated-only store holds no data"
    );
    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };
    run_init_db(&mut conn, &args).expect("a migrated-only store must still be seedable");
    assert_eq!(
        kasirmu_core::Settings::get_store_name(&conn)
            .unwrap()
            .as_deref(),
        Some("My Store")
    );
    let roles: i64 = conn
        .query_row("SELECT COUNT(*) FROM roles", [], |r| r.get(0))
        .unwrap();
    assert!(roles > 0, "the roles must be seeded");
}

/// CLI-INITDB-FOREIGN-FILE-01: `init-db` treated any file with a `settings`
/// table as already migrated, so an unrelated application's SQLite file with
/// a table of that name was skipped past migration and died on a raw
/// `no such column: updated_at` (or `no such column: value`) chain. It now
/// refuses a non-empty file that is not a kasir.mu store before touching it.
#[test]
fn init_db_refuses_a_foreign_settings_table_store() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-initdb-foreign");
    let path = dir.path().join("foreign.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
             INSERT INTO settings VALUES ('store.name', 'Other App');
             CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (7);",
        )
        .unwrap();
    }

    let mut conn = Connection::open(&path).unwrap();
    let args = InitDbArgs {
        preset: "simple-retail".into(),
    };
    let err = run_init_db(&mut conn, &args)
        .expect_err("init-db must refuse a foreign SQLite file with a settings table");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("not a kasir.mu store") && rendered.contains("missing core table(s)"),
        "the refusal must name the real problem: {rendered}"
    );
    assert!(
        !rendered.contains("no such column"),
        "the raw settings-column chain must not be what the operator sees: {rendered}"
    );
    assert!(
        rendered.contains("foreign.db"),
        "the refusal must name the file: {rendered}"
    );

    // The file is untouched: only the two foreign tables exist, no migrations
    // were applied, and the foreign row is intact.
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 2, "the refused init-db must create no table");
    let name: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Other App");
}

/// CLI-RESTORE-GHOST-DB-01: restore provisions the destination database, so
/// `open_db` used to create it before the candidate was validated. An invalid
/// `--input` (missing, corrupt or newer schema) must therefore refuse BEFORE
/// the destination or its sidecars come into existence.
#[test]
fn restore_with_an_invalid_candidate_creates_no_ghost_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-ghost");
    let missing = dir.path().join("no-such-backup.db");
    let destination = dir.path().join("ghost.db");
    assert!(
        !destination.exists(),
        "precondition: no destination database"
    );

    let command = Command::Restore {
        input: missing.to_string_lossy().into_owned(),
    };
    let err = match super::open_for_command(&command, destination.to_str().unwrap()) {
        Ok(_) => panic!("restore from a missing candidate must refuse"),
        Err(e) => e,
    };
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("not a readable file"),
        "the refusal must name the candidate problem: {rendered}"
    );
    assert!(
        !destination.exists(),
        "no destination database may be created for a rejected candidate"
    );
    for sidecar in ["ghost.db-wal", "ghost.db-shm"] {
        assert!(
            !dir.path().join(sidecar).exists(),
            "no {sidecar} may be created for a rejected candidate"
        );
    }
}

// ── CLI-EXPORT-CSV-UNKNOWN-KIND-01: an unknown export kind printed its own
//    refusal and then returned an Err the shell printed again (the same
//    sentence twice). The error must carry the valid kinds and print once.
#[test]
fn run_export_csv_unknown_kind_names_the_valid_kinds_once() {
    let conn = setup_in_memory_db();
    let err =
        super::run_export(&conn, "bogus-kind").expect_err("an unknown export kind must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("bogus-kind"),
        "names the typo: {rendered}"
    );
    assert!(
        rendered.contains("daily-summary") && rendered.contains("sales-by-hour"),
        "names the valid kinds: {rendered}"
    );
    assert_eq!(
        rendered.matches("unknown export kind").count(),
        1,
        "the sentence appears once, in the error: {rendered}"
    );
}

/// The today-only lane must classify an unknown kind exactly like the
/// windowed lane (`export_csv_unknown_kind_is_a_validation_error`): a typed
/// validation refusal (exit 4), not a runtime failure (exit 1) — a script
/// branching on the exit code must not see a different verdict for the same
/// typo depending on whether --from/--to were given.
#[test]
fn run_export_csv_unknown_kind_is_a_validation_error() {
    let conn = setup_in_memory_db();
    let err =
        super::run_export(&conn, "bogus-kind").expect_err("an unknown export kind must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "kind", .. }));
    assert_eq!(cli.exit_code(), 4);
}

// ── CLI-EXPORT-CSV-EMPTY-HEADER-01: an empty report wrote ZERO bytes to
//    stdout because csv::Writer only emits its header on the first record.
//    A consumer could not tell "no completed sales today" from a failed export.
#[test]
fn run_export_csv_emits_the_header_even_with_no_rows() {
    let conn = setup_in_memory_db();

    let daily = super::render_export_csv(&conn, "daily-summary").unwrap();
    assert_eq!(
        daily,
        "sale_id,total_minor,currency,line_count,status,created_at\n"
    );

    let hourly = super::render_export_csv(&conn, "sales-by-hour").unwrap();
    assert_eq!(hourly, "hour,currency,total_minor,sale_count\n");

    // The row-bearing report still carries exactly one header, not two.
    let sale_id = "sale-today";
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES ('{sale_id}', 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));"
    ))
    .unwrap();
    let with_row = super::render_export_csv(&conn, "daily-summary").unwrap();
    assert_eq!(
        with_row.lines().next().unwrap(),
        "sale_id,total_minor,currency,line_count,status,created_at"
    );
    assert!(with_row.contains(sale_id), "the row is present: {with_row}");
}

// ── CLI-EXPORT-CSV-FORMULA-01: the UI escapers neutralise OWASP CSV formula
//    injection; the Rust writer did not. A cell starting with = + - @ TAB or
//    CR is now prefixed with a single quote before CSV quoting.
#[test]
fn export_csv_neutralises_formula_cells() {
    assert_eq!(
        super::neutralize_csv_cell("=HYPERLINK(\"x\")"),
        "'=HYPERLINK(\"x\")"
    );
    assert_eq!(super::neutralize_csv_cell("+1"), "'+1");
    assert_eq!(super::neutralize_csv_cell("-2"), "'-2");
    assert_eq!(super::neutralize_csv_cell("@SUM(A1)"), "'@SUM(A1)");
    assert_eq!(super::neutralize_csv_cell("\tfoo"), "'\tfoo");
    assert_eq!(super::neutralize_csv_cell("\rfoo"), "'\rfoo");
    assert_eq!(super::neutralize_csv_cell("plain"), "plain");
    assert_eq!(super::neutralize_csv_cell(""), "");
    // Leading whitespace/control padding is trimmed by spreadsheets before
    // the formula check, so it must not smuggle a trigger past the prefix.
    assert_eq!(super::neutralize_csv_cell(" =2+5"), "' =2+5");
    assert_eq!(super::neutralize_csv_cell("\t=2+5"), "'\t=2+5");
    assert_eq!(super::neutralize_csv_cell("|calc"), "'|calc");
    assert_eq!(super::neutralize_csv_cell("%calc"), "'%calc");
    assert_eq!(super::neutralize_csv_cell(" plain"), " plain");
}

/// A sale whose id reaches the CSV with a leading `=` must be neutralised in
/// the rendered output — the whole path from row type through the writer.
#[test]
fn export_csv_neutralises_a_formula_sale_id_end_to_end() {
    let conn = setup_in_memory_db();
    let sale_id = "=HYPERLINK(\"http://evil.example\",\"click\")";
    conn.execute(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES (?1, 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        rusqlite::params![sale_id],
    )
    .unwrap();

    let csv = super::render_export_csv(&conn, "daily-summary").unwrap();
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    // `Reader` treats row 1 as headers by default, so the first record is the
    // daily-summary data row.
    let mut records = reader.records();
    let row = records.next().expect("a daily-summary data row").unwrap();
    let id_cell = &row[0];
    assert!(
        id_cell.starts_with("'=HYPERLINK"),
        "the formula cell must carry the neutralising prefix, got: {id_cell}"
    );
    assert!(
        !id_cell.starts_with("=HYPERLINK"),
        "the raw formula must not lead the cell: {id_cell}"
    );
}

/// The windowed reports with rows in the window: only empty windows and
/// today-only rows were pinned, so the populated `sales-by-hour` cells and
/// the between-window daily row had no exact-shape pin. A pending sale in
/// the same window must not enter either report.
#[test]
fn export_csv_windowed_reports_render_populated_rows() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES ('sale-fixed', 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                 '2026-01-01T12:00:00.000Z', '2026-01-01T12:00:00.000Z'),
                ('sale-pending', 'u1', 'pending', 9999, 'cash', 'USD', 1, 9999, 0,
                 '2026-01-01T12:30:00.000Z', '2026-01-01T12:30:00.000Z');",
    )
    .unwrap();

    let (daily, rows) =
        super::render_export_csv_between(&conn, "daily-summary", "2026-01-01", "2026-01-01")
            .unwrap();
    assert_eq!(rows, 1, "only the completed sale is reported: {daily}");
    assert_eq!(
        daily,
        "sale_id,total_minor,currency,line_count,status,created_at\n\
         sale-fixed,1150,USD,1,completed,2026-01-01T12:00:00.000Z\n"
    );

    let (hourly, rows) =
        super::render_export_csv_between(&conn, "sales-by-hour", "2026-01-01", "2026-01-01")
            .unwrap();
    assert_eq!(rows, 1, "one hour bucket is reported: {hourly}");
    assert_eq!(
        hourly, "hour,currency,total_minor,sale_count\n12,USD,1150,1\n",
        "the pending sale must not inflate the hour bucket"
    );
}

/// `export-csv --output` refusals: a blank output is the same typed
/// validation as backup's, an output path that is an existing directory
/// fails naming the report write (never a silent success with no file),
/// and a parent that is a file refuses at the directory step.
#[test]
fn export_csv_output_refusals_name_the_write_step() {
    let conn = setup_in_memory_db();
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-export-output-refusals");

    let blank = super::run_export_window(&conn, "daily-summary", None, None, Some("   "))
        .expect_err("a blank output path must be refused");
    let cli = blank.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert_eq!(cli.exit_code(), 4);

    let as_dir = dir.path().join("report-dir");
    std::fs::create_dir(&as_dir).unwrap();
    let err = super::run_export_window(
        &conn,
        "daily-summary",
        None,
        None,
        Some(as_dir.to_str().unwrap()),
    )
    .expect_err("writing over a directory must be refused");
    // CLI-BACKUP-OUTPUT-BLANK-NAME-01: a directory output is now refused
    // up front as typed validation, before any write is attempted.
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::Validation {
            field: "output",
            ..
        }
    ));
    assert_eq!(cli.exit_code(), 4);
    assert!(as_dir.is_dir(), "the directory is left in place");

    // A read-only existing file still reaches the write step, and that
    // refusal names the step and the path.
    let readonly = dir.path().join("daily.csv");
    std::fs::write(&readonly, b"old report").unwrap();
    let mut perms = std::fs::metadata(&readonly).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&readonly, perms).unwrap();
    let err = super::run_export_window(
        &conn,
        "daily-summary",
        None,
        None,
        Some(readonly.to_str().unwrap()),
    )
    .expect_err("writing over a read-only file must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("writing the report to"),
        "the refusal must name the write step: {rendered}"
    );
    assert_eq!(
        std::fs::read(&readonly).unwrap(),
        b"old report",
        "the read-only report is untouched"
    );

    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let nested = blocker.join("daily.csv");
    let err = super::run_export_window(
        &conn,
        "daily-summary",
        Some("2026-01-01"),
        Some("2026-01-01"),
        Some(nested.to_str().unwrap()),
    )
    .expect_err("a parent that is a file must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("creating output directory"),
        "the refusal must name the directory step: {rendered}"
    );
}

// ── CLI-PRODUCT-CREATE-CATEGORY-BARCODE-01
#[test]
fn run_product_create_stores_the_given_category_and_barcode() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    store
        .create_category("cat-1", "Drinks", "#06b6d4", "")
        .unwrap();

    run_product_create(
        &store,
        "SKU-CB",
        "Coffee",
        1500,
        "USD",
        Some("cat-1"),
        Some("BAR-CB"),
        None,
    )
    .expect("product create with category and barcode must succeed");

    let p = store
        .get_product("SKU-CB")
        .unwrap()
        .expect("product exists");
    assert_eq!(p.product.category_id.as_deref(), Some("cat-1"));
    assert_eq!(
        p.product.barcode.as_ref().map(|b| b.as_str()),
        Some("BAR-CB")
    );

    // An empty flag value means "leave unset", the same spelling update uses.
    run_product_create(
        &store,
        "SKU-CE",
        "Tea",
        500,
        "USD",
        Some(""),
        Some(""),
        None,
    )
    .expect("empty optional flags must not be rejected");
    let p = store
        .get_product("SKU-CE")
        .unwrap()
        .expect("product exists");
    assert!(p.product.category_id.is_none());
    assert!(p.product.barcode.is_none());
}

// ── CLI-PRODUCT-TYPE-01: the CLI had no way to set products.product_type
//    (`create` always wrote the core default `retail`, `update` passed
//    `None`), so a restaurant menu item or service created through the CLI
//    was always a stock-tracking retail product.

// ── Product command arms the black-box suite exercises only in a
//    subprocess (invisible to per-crate coverage) or not at all: the
//    unparseable-default-currency fallback, update refusals, an explicit
//    category move, the bundle-held delete refusal, and text rendering of
//    stocked vs stockless rows. Each pin asserts the observable state, not
//    just that the call returned.

/// A stored `currency.default` that does not parse (legacy row, hand-edited
/// settings) must not price the new product in that garbage code nor refuse
/// the create: the documented fallback is USD. A lowercase, padded but valid
/// code normalises to the canonical code instead of falling back.
#[test]
fn product_create_without_currency_falls_back_when_the_default_is_unparseable() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    // Seed the unparseable row directly: the typed setter now refuses
    // malformed codes, so only a legacy/hand-edited row can hold one.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.default', 'NOPE') \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    let store = make_store(&conn);

    let cli = Cli::try_parse_from(["kasir", "product", "create", "SKU-BADDEF", "Kopi", "15000"])
        .expect("product create parses without --currency");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-BADDEF").unwrap().unwrap();
    assert_eq!(p.product.price.minor_units, 15000);
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "USD",
        "an unparseable stored default must fall back to USD, not be stored verbatim"
    );

    // Seed the padded lowercase row directly, as a legacy writer
    // could: the typed setter now canonicalises on write, which
    // would bypass the stored-value normalisation under test.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.default', ' idr ') \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    let cli = Cli::try_parse_from(["kasir", "product", "create", "SKU-LOWDEF", "Teh", "8000"])
        .expect("product create parses without --currency");
    let args = match cli.command {
        Some(Command::Product(args)) => args,
        other => panic!("expected product args, got {other:?}"),
    };
    run_product(&conn, args).unwrap();

    let p = store.get_product("SKU-LOWDEF").unwrap().unwrap();
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "IDR",
        "a padded lowercase stored default must normalise, not fall back to USD"
    );
}

/// An explicit but invalid `--currency` (or `--product-type`) on update is a
/// validation refusal that writes nothing — it must not silently keep the
/// old unit or reset the type while applying the name/price edit.
#[test]
fn product_update_refuses_invalid_currency_and_type_without_writing() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(
        &store,
        "SKU-UC",
        "Widget",
        1000,
        "IDR",
        None,
        None,
        Some("restaurant"),
    )
    .unwrap();

    let err = run_product_update(
        &store,
        "SKU-UC",
        "Changed",
        2000,
        Some("NOPE"),
        None,
        None,
        None,
    )
    .expect_err("an invalid update currency must be refused");
    assert!(
        format!("{err:#}").contains("invalid currency code: NOPE"),
        "the refusal must name the bad code: {err:#}"
    );

    let err = run_product_update(
        &store,
        "SKU-UC",
        "Changed",
        2000,
        None,
        None,
        None,
        Some("wizard"),
    )
    .expect_err("an unknown update product type must be refused");
    assert!(
        format!("{err:#}").contains("retail, restaurant, service"),
        "the refusal must name the accepted types: {err:#}"
    );

    let p = store.get_product("SKU-UC").unwrap().unwrap();
    assert_eq!(p.product.name, "Widget", "a refused update writes nothing");
    assert_eq!(p.product.price.minor_units, 1000);
    assert_eq!(
        std::str::from_utf8(&p.product.price.currency.0).unwrap(),
        "IDR"
    );
}

/// Naming a category on update moves the product there (the omitted-flag
/// preservation and explicit-empty clearing arms are pinned elsewhere); the
/// barcode the operator did not mention rides along unchanged.
#[test]
fn product_update_moves_the_product_to_an_explicitly_named_category() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    store
        .create_category("cat-1", "Drinks", "#fff", "")
        .unwrap();
    store.create_category("cat-2", "Food", "#000", "").unwrap();
    run_product_create(
        &store,
        "SKU-MOVE",
        "Kopi",
        15000,
        "IDR",
        Some("cat-1"),
        Some("BAR-MOVE"),
        None,
    )
    .unwrap();

    run_product_update(
        &store,
        "SKU-MOVE",
        "Kopi",
        15000,
        None,
        Some("cat-2"),
        None,
        None,
    )
    .unwrap();

    let p = store.get_product("SKU-MOVE").unwrap().unwrap();
    assert_eq!(
        p.product.category_id.as_deref(),
        Some("cat-2"),
        "an explicit --category-id must move the product"
    );
    assert_eq!(
        p.product.barcode.as_ref().map(|b| b.as_str()),
        Some("BAR-MOVE"),
        "the unmentioned barcode must be preserved across the move"
    );
}

/// Deleting a product held by a bundle is a named validation refusal, not
/// the not-found arm and not a raw foreign-key fault; the product survives.
#[test]
fn product_delete_refuses_a_bundle_component_and_names_the_bundle() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(&store, "COMP-1", "Component", 500, "USD", None, None, None).unwrap();
    run_product_create(&store, "B-GIFT", "Gift Box", 0, "USD", None, None, None).unwrap();
    let bundle = kasirmu_core::ProductBundle {
        id: "bundle-gift".into(),
        bundle_sku: "B-GIFT".into(),
        name: "Gift Box".into(),
        description: String::default(),
        bundle_price_minor: Some(500),
        currency: "USD".into(),
        active: true,
        created_at: "2026-12-27T00:00:00.000Z".into(),
        updated_at: "2026-12-27T00:00:00.000Z".into(),
    };
    let item = kasirmu_core::BundleItem {
        id: "bundle-item-1".into(),
        bundle_id: bundle.id.clone(),
        sku: "COMP-1".into(),
        qty: 1,
        unit_price_minor: None,
    };
    store.create_bundle(&bundle, &[item]).unwrap();

    let err = run_product_delete(&store, "COMP-1")
        .expect_err("deleting a bundle component must be refused");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("B-GIFT") && msg.contains("bundle"),
        "the refusal must name the bundle holding the product: {msg}"
    );
    assert!(
        !msg.to_ascii_lowercase().contains("not found"),
        "a bundle-held product exists; this is not the not-found arm: {msg}"
    );
    assert!(
        store.get_product("COMP-1").unwrap().is_some(),
        "a refused delete must leave the product in place"
    );
}

/// Text-mode list/get render both stock shapes: a stocked retail row (a
/// numeric quantity) and a stockless service row (no inventory). Rendering
/// is read-only — the rows and their stock are unchanged afterwards, and a
/// page cut short by `--limit` still succeeds.
#[test]
fn product_list_and_get_render_stocked_and_stockless_rows() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(
        &store,
        "SKU-STOCKED",
        "Widget",
        1000,
        "USD",
        None,
        None,
        None,
    )
    .unwrap();
    run_product_create(
        &store,
        "SKU-SERVICE",
        "Haircut",
        5000,
        "USD",
        None,
        None,
        Some("service"),
    )
    .unwrap();

    let stocked = store.get_product("SKU-STOCKED").unwrap().unwrap();
    assert_eq!(stocked.stock_qty, Some(0), "retail rows carry a quantity");
    let service = store.get_product("SKU-SERVICE").unwrap().unwrap();
    assert_eq!(service.stock_qty, None, "service rows carry no inventory");

    run_product_list(&store, None, None).expect("text list of both rows renders");
    run_product_list(&store, Some(1), None).expect("a truncated text page renders");
    run_product_get(&store, "SKU-SERVICE").expect("text get of a stockless row renders");
    run_product_get(&store, "SKU-STOCKED").expect("text get of a stocked row renders");

    assert_eq!(
        store.list_products().unwrap().len(),
        2,
        "rendering must not mutate the catalog"
    );
}

// ── Mutation pins (product.rs): dispatch arms and error variants ─────
// Manual mutation of `commands/product.rs` found the create/update arms
// well pinned but the get/delete/list dispatch, the validation `field`
// names, the empty product-type spelling, and the create-conflict
// mapping unasserted. Each pin below kills a surviving mutant by
// asserting the observable state or the exact error variant/field.

/// The dispatcher must hand each arm the operator's own SKU and page
/// bounds: `get`/`delete` with an empty SKU, or `list` with limit and
/// offset swapped (limit 0 is a validation refusal), all survived.
#[test]
fn product_dispatch_get_delete_and_list_use_the_named_sku_and_bounds() {
    use crate::cli::{Cli, Command};

    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(&store, "SKU-DISP", "Widget", 1000, "USD", None, None, None).unwrap();
    run_product_create(&store, "SKU-KEEP", "Gadget", 2000, "USD", None, None, None).unwrap();

    let dispatch = |argv: &[&str]| {
        let cli = Cli::try_parse_from(argv).expect("product argv parses");
        match cli.command {
            Some(Command::Product(args)) => run_product(&conn, args),
            other => panic!("expected product args, got {other:?}"),
        }
    };

    dispatch(&["kasir", "product", "get", "SKU-DISP"]).expect("get finds the named SKU");
    dispatch(&["kasir", "product", "list", "--limit", "1", "--offset", "0"])
        .expect("list honours limit/offset in that order");
    dispatch(&["kasir", "product", "delete", "SKU-DISP"]).expect("delete removes the named SKU");

    assert!(
        store.get_product("SKU-DISP").unwrap().is_none(),
        "the named SKU is gone"
    );
    let kept = store.get_product("SKU-KEEP").unwrap().unwrap();
    assert_eq!(kept.product.name, "Gadget", "no other row was deleted");
    assert_eq!(kept.product.price.minor_units, 2000);
}

/// A refused create names the exact field a JSON consumer branches on
/// (`currency` / `product_type`, exit 4) and writes no row; renaming
/// either field survived mutation.
#[test]
fn product_create_refusals_name_the_field_and_write_nothing() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    let err = run_product_create(
        &store,
        "SKU-BADCUR",
        "Widget",
        1000,
        "NOPE",
        None,
        None,
        None,
    )
    .expect_err("an invalid create currency must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(
        matches!(
            cli,
            CliError::Validation {
                field: "currency",
                ..
            }
        ),
        "the refusal must name the currency field, got {cli:?}"
    );
    assert_eq!(cli.exit_code(), 4);
    assert!(store.get_product("SKU-BADCUR").unwrap().is_none());

    let err = run_product_create(
        &store,
        "SKU-BADTYPE",
        "Widget",
        1000,
        "USD",
        None,
        None,
        Some("bogus"),
    )
    .expect_err("an unknown create product type must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(
        matches!(
            cli,
            CliError::Validation {
                field: "product_type",
                ..
            }
        ),
        "the refusal must name the product_type field, got {cli:?}"
    );
    assert_eq!(cli.exit_code(), 4);
    assert!(store.get_product("SKU-BADTYPE").unwrap().is_none());
}

/// An empty `--product-type` is the clear/no-value spelling: create
/// falls back to the retail default and update leaves the stored type
/// alone, instead of refusing the empty string as an unknown type.
#[test]
fn product_create_and_update_treat_empty_product_type_as_omitted() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_product_create(
        &store,
        "SKU-EMPTYTYPE",
        "Widget",
        1000,
        "USD",
        None,
        None,
        Some(""),
    )
    .expect("an empty product type on create means omitted");
    let p = store.get_product("SKU-EMPTYTYPE").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Retail);
    assert_eq!(p.stock_qty, Some(0), "retail rows carry a quantity");

    run_product_create(
        &store,
        "SKU-MENU",
        "Nasi Goreng",
        25000,
        "IDR",
        None,
        None,
        Some("restaurant"),
    )
    .unwrap();
    run_product_update(
        &store,
        "SKU-MENU",
        "Nasi Goreng Spesial",
        27000,
        None,
        None,
        None,
        Some(""),
    )
    .expect("an empty product type on update means omitted");
    let p = store.get_product("SKU-MENU").unwrap().unwrap();
    assert_eq!(p.product.name, "Nasi Goreng Spesial");
    assert_eq!(p.product.price.minor_units, 27000);
    assert_eq!(
        p.product.product_type,
        ProductType::Restaurant,
        "an empty --product-type must not reset the stored type"
    );
}

/// A duplicate SKU or barcode on create is a conflict (exit 5), never
/// a not-found, and the original row is untouched; remapping every
/// create error to not-found survived mutation.
#[test]
fn product_create_duplicate_is_a_conflict_not_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(
        &store,
        "SKU-DUP",
        "Widget",
        1000,
        "USD",
        None,
        Some("BC-DUP"),
        None,
    )
    .unwrap();

    let err = run_product_create(&store, "SKU-DUP", "Impostor", 9999, "USD", None, None, None)
        .expect_err("a duplicate SKU must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(
        matches!(cli, CliError::Conflict { .. }),
        "a duplicate SKU is a conflict, got {cli:?}"
    );
    assert_eq!(cli.exit_code(), 5);

    let err = run_product_create(
        &store,
        "SKU-OTHER",
        "Gadget",
        2000,
        "USD",
        None,
        Some("BC-DUP"),
        None,
    )
    .expect_err("a duplicate barcode must be refused");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    assert!(
        matches!(cli, CliError::Conflict { .. }),
        "a duplicate barcode is a conflict, got {cli:?}"
    );
    assert_eq!(cli.exit_code(), 5);
    assert!(store.get_product("SKU-OTHER").unwrap().is_none());

    let p = store.get_product("SKU-DUP").unwrap().unwrap();
    assert_eq!(p.product.name, "Widget", "the original row is untouched");
    assert_eq!(p.product.price.minor_units, 1000);
    assert_eq!(
        p.product.barcode.as_ref().map(|b| b.as_str()),
        Some("BC-DUP")
    );
}

/// Deleting or updating (currency omitted) a missing SKU reports the
/// typed not-found naming entity and SKU at exit 3.
#[test]
fn product_delete_and_update_missing_sku_report_typed_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    let err = run_product_delete(&store, "NOPE").expect_err("deleting a missing SKU must fail");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    match &cli {
        CliError::NotFound { entity, id } => {
            assert_eq!(*entity, "product");
            assert_eq!(id, "NOPE");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(cli.exit_code(), 3);

    let err = run_product_update(&store, "NOPE", "X", 100, None, None, None, None)
        .expect_err("updating a missing SKU must fail");
    let cli = err.downcast::<CliError>().expect("typed CliError");
    match &cli {
        CliError::NotFound { entity, id } => {
            assert_eq!(*entity, "product");
            assert_eq!(id, "NOPE");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(cli.exit_code(), 3);
}
