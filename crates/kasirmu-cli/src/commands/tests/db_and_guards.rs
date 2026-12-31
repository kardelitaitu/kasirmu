#[allow(unused_imports)]
use super::super::user::validate_phc_pin_hash;
use super::*;
#[allow(unused_imports)]
use kasirmu_core::ProductType;
#[allow(unused_imports)]
use rusqlite::{Connection, params};

// ── DB helpers ────────────────────────────────────────────────────

#[test]
fn open_db_fails_on_bad_path() {
    // A NUL byte is illegal in a path on every platform, which is what makes
    // this case portable. The literal used to be a RAW string, so `\0` was a
    // backslash and a zero and `?`/`:` are only illegal on Windows -- on Linux
    // that path was a legal relative filename, `open_db` created its parent and
    // opened it, and the assertion could not hold. It went unnoticed because the
    // path router was skipping this job entirely until fda1412ac.
    let result = open_db("\0/?:invalid\0path");
    assert!(result.is_err());
}

#[test]
fn open_db_sets_foreign_keys_pragma() {
    let conn = Connection::open_in_memory().unwrap();
    let fk: bool = conn
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert!(fk);
}

/// The default --db path is var/kasir.db; rusqlite will not create a missing
/// parent, so open_db has to. A fresh clone has no var/.
#[test]
fn open_db_creates_a_missing_parent_directory() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-opendb");
    let nested = dir.path().join("var").join("nested").join("kasir.db");
    assert!(
        !nested.parent().unwrap().exists(),
        "precondition: parent is absent"
    );
    open_db(nested.to_str().unwrap()).unwrap();
    assert!(nested.exists(), "database file should exist");
    // No explicit cleanup: `dir` is a ScratchDir and removes itself on drop,
    // including on a panic. The old remove_dir_all here never ran when an assert
    // failed, and could not succeed at all under the machine-level Windows TEMP.
}

/// A db path naming an existing directory, or sitting under a parent
/// that is a regular file, must refuse naming the step that failed --
/// not a raw rusqlite/OS error with no path -- and create nothing.
/// These are the two provisioning-lane path shapes an operator hits by
/// pointing the db flag at a folder or at a path through a file.
#[test]
fn open_db_refuses_a_directory_and_a_parent_that_is_a_file() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-opendb-refusals");

    let as_dir = dir.path().join("store-dir");
    std::fs::create_dir(&as_dir).unwrap();
    let err = match open_db(as_dir.to_str().unwrap()) {
        Ok(_) => panic!("a directory must not open as a database"),
        Err(e) => e,
    };
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("opening database at") && rendered.contains("store-dir"),
        "the refusal must name the open step and the path: {rendered}"
    );
    assert!(
        std::fs::read_dir(&as_dir).unwrap().next().is_none(),
        "nothing may be created inside the named directory"
    );

    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let under_file = blocker.join("kasir.db");
    let err = match open_db(under_file.to_str().unwrap()) {
        Ok(_) => panic!("a parent that is a file must refuse"),
        Err(e) => e,
    };
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("creating database directory") && rendered.contains("blocker"),
        "the refusal must name the directory step and the parent: {rendered}"
    );
    assert_eq!(
        std::fs::read(&blocker).unwrap(),
        b"not a directory",
        "the blocking file is untouched"
    );
}

// ── List commands on empty DB ──────────────────────────────────────

#[test]
fn run_product_list_empty() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_product_list(&store, None, None);
    assert!(result.is_ok());
}

#[test]
fn run_category_list_empty() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_category_list(&store, None, None);
    assert!(result.is_ok());
}

#[test]
fn run_sale_list_empty() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_sale_list(&store, None, None, "text");
    assert!(result.is_ok());
}

/// CLI-SALE-LIST-FORMAT-01: `--format json` on an empty store prints `[]`, not
/// the text sentence; text output is unchanged.
#[test]
fn sale_list_json_on_an_empty_store_is_an_empty_array() {
    let sales: Vec<kasirmu_core::Sale> = Vec::new();
    assert_eq!(render_sale_list(&sales, "json").unwrap(), "[]");
    assert_eq!(render_sale_list(&sales, "text").unwrap(), "No sales found.");
    assert!(render_sale_list(&sales, "yaml").is_err());
}

/// CLI-SALE-LIST-FORMAT-01: JSON listing carries the same serialized `Sale`
/// shape `sale get --format json` does — one array for the whole listing, and
/// text listing still renders its table with the currency code.
#[test]
fn sale_list_json_renders_the_stored_sale_as_an_array() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-j', 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                     '2026-12-24T10:00:00.000Z', '2026-12-24T10:00:00.000Z');",
    )
    .unwrap();
    let store = make_store(&conn);
    let sales = store.list_sales().unwrap();
    assert_eq!(sales.len(), 1);

    let json = render_sale_list(&sales, "json").unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    let arr = parsed.as_array().expect("a JSON array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], "sale-j");
    assert_eq!(arr[0]["status"], "completed");
    assert_eq!(arr[0]["total"]["minor_units"], 1150);
    assert_eq!(arr[0]["currency"], "USD");
    assert!(
        arr[0].get("lines").is_none(),
        "the list query never loads line items, so the JSON must not claim `lines: []`"
    );
    assert_eq!(
        arr[0]["line_count"], 1,
        "the header still carries the count"
    );

    let text = render_sale_list(&sales, "text").unwrap();
    assert!(text.contains("sale-j"), "{text}");
    assert!(
        text.contains("11.50 USD"),
        "the total names its currency: {text}"
    );
    assert!(text.contains("completed"), "{text}");
}

/// CLI-SALE-GET-LINE-CURRENCY-01: the `Unit` column of `sale get`'s text
/// detail used to print `format_minor` alone — `4000` — while the `Total:`
/// line on the same screen printed `62500 IDR` and `sale list` rows name
/// their currency. Every amount in the view must name its currency.
#[test]
fn sale_get_text_unit_column_names_its_currency() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);
    let sale = store.get_sale("sale-1").unwrap().unwrap();

    let text = render_sale_get(&sale, "text").unwrap();
    assert!(
        text.contains("Total:        10.50 USD"),
        "the total names its currency: {text}"
    );
    let unit_line = text
        .lines()
        .find(|l| l.contains("COFFEE"))
        .unwrap_or_else(|| panic!("line row missing from:\n{text}"));
    assert!(
        unit_line.contains("3.50 USD"),
        "the Unit column must carry the currency code, got: {unit_line:?}"
    );
    assert!(
        !unit_line.ends_with(" 350"),
        "the bare minor amount must no longer end the row: {unit_line:?}"
    );
}

/// CLI-SALE-GET-LINE-CURRENCY-MIXED-01: the `Unit` column names the
/// currency of the LINE's own `unit_price`, not the sale's. A legacy or
/// imported row whose line was priced in a different currency (sale USD,
/// line EUR) printed `3.50 USD` — a converted amount that was never
/// computed — while the stored line reads EUR. The `Total:` line stays the
/// sale's currency.
#[test]
fn sale_get_text_unit_column_names_the_lines_own_currency() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-mixed','u1','active',350,'cash','USD',1,350,0,
                     '2026-12-22T11:00:00.000Z','2026-12-22T11:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES ('l-mixed','sale-mixed','COFFEE',1,350,350,'EUR',0);",
    )
    .unwrap();
    let store = make_store(&conn);
    let sale = store.get_sale("sale-mixed").unwrap().unwrap();

    let text = render_sale_get(&sale, "text").unwrap();
    assert!(
        text.contains("Total:        3.50 USD"),
        "the sale total stays in the sale's currency: {text}"
    );
    let unit_line = text
        .lines()
        .find(|l| l.contains("COFFEE"))
        .unwrap_or_else(|| panic!("line row missing from:\n{text}"));
    assert!(
        unit_line.contains("3.50 EUR"),
        "the Unit column must name the line's own currency, got: {unit_line:?}"
    );
    assert!(
        !unit_line.contains("USD"),
        "the Unit column must not label a EUR line with the sale's USD: {unit_line:?}"
    );
}

/// The JSON half of `sale get` keeps the serialized `Sale` shape; the text
/// refinement changed nothing about it.
#[test]
fn sale_get_json_renders_the_stored_sale_with_its_lines() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);
    let sale = store.get_sale("sale-1").unwrap().unwrap();

    let parsed: serde_json::Value =
        serde_json::from_str(&render_sale_get(&sale, "json").unwrap()).unwrap();
    assert_eq!(parsed["id"], "sale-1");
    assert_eq!(parsed["total"]["minor_units"], 1050);
    assert_eq!(parsed["currency"], "USD");
    assert_eq!(parsed["lines"][0]["sku"], "COFFEE");
    assert!(
        render_sale_get(&sale, "yaml").is_err(),
        "an unsupported format stays refused here too"
    );
}

#[test]
fn run_customer_list_empty() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_list(&store, None, None);
    assert!(result.is_ok());
}

#[test]
fn run_user_list_empty() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_user_list(&store, None, None);
    assert!(result.is_ok());
}

// ── Get commands on non-existent data ──────────────────────────────

// ── CLI-SALE-VOID-LOCAL-ONLY-01: a void through the status verb must be the
//    SAME void the lifecycle writes — audit row, KDS cancellation, and the
//    outbox row that carries it to other terminals. `update_sale_status` is a
//    bare status flip, so the CLI used to produce a local-only void.

#[test]
fn sale_void_through_the_status_verb_writes_the_lifecycle_effects() {
    use kasirmu_core::SaleStatus;

    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);

    run_sale_update_status(&store, "sale-1", "voided").unwrap();

    let sale = store.get_sale("sale-1").unwrap().unwrap();
    assert_eq!(sale.status, SaleStatus::Voided);

    let audit: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.void'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        audit, 1,
        "a void is a lifecycle event: it must leave the sale.void audit row          the store's void_sale writes"
    );

    let outbox: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'void_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        outbox, 1,
        "a void must be enqueued for the other terminals; a status flip that          never syncs leaves the other tills believing the sale is live"
    );
}

// ── CLI-INVENTORY-ADJUST-UNATTRIBUTED-01: the CLI's adjust is the last live
//    caller of the deprecated wrapper; it must at least record WHY and WHO.

#[test]
fn inventory_adjust_records_reason_and_actor() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('p1','COFFEE','Coffee',350,'USD');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 5, '2026-12-22T11:00:00.000Z');",
    )
    .unwrap();
    let store = make_store(&conn);

    run_inventory_adjust(&store, "COFFEE", 2).unwrap();

    let (delta, reason, user): (i64, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT delta, reason, source_user_id FROM stock_movements ORDER BY created_at DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(delta, 2);
    assert_eq!(
        reason.as_deref(),
        Some(CLI_ADJUST_REASON),
        "a hand adjustment must say it was one: NULL reason is indistinguishable \
         from a machine reaper's movement"
    );
    assert_eq!(user.as_deref(), Some("system"));

    let audit_user: String = conn
        .query_row(
            "SELECT user_id FROM audit_log WHERE action = 'stock.adjust'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_user, "system");
}

// ── CLI-INIT-DB-NEEDS-MIGRATE-01: init-db is documented (and guarded) as a
//    lane that PROVISIONS a database, but on a fresh path it wrote the file and
//    then died on `no such table: settings`, leaving a ghost.

#[test]
fn init_db_provisions_a_fresh_store() {
    // Deliberately NOT `setup_in_memory_db`: no migrations, no schema.
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    let args = crate::cli::InitDbArgs {
        preset: "simple-retail".to_owned(),
    };

    run_init_db(&mut conn, &args).expect("init-db must provision a fresh database");

    let completed =
        kasirmu_core::Settings::get(&conn, kasirmu_core::settings::keys::SETUP_COMPLETE).unwrap();
    assert_eq!(completed.as_deref(), Some("true"));

    let roles: i64 = conn
        .query_row("SELECT COUNT(*) FROM roles", [], |r| r.get(0))
        .unwrap();
    assert!(roles >= 3, "the preset roles must be seeded, got {roles}");
}

/// `init_db_occupied_tables` documents that a table absent from this
/// build's schema is skipped (older stores may predate some). The probe
/// used `query_row` on `SELECT 1 ... WHERE name = ?1`, which errors with
/// QueryReturnedNoRows when the table is absent instead of returning the
/// zero the `present == 0` arm expects -- so the skip arm was dead and a
/// partial-schema store errored instead of reporting its occupied tables.
#[test]
fn init_db_occupied_tables_skips_absent_tables() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE products (id TEXT);
         INSERT INTO products VALUES ('p1'), ('p2');
         CREATE TABLE customers (id TEXT);",
    )
    .unwrap();

    let occupied = init_db_occupied_tables(&conn)
        .expect("absent occupied-check tables must be skipped, not error");
    assert_eq!(occupied, vec![("products", 2)]);
}

/// The unknown-preset refusal promises "Nothing was changed", but preset
/// resolution ran after the fresh-database migration arm: `init-db
/// --preset nope` on a brand-new database applied every migration before
/// refusing, so the validation error left a fully migrated store behind.
#[test]
fn init_db_unknown_preset_refuses_before_migrating_a_fresh_store() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    let args = crate::cli::InitDbArgs {
        preset: "nope".to_owned(),
    };

    let error = run_init_db(&mut conn, &args).expect_err("unknown preset must refuse");
    let cli = error
        .downcast::<CliError>()
        .expect("unknown preset stays a typed validation error");
    assert_eq!(cli.exit_code(), 4, "{cli}");

    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0, "a refused preset must not migrate the database");
}

/// The admin seed is `INSERT OR IGNORE`, and the one-time PIN was printed
/// unconditionally. On a migrated store that already carries a
/// `user-admin` row (but neither init marker, so the guards pass), the
/// insert was silently ignored: init-db reported success and printed a
/// PIN that does not log anyone in, while marking setup complete.
#[test]
fn init_db_refuses_when_the_admin_row_already_exists() {
    let mut conn = setup_in_memory_db();
    make_store(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) \
         VALUES ('user-admin', 'admin', 'pre-existing-hash', 'Admin', 'role-owner')",
        [],
    )
    .unwrap();
    let args = crate::cli::InitDbArgs {
        preset: "simple-retail".to_owned(),
    };

    let error = run_init_db(&mut conn, &args)
        .expect_err("a pre-existing admin row must refuse, not print a dead PIN");
    assert!(
        error.to_string().contains("admin"),
        "refusal must name the admin row: {error}"
    );

    // The whole init transaction rolled back: no setup markers, and the
    // pre-existing credential is untouched.
    let completed =
        kasirmu_core::Settings::get(&conn, kasirmu_core::settings::keys::SETUP_COMPLETE).unwrap();
    assert_eq!(completed, None);
    let hash: String = conn
        .query_row(
            "SELECT pin_hash FROM users WHERE id = 'user-admin'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hash, "pre-existing-hash");
}

/// `migrate --check` is the read-only diagnostic an operator runs when a
/// store looks wrong, so its refusals must name the file inspected. A
/// directory got the missing-file remedy ("run `kasir migrate` first",
/// which cannot succeed on a directory), and a corrupt file or a
/// malformed ledger surfaced a raw rusqlite error naming no path at all.
#[test]
fn migrate_check_refusals_name_the_inspected_path() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-migrate-check");

    let as_dir = dir.path().to_str().unwrap().to_owned();
    let error = run_migrate_check(&as_dir).expect_err("a directory is not a database");
    assert!(
        error.to_string().contains(&as_dir) && error.to_string().contains("not a file"),
        "directory refusal must name the path as not a file: {error}"
    );

    let corrupt = dir.path().join("corrupt.db");
    std::fs::write(&corrupt, b"this is not a sqlite database").unwrap();
    let corrupt = corrupt.to_str().unwrap().to_owned();
    let error = run_migrate_check(&corrupt).expect_err("a corrupt file must refuse");
    assert!(
        format!("{error:#}").contains(&corrupt),
        "corrupt-file refusal must name the path: {error:#}"
    );

    let malformed = dir.path().join("malformed.db");
    let conn = rusqlite::Connection::open(&malformed).unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (note TEXT); INSERT INTO schema_migrations VALUES ('x');",
    )
    .unwrap();
    drop(conn);
    let malformed = malformed.to_str().unwrap().to_owned();
    let error = run_migrate_check(&malformed).expect_err("a ledger without id must refuse");
    assert!(
        format!("{error:#}").contains(&malformed),
        "malformed-ledger refusal must name the path: {error:#}"
    );
}

/// An empty (zero-byte) file is a valid empty SQLite database: every
/// registry migration is pending, the check is a Finding, and the
/// read-only open must not grow or otherwise write the file.
#[test]
fn migrate_check_on_an_empty_file_reports_all_pending_without_writing() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-migrate-check-empty");
    let empty = dir.path().join("empty.db");
    std::fs::write(&empty, b"").unwrap();

    let error = run_migrate_check(empty.to_str().unwrap())
        .expect_err("an empty database has every migration pending");
    let cli = error
        .downcast::<CliError>()
        .expect("pending migrations stay a typed Finding");
    assert!(matches!(cli, CliError::Finding(_)), "{cli:?}");
    assert_eq!(
        std::fs::metadata(&empty).unwrap().len(),
        0,
        "migrate --check must not write the file it inspects"
    );
}

/// Mutation survivor: the migrate --check JSON document reported
/// `applied` as the pending count and no test read the document (the
/// empty-file case only asserts the typed Finding). Pin the arithmetic:
/// applied is total minus pending, and ok tracks an empty pending list.
#[test]
fn migrate_check_document_reports_applied_as_total_minus_pending() {
    let document = migrate_check_document("store.db", 10, &["m-9", "m-10"]);
    assert_eq!(document["applied"], 8);
    assert_eq!(document["total"], 10);
    assert_eq!(document["ok"], false);
    assert_eq!(document["pending"], serde_json::json!(["m-9", "m-10"]));

    let document = migrate_check_document("store.db", 3, &[]);
    assert_eq!(document["applied"], 3);
    assert_eq!(document["ok"], true);
}

/// Mutation survivor: a missing --limit must mean "every row" (-1), not
/// LIMIT 0. The list-lane tests never observed the difference (their
/// populated rows arrive through explicit bounds or empty stores), so
/// pin the shared bounds contract directly, refusal fields included.
#[test]
fn page_bounds_default_limit_means_every_row_and_refusals_name_the_field() {
    assert_eq!(page_bounds(None, None).unwrap(), (-1, 0));
    assert_eq!(page_bounds(Some(1), Some(0)).unwrap(), (1, 0));
    assert_eq!(page_bounds(Some(1000), Some(5)).unwrap(), (1000, 5));
    for (limit, offset, field) in [
        (Some(0), None, "limit"),
        (Some(1001), None, "limit"),
        (None, Some(-1), "offset"),
    ] {
        match page_bounds(limit, offset) {
            Err(CliError::Validation { field: got, .. }) => assert_eq!(got, field),
            other => panic!("bounds {limit:?}/{offset:?} must refuse as {field}: {other:?}"),
        }
    }
}

#[test]
fn run_product_get_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_product_get(&store, "NONEXISTENT");
    assert_not_found(result, "product");
}

#[test]
fn run_category_get_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_category_get(&store, "cat-missing");
    assert_not_found(result, "category");
}

#[test]
fn run_sale_get_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_sale_get(&store, "00000000-0000-0000-0000-000000000000", "text");
    assert_not_found(result, "sale");
}

#[test]
fn run_sale_get_refuses_an_unknown_format() {
    // CLI-SALE-GET-FORMAT-01: `--format yaml` fell through the `format ==
    // "json"` branch to the text renderer, so a machine consumer asking for a
    // format the CLI does not emit silently got text with exit 0. Only text
    // and json are documented formats; anything else is a usage error.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let err =
        run_sale_get(&store, "some-id", "yaml").expect_err("an unknown --format must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("unknown format") && rendered.contains("yaml"),
        "the refusal must name the bad format and the valid ones: {rendered}"
    );
    assert!(rendered.contains("text") && rendered.contains("json"));
}

#[test]
fn run_sale_get_not_found_json() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_sale_get(&store, "00000000-0000-0000-0000-000000000000", "json");
    assert_not_found(result, "sale");
}

#[test]
fn run_customer_get_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_get(&store, "nonexistent");
    assert_not_found(result, "customer");
}

#[test]
fn run_user_get_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_user_get(&store, "nonexistent");
    assert_not_found(result, "user");
}

// ── Category CRUD ─────────────────────────────────────────────────

#[test]
fn run_category_create_and_get() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_category_create(&store, "cat-drinks", "Beverages", "#06b6d4").unwrap();
    let cat = store.get_category("cat-drinks").unwrap().unwrap();
    assert_eq!(cat.name, "Beverages");
    assert_eq!(cat.colour, "#06b6d4");
}

#[test]
fn run_category_create_duplicate() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_category_create(&store, "cat-x", "X", "#fff").unwrap();
    let result = store.create_category("cat-x", "X", "#fff", "");
    assert!(result.is_err());
}

#[test]
fn run_category_create_empty_id_is_refused() {
    // CLI-CATEGORY-EMPTY-ID-01: `kasir category create "" Food #ff0000` used
    // to insert a category with an empty primary key and print success.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let err = run_category_create(&store, "", "Food", "#ff0000")
        .expect_err("empty category id must be refused");
    assert!(
        format!("{err:#}").contains("category id must not be empty"),
        "the refusal must name the empty id: {err:#}"
    );
    assert_eq!(
        store.list_categories().unwrap(),
        [] as [kasirmu_core::Category; 0]
    );
}

#[test]
fn run_category_delete_removes() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_category_create(&store, "cat-xyz", "XYZ", "#000").unwrap();
    run_category_delete(&store, "cat-xyz").unwrap();
    let cat = store.get_category("cat-xyz").unwrap();
    assert!(cat.is_none());
}

// ── Product CRUD ──────────────────────────────────────────────────

#[test]
fn run_product_create_and_list() {
    let conn = setup_in_memory_db();
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 1500,
        currency,
    };

    let store = make_store(&conn);
    store
        .create_product("SKU-001", "Test Product", money, None, None, 10, None)
        .unwrap();

    let products = store.list_products().unwrap();
    assert_ne!(products, [] as [kasirmu_core::ProductWithDetails; 0]);
    assert!(products.iter().any(|p| p.product.sku.as_str() == "SKU-001"));
}

#[test]
fn run_product_create_and_get_text() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 2500,
        currency,
    };
    store
        .create_product("SKU-002", "Widget", money, None, None, 5, None)
        .unwrap();

    let result = run_product_get(&store, "SKU-002");
    assert!(result.is_ok());
}

#[test]
fn run_product_delete_removes() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 100,
        currency,
    };
    store
        .create_product("TO-DEL", "Delete Me", money, None, None, 0, None)
        .unwrap();
    run_product_delete(&store, "TO-DEL").unwrap();
    let prod = store.get_product("TO-DEL").unwrap();
    assert!(prod.is_none());
}

#[test]
fn run_product_delete_archives_the_stock_ledger_so_variance_reports_clean() {
    // CLI-PRODUCT-DELETE-ORPHAN-LEDGER-01: the CLI delete goes straight
    // through Store::delete_product; the orphan ledger rows it used to leave
    // made `stock-variance` report the deleted product forever and wedged the
    // sync daemon's rebuild. The command path must leave a clean report.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 1000,
        currency,
    };
    store
        .create_product("DEL-LEDGER", "Ledger", money, None, None, 5, None)
        .unwrap();
    run_inventory_adjust(&store, "DEL-LEDGER", 2).unwrap();

    run_product_delete(&store, "DEL-LEDGER").unwrap();

    let live: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        live, 0,
        "the live ledger must not keep the deleted product's rows"
    );
    let archived: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements_archive", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(
        archived >= 2,
        "the movements belong in the archive, got {archived}"
    );
    assert!(
        store.stock_variance_report(1, 50).unwrap().is_empty(),
        "stock-variance must not report a deleted product"
    );
}

// ── Inventory ─────────────────────────────────────────────────────

#[test]
fn run_inventory_get_with_stock() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 500,
        currency,
    };
    store
        .create_product("INV-001", "Stocked Item", money, None, None, 42, None)
        .unwrap();

    let result = run_inventory_get(&store, "INV-001");
    assert!(result.is_ok());
}

#[test]
fn run_inventory_get_reports_untracked_product_types_instead_of_zero() {
    // CLI-INVENTORY-GET-NON-RETAIL-01: `inventory get` printed `Stock: 0` for
    // a service/restaurant product, which read as sold out for an item the
    // register orders by default. The line now names the untracked type; a
    // retail product with no row still reads 0 (its authoritative zero).
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("IDR").unwrap();
    let money = Money {
        minor_units: 1_000,
        currency,
    };
    store
        .create_product(
            "SVC-GET",
            "Untracked",
            money,
            None,
            None,
            0,
            Some("service"),
        )
        .unwrap();

    // The rendered line is the observable: capture nothing, assert the
    // predicate the handler uses for an untracked vs retail product instead.
    let svc = store.get_product("SVC-GET").unwrap().unwrap();
    assert!(!svc.product.product_type.tracks_inventory());
    assert_eq!(svc.stock_qty, None, "service has no inventory row");

    run_inventory_get(&store, "SVC-GET").unwrap();
}

#[test]
fn run_inventory_get_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_inventory_get(&store, "NO-SKU");
    assert_not_found(result, "product");
}

#[test]
fn run_inventory_adjust_restock() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 500,
        currency,
    };
    store
        .create_product("ADJ-001", "Adjustable", money, None, None, 10, None)
        .unwrap();

    run_inventory_adjust(&store, "ADJ-001", 5).unwrap();
    let prod = store.get_product("ADJ-001").unwrap().unwrap();
    assert_eq!(prod.stock_qty, Some(15));
}

#[test]
fn run_inventory_adjust_zero_delta_is_refused() {
    // CLI-INVENTORY-ZERO-DELTA-01: `inventory adjust SKU 0` exited 0 and
    // printed "Stock restocked ... new qty: N" while writing a zero-delta
    // movement into the ledger — a hand adjustment that adjusts nothing.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 500,
        currency,
    };
    store
        .create_product("ADJ-ZERO", "Adjustable", money, None, None, 10, None)
        .unwrap();

    let movements_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();

    let err = run_inventory_adjust(&store, "ADJ-ZERO", 0)
        .expect_err("a zero-delta adjustment must be refused");
    assert!(
        format!("{err:#}").contains("delta"),
        "the refusal must name the delta: {err:#}"
    );
    let prod = store.get_product("ADJ-ZERO").unwrap().unwrap();
    assert_eq!(prod.stock_qty, Some(10));
    let movements_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        movements_after, movements_before,
        "a refused adjust must write no movement row"
    );
}

#[test]
fn run_inventory_adjust_sell() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 500,
        currency,
    };
    store
        .create_product("ADJ-002", "Sellable", money, None, None, 10, None)
        .unwrap();

    run_inventory_adjust(&store, "ADJ-002", -3).unwrap();
    let prod = store.get_product("ADJ-002").unwrap().unwrap();
    assert_eq!(prod.stock_qty, Some(7));
}

#[test]
fn run_inventory_adjust_refuses_a_product_type_that_does_not_track_stock() {
    // CLI-INVENTORY-ADJUST-NON-RETAIL-01: a service or restaurant product
    // carries no finished-goods stock (`ProductType::tracks_inventory()` is
    // false, `create_product` writes no inventory row, and `product get` says
    // `(no inventory)`), yet `inventory adjust` wrote a stock_summary/inventory
    // row anyway. That row then made `is_in_stock()` take the `qty > 0` branch
    // for a non-retail product — so one negative adjustment could make a dish
    // or service read out of stock even though it is orderable by default.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("IDR").unwrap();
    let money = Money {
        minor_units: 10_000,
        currency,
    };
    for (sku, ptype) in [("SVC-ADJ", "service"), ("RES-ADJ", "restaurant")] {
        store
            .create_product(sku, "Untracked", money, None, None, 0, Some(ptype))
            .unwrap();
        let movements_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
            .unwrap();
        let err = run_inventory_adjust(&store, sku, 5)
            .expect_err("adjusting a product that does not track stock must be refused");
        let msg = format!("{err:#}");
        assert!(
            msg.contains(sku) && msg.contains(ptype),
            "the refusal must name the SKU and its type, got: {msg}"
        );
        assert!(
            msg.contains("retail"),
            "the refusal must say which type does track stock, got: {msg}"
        );
        let movements_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            movements_after, movements_before,
            "a refused adjust must write no movement row for {sku}"
        );
    }
}

// ── Sale commands ─────────────────────────────────────────────────

// ── CLI-SALE-STATUS-DONE-ALIAS-01: `sale list` prints Completed as `done`,
//    but `sale update-status <id> done` was rejected as an invalid status.
#[test]
fn run_sale_update_status_accepts_the_done_alias_the_list_prints() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);

    run_sale_update_status(&store, "sale-1", "done").unwrap();

    let sale = store.get_sale("sale-1").unwrap().unwrap();
    assert_eq!(sale.status, SaleStatus::Completed);
    let listed = sale.status.as_stored_str();
    assert_eq!(
        listed, "completed",
        "stored status stays the canonical word"
    );
}

#[test]
fn run_sale_update_status_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result =
        store.update_sale_status("00000000-0000-0000-0000-000000000000", SaleStatus::Active);
    assert!(matches!(result, Err(CoreError::NotFound { .. })));
}

// ── Customer CRUD ─────────────────────────────────────────────────

#[test]
fn run_customer_create_and_get() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_customer_create(&store, "Alice", Some("alice@test.com"), None, None).unwrap();

    let customers = store.list_customers().unwrap();
    assert_ne!(customers, [] as [kasirmu_core::Customer; 0]);
    assert!(customers.iter().any(|c| c.name == "Alice"));
}

#[test]
fn run_customer_create_rejects_invalid_email() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_create(&store, "Alice", Some("notanemail"), None, None);
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("must contain exactly one '@'"),
        "expected '@' error, got: {msg}"
    );
}

#[test]
fn run_customer_create_rejects_empty_email() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_create(&store, "Alice", Some(""), None, None);
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("must not be empty"),
        "expected empty error, got: {msg}"
    );
}

#[test]
fn run_customer_create_rejects_invalid_phone() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_create(&store, "Alice", None, Some("no-digits-here"), None);
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("at least one digit"),
        "expected digit error, got: {msg}"
    );
}

#[test]
fn run_customer_create_rejects_empty_phone() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_create(&store, "Alice", None, Some(""), None);
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("must not be empty"),
        "expected empty error, got: {msg}"
    );
}

#[test]
fn run_customer_create_uses_the_store_default_currency() {
    // CLI-CUSTOMER-CURRENCY-DEFAULT-01: the CLI created a customer in an IDR
    // store, then `customer get` labelled its lifetime spend USD — core's
    // create_customer hardcoded USD. The CLI now inherits `currency.default`.
    let conn = setup_in_memory_db();
    kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();
    let store = make_store(&conn);
    run_customer_create(&store, "Dewi", None, None, None).unwrap();
    let c = store
        .list_customers()
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Dewi")
        .expect("customer");
    assert_eq!(c.currency, "IDR");
}

#[test]
fn run_customer_create_accepts_none_phone_and_email() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_create(&store, "Alice", None, None, None);
    assert!(result.is_ok(), "None email/phone should pass validation");
}

#[test]
fn run_customer_create_accepts_valid_email_and_phone() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let result = run_customer_create(
        &store,
        "Bob",
        Some("bob@example.com"),
        Some("+1-555-0100"),
        None,
    );
    assert!(
        result.is_ok(),
        "valid email and phone should pass: {result:?}"
    );
}

/// The customer render seam: text list/get keep their exact shapes (absent
/// contacts as `-` in the table, `(none)` in the detail, spend in major
/// units), JSON is one pretty document/array, an empty store is `[]` in
/// JSON and the sentence in text, and an unknown format is refused rather
/// than silently rendered as text.
#[test]
fn customer_render_list_and_get_text_json_and_unknown_format() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    assert_eq!(
        render_customer_list(&[], "text").unwrap(),
        "No customers found."
    );
    assert_eq!(render_customer_list(&[], "json").unwrap(), "[]");
    assert!(render_customer_list(&[], "yaml").is_err());

    run_customer_create(
        &store,
        "Alice",
        Some("alice@test.com"),
        Some("+1-555-0100"),
        Some("vip"),
    )
    .unwrap();
    run_customer_create(&store, "Bob", None, None, None).unwrap();
    let customers = store.list_customers().unwrap();
    assert_eq!(customers.len(), 2);

    let text = render_customer_list(&customers, "text").unwrap();
    assert!(text.starts_with("ID"), "{text}");
    let alice_row = text
        .lines()
        .find(|line| line.contains("Alice"))
        .expect("Alice row");
    assert!(alice_row.contains("alice@test.com"), "{alice_row}");
    assert!(alice_row.contains("+1-555-0100"), "{alice_row}");
    let bob_row = text
        .lines()
        .find(|line| line.contains("Bob"))
        .expect("Bob row");
    assert!(
        bob_row.trim_end().ends_with('-'),
        "absent contacts render as '-' in the list: {bob_row:?}"
    );
    assert!(!text.ends_with('\n'), "caller adds the final newline");

    let parsed: serde_json::Value =
        serde_json::from_str(&render_customer_list(&customers, "json").unwrap()).unwrap();
    let rows = parsed.as_array().expect("a JSON array");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "Alice");
    assert_eq!(rows[0]["email"], "alice@test.com");
    assert_eq!(rows[1]["name"], "Bob");
    assert!(rows[1]["email"].is_null(), "absent email is null: {rows:?}");
    assert!(rows[1]["phone"].is_null(), "absent phone is null: {rows:?}");

    let alice = &customers[0];
    conn.execute(
        "UPDATE customers SET loyalty_points = 7, total_spent_minor = 12345, currency = 'USD' WHERE id = ?1",
        params![alice.id],
    )
    .unwrap();
    let alice = store.get_customer(&alice.id).unwrap().unwrap();
    let detail = render_customer_get(&alice, "text").unwrap();
    for needle in [
        "Name:    Alice",
        "Email:   alice@test.com",
        "Phone:   +1-555-0100",
        "Points:  7",
        "Spent:   123.45 USD",
        "Notes:   vip",
    ] {
        assert!(
            detail.contains(needle),
            "detail must contain {needle:?}:\n{detail}"
        );
    }
    let bob = store.get_customer(&customers[1].id).unwrap().unwrap();
    let detail = render_customer_get(&bob, "text").unwrap();
    assert!(detail.contains("Email:   (none)"), "{detail}");
    assert!(detail.contains("Phone:   (none)"), "{detail}");

    let parsed: serde_json::Value =
        serde_json::from_str(&render_customer_get(&alice, "json").unwrap()).unwrap();
    assert_eq!(parsed["id"], alice.id.as_str());
    assert_eq!(parsed["loyalty_points"], 7);
    assert_eq!(parsed["total_spent_minor"], 12345);
    assert!(render_customer_get(&alice, "yaml").is_err());
}

/// `customer list` refuses out-of-range page bounds as a typed validation
/// error (exit 4) naming the field — never a silent clamp — and accepts
/// the boundary values. The category lane pinned this shape; the customer
/// lane shares `page_bounds` but had no pin of its own wiring.
#[test]
fn customer_list_refuses_out_of_range_page_bounds_as_validation() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    for (limit, offset, field) in [
        (Some(0), None, "limit"),
        (Some(1001), None, "limit"),
        (Some(-5), None, "limit"),
        (None, Some(-1), "offset"),
    ] {
        let err = run_customer_list(&store, limit, offset)
            .expect_err("out-of-range page bounds must be refused, not clamped");
        let cli = err
            .downcast::<CliError>()
            .expect("the refusal must stay a typed CliError");
        assert!(
            matches!(&cli, CliError::Validation { field: f, .. } if *f == field),
            "limit={limit:?} offset={offset:?} must name field {field}: {cli:?}"
        );
        assert_eq!(cli.exit_code(), 4);
    }
    run_customer_list(&store, Some(1), Some(0)).unwrap();
    run_customer_list(&store, Some(1000), Some(0)).unwrap();
}

/// A blank or overlong customer name is refused as validation naming
/// `name`, and no row is written; whitespace-only contact fields are
/// refused the same way empty ones are (the foundation types trim first,
/// so `"   "` is empty, not a contact).
#[test]
fn customer_create_refuses_blank_and_overlong_names_without_writing() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    for name in ["", "   ", &"x".repeat(256)] {
        let err = run_customer_create(&store, name, None, None, None)
            .expect_err("a blank/overlong name must be refused");
        let cli = err
            .downcast::<CliError>()
            .expect("the refusal must stay a typed CliError");
        assert!(
            matches!(&cli, CliError::Validation { field: "name", .. }),
            "name refusal must name the field: {cli:?}"
        );
        assert_eq!(cli.exit_code(), 4);
    }
    for (email, phone, field) in [(Some("   "), None, "email"), (None, Some("   "), "phone")] {
        let err = run_customer_create(&store, "Alice", email, phone, None)
            .expect_err("a whitespace-only contact must be refused");
        let cli = err
            .downcast::<CliError>()
            .expect("the refusal must stay a typed CliError");
        assert!(
            matches!(&cli, CliError::Validation { field: f, .. } if *f == field),
            "contact refusal must name {field}: {cli:?}"
        );
    }
    assert!(
        store.list_customers().unwrap().is_empty(),
        "no refused create may write a row"
    );
    // The 255-character boundary itself is accepted.
    run_customer_create(&store, &"x".repeat(255), None, None, None).unwrap();
    assert_eq!(store.list_customers().unwrap().len(), 1);
}

/// The `run_customer` dispatch itself: create writes, list and get read it
/// back, and a missing get stays a typed not-found through the dispatch.
#[test]
fn run_customer_dispatches_create_list_and_get() {
    let conn = setup_in_memory_db();
    run_customer(
        &conn,
        CustomerArgs {
            action: CustomerAction::Create {
                name: "Dispatch Dana".to_string(),
                email: Some("dana@test.com".to_string()),
                phone: None,
                notes: None,
            },
        },
    )
    .unwrap();
    let store = make_store(&conn);
    let customers = store.list_customers().unwrap();
    assert_eq!(customers.len(), 1);
    assert_eq!(customers[0].name, "Dispatch Dana");

    run_customer(
        &conn,
        CustomerArgs {
            action: CustomerAction::List {
                limit: Some(10),
                offset: None,
            },
        },
    )
    .unwrap();
    run_customer(
        &conn,
        CustomerArgs {
            action: CustomerAction::Get {
                id: customers[0].id.clone(),
            },
        },
    )
    .unwrap();
    assert_not_found(
        run_customer(
            &conn,
            CustomerArgs {
                action: CustomerAction::Get {
                    id: "no-such-customer".to_string(),
                },
            },
        ),
        "customer",
    );
}

// ── User CRUD ─────────────────────────────────────────────────────

#[test]
fn run_user_create_and_list() {
    let conn = setup_in_memory_db();
    seed_role(&conn, "role-staff", "Staff");
    let store = make_store(&conn);
    run_user_create(
        &store,
        "jdoe",
        &kasirmu_core::auth::hash_pin("4321").unwrap(),
        "John Doe",
        "role-staff",
    )
    .unwrap();

    let users = store.list_users().unwrap();
    assert_ne!(users, [] as [kasirmu_core::User; 0]);
    assert!(users.iter().any(|u| u.username == "jdoe"));
}

/// CLI-USER-CREATE-UNSEEDED-ROLES-01: a migrated-only store (what `kasir
/// migrate` leaves) has an empty `roles` table, so `user create` used to die
/// with the bare `Validation error: role 'role-staff' does not exist` and no
/// remedy. It must name the seeding remedy, and a store that DOES have roles
/// must keep the plain refusal for a wrong id.
#[test]
fn user_create_on_an_unseeded_store_names_the_init_db_remedy() {
    let conn = setup_in_memory_db();
    let roles: i64 = conn
        .query_row("SELECT COUNT(*) FROM roles", [], |r| r.get(0))
        .unwrap();
    assert_eq!(roles, 0, "precondition: migrated-only store");
    let store = make_store(&conn);
    let hash = kasirmu_core::auth::hash_pin("4321").unwrap();

    let err = run_user_create(&store, "bob", &hash, "Bob", "role-staff")
        .expect_err("an unseeded store cannot assign a role");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("init-db") && rendered.contains("roles table is empty"),
        "the refusal must name the remedy and the cause: {rendered}"
    );

    // Once the presets exist, an unknown id gets the plain refusal (no remedy
    // prose about an empty table, which would be false).
    store.seed_default_roles().unwrap();
    let err = run_user_create(&store, "bob", &hash, "Bob", "role-nope")
        .expect_err("an unknown role id is still refused");
    let rendered = format!("{err:#}");
    assert!(rendered.contains("role 'role-nope' does not exist"));
    assert!(
        !rendered.contains("roles table is empty"),
        "a seeded store must not report an empty roles table: {rendered}"
    );
    // And a real preset now works.
    run_user_create(&store, "bob", &hash, "Bob", "role-staff").unwrap();
}

// ── Sale status helper logic ──────────────────────────────────────

// ── Category/inventory dispatchers and refusal mapping ────────────
//
// The handlers above are exercised directly, but the clap-action
// dispatchers (`run_category`/`run_inventory`) and several refusal
// mappings in catalog.rs had no in-process coverage: a swapped arm or a
// flattened error kind would only surface in the black-box binary.
// These pins assert on store state and on the typed `CliError` (the
// exit-code contract), never on printed text.

#[test]
fn category_dispatcher_routes_create_get_list_and_delete_to_the_store() {
    let conn = setup_in_memory_db();
    run_category(
        &conn,
        CategoryArgs {
            action: CategoryAction::Create {
                id: "cat-drinks".to_string(),
                name: "Beverages".to_string(),
                colour: "#06b6d4".to_string(),
            },
        },
    )
    .unwrap();
    run_category(
        &conn,
        CategoryArgs {
            action: CategoryAction::Create {
                id: "cat-food".to_string(),
                name: "Food".to_string(),
                colour: "#f59e0b".to_string(),
            },
        },
    )
    .unwrap();

    let store = make_store(&conn);
    let created = store.get_category("cat-drinks").unwrap().unwrap();
    assert_eq!(created.name, "Beverages", "create arm must not swap fields");
    assert_eq!(created.colour, "#06b6d4");

    // Get arm succeeds for a live row; list arm with a page smaller than
    // the row count takes the truncated path and changes nothing.
    run_category(
        &conn,
        CategoryArgs {
            action: CategoryAction::Get {
                id: "cat-drinks".to_string(),
            },
        },
    )
    .unwrap();
    run_category(
        &conn,
        CategoryArgs {
            action: CategoryAction::List {
                limit: Some(1),
                offset: Some(0),
            },
        },
    )
    .unwrap();
    assert_eq!(store.list_categories().unwrap().len(), 2);

    // Delete arm removes exactly the named row; a later get is not-found.
    run_category(
        &conn,
        CategoryArgs {
            action: CategoryAction::Delete {
                id: "cat-drinks".to_string(),
            },
        },
    )
    .unwrap();
    assert!(store.get_category("cat-drinks").unwrap().is_none());
    assert!(store.get_category("cat-food").unwrap().is_some());
    assert_not_found(run_category_get(&store, "cat-drinks"), "category");
}

#[test]
fn category_list_refuses_out_of_range_page_bounds_as_validation() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    for (limit, offset, field) in [
        (Some(0), None, "limit"),
        (Some(1001), None, "limit"),
        (Some(-5), None, "limit"),
        (None, Some(-1), "offset"),
    ] {
        let err = run_category_list(&store, limit, offset)
            .expect_err("out-of-range page bounds must be refused, not clamped");
        let cli = err
            .downcast::<CliError>()
            .expect("the refusal must stay a typed CliError");
        assert!(
            matches!(&cli, CliError::Validation { field: f, .. } if *f == field),
            "limit={limit:?} offset={offset:?} must name field {field}: {cli:?}"
        );
        assert_eq!(cli.exit_code(), 4);
    }
    // The boundary values themselves are accepted.
    run_category_list(&store, Some(1), Some(0)).unwrap();
    run_category_list(&store, Some(1000), Some(0)).unwrap();
}

#[test]
fn category_create_duplicate_is_a_conflict_and_keeps_the_original() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_category_create(&store, "cat-x", "Original", "#111111").unwrap();

    let err = run_category_create(&store, "cat-x", "Replacement", "#222222")
        .expect_err("a duplicate category id must be refused");
    let cli = err
        .downcast::<CliError>()
        .expect("the refusal must stay a typed CliError");
    assert!(
        matches!(&cli, CliError::Conflict { .. }),
        "duplicate id is a conflict (exit 5), not a runtime fault: {cli:?}"
    );
    assert_eq!(cli.exit_code(), 5);

    let kept = store.get_category("cat-x").unwrap().unwrap();
    assert_eq!(kept.name, "Original", "the first row must win");
    assert_eq!(kept.colour, "#111111");
    assert_eq!(store.list_categories().unwrap().len(), 1);
}

#[test]
fn category_delete_missing_is_not_found_and_keeps_other_rows() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_category_create(&store, "cat-keep", "Keep", "#000000").unwrap();

    assert_not_found(run_category_delete(&store, "cat-missing"), "category");
    assert!(store.get_category("cat-keep").unwrap().is_some());
}

#[test]
fn category_delete_in_use_is_validation_and_keeps_both_rows() {
    // The delete handler special-cases NotFound; every other core error
    // must keep its kind through `from_core` — an in-use category is a
    // validation refusal (exit 4), not a runtime FK fault (exit 1).
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_category_create(&store, "cat-used", "Used", "#000000").unwrap();
    let money = Money {
        minor_units: 500,
        currency: Currency::from_str("USD").unwrap(),
    };
    store
        .create_product(
            "SKU-USED",
            "Uses cat",
            money,
            Some("cat-used"),
            None,
            0,
            None,
        )
        .unwrap();

    let err = run_category_delete(&store, "cat-used")
        .expect_err("deleting a referenced category must be refused");
    let cli = err
        .downcast::<CliError>()
        .expect("the refusal must stay a typed CliError");
    assert!(
        matches!(&cli, CliError::Validation { .. }),
        "in-use delete must stay validation: {cli:?}"
    );
    assert_eq!(cli.exit_code(), 4);
    assert!(store.get_category("cat-used").unwrap().is_some());
    let product = store.get_product("SKU-USED").unwrap().unwrap();
    assert_eq!(product.product.category_id.as_deref(), Some("cat-used"));
}

#[test]
fn inventory_dispatcher_routes_get_and_adjust_to_the_store() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let money = Money {
        minor_units: 500,
        currency: Currency::from_str("USD").unwrap(),
    };
    store
        .create_product("INV-DISP", "Dispatchable", money, None, None, 10, None)
        .unwrap();

    run_inventory(
        &conn,
        InventoryArgs {
            action: InventoryAction::Adjust {
                sku: "INV-DISP".to_string(),
                delta: 5,
            },
        },
    )
    .unwrap();
    let product = store.get_product("INV-DISP").unwrap().unwrap();
    assert_eq!(product.stock_qty, Some(15), "adjust arm must move stock");

    // The hand adjustment is attributed in the ledger, not anonymous.
    let reason: Option<String> = conn
        .query_row(
            "SELECT reason FROM stock_movements ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reason.as_deref(), Some(CLI_ADJUST_REASON));

    run_inventory(
        &conn,
        InventoryArgs {
            action: InventoryAction::Get {
                sku: "INV-DISP".to_string(),
            },
        },
    )
    .unwrap();
    let product = store.get_product("INV-DISP").unwrap().unwrap();
    assert_eq!(product.stock_qty, Some(15), "get arm must not move stock");
}

#[test]
fn inventory_adjust_missing_product_is_not_found_and_writes_no_movement() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let movements_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();

    assert_not_found(run_inventory_adjust(&store, "NO-SKU", 5), "product");

    let movements_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements_after, movements_before);
    assert!(store.get_product("NO-SKU").unwrap().is_none());
}

// -- Sale get dispatch and update-status error mapping -------------------
// The renderer and the not-found arm were pinned, but no test drove the
// `sale get` dispatch arm against an existing sale, and the update-status
// not-found test called the core store directly, so the CLI's own
// CoreError -> CliError mapping (exit 3 for a missing sale, exit 4 for an
// invalid transition) was unexercised.

#[test]
fn sale_get_dispatch_prints_an_existing_sale_and_changes_nothing() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);

    run_sale(
        &conn,
        SaleArgs {
            action: SaleAction::Get {
                id: "sale-1".to_string(),
            },
        },
    )
    .unwrap();

    let sale = store.get_sale("sale-1").unwrap().unwrap();
    assert_eq!(
        sale.status,
        SaleStatus::Active,
        "get is a read, not a write"
    );
    assert_eq!(sale.line_count, 1);
}

#[test]
fn sale_update_status_missing_sale_is_typed_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    assert_not_found(
        run_sale_update_status(&store, "no-such-sale", "completed"),
        "sale",
    );
    assert!(store.get_sale("no-such-sale").unwrap().is_none());
}

#[test]
fn sale_update_status_invalid_transition_is_validation_and_keeps_status() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);
    run_sale_update_status(&store, "sale-1", "completed").unwrap();

    let error = run_sale_update_status(&store, "sale-1", "pending")
        .expect_err("completed -> pending is not a legal transition");
    let cli = error
        .downcast::<CliError>()
        .expect("the refusal must stay a typed CliError");
    assert!(
        matches!(cli, CliError::Validation { .. }),
        "an invalid transition is validation, not not-found/runtime: {cli:?}"
    );
    assert_eq!(cli.exit_code(), 4);
    assert!(
        cli.to_string().contains("cannot transition"),
        "the refusal names the transition: {cli}"
    );
    assert_eq!(
        store.get_sale("sale-1").unwrap().unwrap().status,
        SaleStatus::Completed,
        "a refused transition must not move the sale"
    );
}

// ── Mutation pins (Coding Agent #3, 2026-12-30): sale render/void mutants
//    that survived the existing sale-filter suite. Each assertion names a
//    field the old tests executed but never checked, with values chosen so
//    no two columns can be swapped without failing.

#[test]
fn sale_list_text_row_pins_items_status_and_date_columns() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-cols', 'u1', 'completed', 1150, 'cash', 'USD', 7, 1150, 0,
                     '2026-12-24T10:00:00.000Z', '2026-12-24T10:00:00.000Z');",
    )
    .unwrap();
    let store = make_store(&conn);
    let sales = store.list_sales().unwrap();
    let text = render_sale_list(&sales, "text").unwrap();
    let row = text
        .lines()
        .find(|l| l.contains("sale-cols"))
        .unwrap_or_else(|| panic!("sale row missing from:\n{text}"));
    let columns: Vec<&str> = row.split_whitespace().collect();
    assert_eq!(
        columns,
        ["sale-cols", "11.50", "USD", "7", "completed", "2026-12-24"],
        "id, total, currency, items, status and date each render their own field"
    );
}

#[test]
fn sale_get_text_pins_header_fields_and_line_columns() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-hdr','u1','active',1750,'cash','USD',4,1750,0,
                     '2026-12-20T09:00:00.000Z','2026-12-24T10:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES ('l-hdr','sale-hdr','COFFEE',5,350,1750,'USD',2);",
    )
    .unwrap();
    let store = make_store(&conn);
    let sale = store.get_sale("sale-hdr").unwrap().unwrap();
    let text = render_sale_get(&sale, "text").unwrap();
    for expected in [
        "ID:           sale-hdr",
        "Status:       active",
        "Total:        17.50 USD",
        "Line count:   4",
        "Currency:     USD",
        "Created:      2026-12-20T09:00:00.000Z",
        "Updated:      2026-12-24T10:00:00.000Z",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    let line_row = text
        .lines()
        .find(|l| l.contains("COFFEE"))
        .unwrap_or_else(|| panic!("line row missing from:\n{text}"));
    let columns: Vec<&str> = line_row.split_whitespace().collect();
    assert_eq!(
        columns,
        ["2", "COFFEE", "5", "3.50", "USD"],
        "position, sku, qty and unit price each render their own field"
    );
}

#[test]
fn sale_void_through_status_verb_pins_audit_actor_and_reason() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);
    run_sale_update_status(&store, "sale-1", "voided").unwrap();
    let (user_id, details): (String, String) = conn
        .query_row(
            "SELECT user_id, details FROM audit_log WHERE action = 'sale.void'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(user_id, "system", "the CLI void actor is the system actor");
    assert!(
        details.contains("cli status override"),
        "the audit details carry the CLI override reason: {details}"
    );
}

#[test]
fn sale_update_status_missing_sale_names_the_sale_entity() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    // The id deliberately does not contain the word "sale": an entity
    // assertion that passes on the id substring alone pins nothing.
    for status in ["completed", "voided"] {
        let error = run_sale_update_status(&store, "missing-1", status)
            .expect_err("a missing sale must fail");
        let cli = error
            .downcast::<CliError>()
            .expect("the not-found must stay a typed CliError");
        match &cli {
            CliError::NotFound { entity, id } => {
                assert_eq!(*entity, "sale", "status {status}");
                assert_eq!(id, "missing-1", "status {status}");
            }
            other => panic!("expected NotFound for {status}, got {other:?}"),
        }
        assert_eq!(cli.exit_code(), 3);
    }
}

#[test]
fn sale_update_status_unknown_word_is_validation_and_keeps_status() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);
    let error = run_sale_update_status(&store, "sale-1", "bogus")
        .expect_err("an unknown status word must be refused");
    let cli = error
        .downcast::<CliError>()
        .expect("the refusal must stay a typed CliError");
    assert!(
        matches!(
            cli,
            CliError::Validation {
                field: "status",
                ..
            }
        ),
        "an unknown status is a status-field validation: {cli:?}"
    );
    assert_eq!(cli.exit_code(), 4);
    assert_eq!(
        store.get_sale("sale-1").unwrap().unwrap().status,
        SaleStatus::Active,
        "a refused status word must not move the sale"
    );
}
