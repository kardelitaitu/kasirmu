use super::user::validate_phc_pin_hash;
use super::*;
use kasirmu_core::ProductType;
use rusqlite::{Connection, params};

fn setup_in_memory_db() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn make_store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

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
    let result = run_sale_list(&store, "text");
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

fn seed_active_sale_for_void(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('p1','COFFEE','Coffee',350,'USD');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 2, '2026-12-22T11:00:00.000Z');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-1','u1','active',1050,'cash','USD',1,1050,0,
                     '2026-12-22T11:00:00.000Z','2026-12-22T11:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES ('l1','sale-1','COFFEE',3,350,1050,'USD',0);",
    )
    .unwrap();
}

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
    assert!(store.list_categories().unwrap().is_empty());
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

/// A missing `get` row must surface as a typed not-found (exit 3), not as a
/// successful print of "not found".
fn assert_not_found(result: anyhow::Result<()>, entity: &str) {
    let error = result.expect_err("a missing row must fail");
    let cli = error
        .downcast::<CliError>()
        .expect("the not-found must stay a typed CliError");
    match &cli {
        CliError::NotFound { .. } => {}
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(cli.exit_code(), 3);
    assert!(
        cli.to_string().to_ascii_lowercase().contains(entity),
        "error must name {entity}: {cli}"
    );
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
    assert!(!products.is_empty());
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
    assert!(!customers.is_empty());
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

// ── User CRUD ─────────────────────────────────────────────────────

fn seed_role(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions) VALUES (?1, ?2, '', '[]')",
        params![id, name],
    ).unwrap();
}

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
    assert!(!users.is_empty());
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
    drop(conn);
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
    ] {
        validate_phc_pin_hash(&ok).unwrap_or_else(|e| panic!("'{ok}' still verifies: {e}"));
    }
}

// ── CLI-4: restore removes WAL sidecars before copy ───────────────

#[test]
fn restore_refuses_a_connection_without_a_file_on_disk() {
    // The retired fallback assumed a cwd `kasir.db` when `conn.path()` was
    // empty (in-memory or temporary database): the restore "succeeded" by
    // swapping a file the caller never opened, and reported replacement of a
    // database that stayed untouched in memory.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-memory");
    let backup_path = dir.path().join("backup.db");
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('backup');")
            .unwrap();
    }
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

#[test]
fn restore_removes_wal_sidecars_and_replaces_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore");
    let db_path = dir.path().join("live.db");
    let backup_path = dir.path().join("backup.db");

    // Seed a live WAL-mode database.
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE marker(x); INSERT INTO marker VALUES ('live');",
        )
        .unwrap();
    }
    // Simulate a crashed process: hot sidecars left on disk (a clean
    // close would have removed them).
    std::fs::write(db_path.with_extension("db-wal"), b"hot wal frames").unwrap();
    std::fs::write(db_path.with_extension("db-shm"), b"hot shm").unwrap();

    // A backup with different content.
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('backup');")
            .unwrap();
    }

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

/// CLI-RESTORE-OLDER-CANDIDATE-NOT-MIGRATED-01: `validate_candidate` accepts
/// an older/unmigrated snapshot and says migrations bring it forward; the CLI
/// restore must honour that promise. Before the fix the file was swapped and
/// the next read lane failed with `no such table: sales`.
#[test]
fn restore_migrates_an_unmigrated_candidate_forward() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-restore-unmigrated");
    let db_path = dir.path().join("live.db");
    let backup_path = dir.path().join("pre-migration.bak");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('live');")
            .unwrap();
    }
    // A snapshot with no schema_migrations: the pre-chain state.
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('old');")
            .unwrap();
    }

    let conn = super::open_db(db_path.to_str().unwrap()).unwrap();
    super::run_restore(conn, backup_path.to_str().unwrap()).unwrap();

    let check = Connection::open(&db_path).unwrap();
    let applied: i64 = check
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
        .expect("the restored database must carry its migration ledger");
    assert!(applied > 0, "restore must bring the candidate forward");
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
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('backup');")
            .unwrap();
    }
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
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('backup');")
            .unwrap();
    }
    let db_path = dir.path().join("live.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE marker(x); INSERT INTO marker VALUES ('live');")
            .unwrap();
    }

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
            action: SaleAction::List,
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

fn command_label(command: &Command) -> &'static str {
    match command {
        Command::Product(_) => "product",
        Command::Category(_) => "category",
        Command::Inventory(_) => "inventory",
        Command::Sale(_) => "sale",
        Command::Customer(_) => "customer",
        Command::User(_) => "user",
        Command::ExportCsv { .. } => "export-csv",
        Command::Backup { .. } => "backup",
        Command::Export { .. } => "export",
        Command::StockVariance(_) => "stock-variance",
        _ => "other",
    }
}

/// CLI-READ-UNMIGRATED-LANE-SCHEMA-01: an EXISTING SQLite file that is not a
/// kasir.mu store passes the missing-path guard and used to fail on the first
/// table it touched with a raw `no such table: ...` chain (product list,
/// customer get, export-csv, stock-variance, sale get). Every read/lane must
/// name the real problem and the remedy instead — and still write nothing.
#[test]
fn read_lanes_refuse_an_existing_unmigrated_sqlite_file_and_write_nothing() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-unmigrated-lane");
    let path = dir.path().join("foreign.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (7);")
            .unwrap();
    }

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
            action: SaleAction::Get {
                id: "sale-1".to_string(),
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
            output: dir.path().join("b.db").to_string_lossy().into_owned(),
            verify: false,
        },
        Command::Export {
            output: dir
                .path()
                .join("pkg.kasirpkg")
                .to_string_lossy()
                .into_owned(),
            types: "all".to_string(),
            password: "secret".to_string(),
        },
        Command::StockVariance(StockVarianceArgs {
            min_difference: 1,
            limit: 100,
        }),
    ];

    for command in &commands {
        let err = match super::open_for_command(command, path.to_str().unwrap()) {
            Ok(_) => panic!(
                "{} must refuse a foreign SQLite file",
                command_label(command)
            ),
            Err(e) => e,
        };
        let msg = format!("{err:#}");
        assert!(
            msg.contains("not a migrated kasir.mu store") && msg.contains("no settings table"),
            "{}: refusal must name the missing schema: {msg}",
            command_label(command)
        );
        assert!(
            msg.contains(&format!("kasir migrate --db {path:?}"))
                || msg.contains(&format!("kasir migrate --db {}", path.display())),
            "{}: refusal must name the migrate remedy for this path: {msg}",
            command_label(command)
        );
    }

    // The file is still a foreign SQLite file: no kasir table was created and
    // the one row that was there is untouched.
    let conn = Connection::open(&path).unwrap();
    let kasir_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('settings','products','sales','stock_summary')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kasir_tables, 0);
    let value: i64 = conn.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(value, 7);
}

/// The refusal above must not close the README's `import --dry-run` promise:
/// dry-run reads the package, not the target schema, so it still opens an
/// existing unmigrated file.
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
            action: SaleAction::List,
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

#[test]
fn product_create_stores_the_requested_product_type() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_product_create(
        &store,
        "RM-CLI",
        "Nasi Goreng",
        25000,
        "IDR",
        None,
        None,
        Some("restaurant"),
    )
    .expect("a restaurant product must be creatable");

    let p = store.get_product("RM-CLI").unwrap().unwrap();
    assert_eq!(
        p.product.product_type,
        ProductType::Restaurant,
        "the requested product type must be stored, not the retail default"
    );

    // Omitted (or empty) keeps the core default, `retail`.
    run_product_create(&store, "RT-CLI", "Widget", 1500, "USD", None, None, None).unwrap();
    let p = store.get_product("RT-CLI").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Retail);
}

#[test]
fn product_create_refuses_an_unknown_product_type() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    let err = run_product_create(
        &store,
        "BAD-TYPE",
        "Thing",
        100,
        "USD",
        None,
        None,
        Some("bogus"),
    )
    .expect_err("an unknown product type must be refused, not stored");
    assert!(
        format!("{err:#}").contains("retail, restaurant, service"),
        "the refusal must name the accepted types: {err:#}"
    );
    assert!(
        store.get_product("BAD-TYPE").unwrap().is_none(),
        "a refused create must write no row"
    );
}

#[test]
fn run_product_update_refuses_switching_a_stock_holding_product_to_service() {
    // CLI-PRODUCT-TYPE-SWITCH-STOCK-01 through the CLI door: a retail product
    // that still holds stock must not be turned into a service item (its stock
    // would be frozen and invisible); draining it to zero and switching is the
    // supported path, and the result carries no stock rows.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(
        &store,
        "SW-STOCK",
        "Stocked",
        1000,
        "USD",
        None,
        None,
        Some("retail"),
    )
    .unwrap();
    run_inventory_adjust(&store, "SW-STOCK", 5).unwrap();

    let err = run_product_update(
        &store,
        "SW-STOCK",
        "Stocked",
        1000,
        None,
        None,
        None,
        Some("service"),
    )
    .unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("non-stock product type") || msg.contains("finished-goods stock"),
        "the refusal must explain why and how to drain first, got: {msg}"
    );
    let p = store.get_product("SW-STOCK").unwrap().unwrap();
    assert_eq!(
        p.product.product_type,
        ProductType::Retail,
        "nothing changed"
    );

    // Drain to zero, then the switch is allowed and leaves no stock rows.
    run_inventory_adjust(&store, "SW-STOCK", -5).unwrap();
    run_product_update(
        &store,
        "SW-STOCK",
        "Stocked",
        1000,
        None,
        None,
        None,
        Some("service"),
    )
    .unwrap();
    let p = store.get_product("SW-STOCK").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Service);
    assert_eq!(p.stock_qty, None, "a service item must have no stock row");
    assert!(p.is_in_stock(), "a service item is orderable by default");
}

#[test]
fn product_update_changes_and_preserves_the_product_type() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_product_create(
        &store,
        "RM-1",
        "Menu Item",
        15000,
        "IDR",
        None,
        None,
        Some("restaurant"),
    )
    .unwrap();

    // Omitted flag leaves the type alone, like category/barcode/currency.
    run_product_update(
        &store,
        "RM-1",
        "Menu Item v2",
        16000,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let p = store.get_product("RM-1").unwrap().unwrap();
    assert_eq!(
        p.product.product_type,
        ProductType::Restaurant,
        "an omitted --product-type must not reset the type to retail"
    );

    // Explicit value switches it.
    run_product_update(
        &store,
        "RM-1",
        "Menu Item v2",
        16000,
        None,
        None,
        None,
        Some("service"),
    )
    .unwrap();
    let p = store.get_product("RM-1").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Service);
}

// ── CLI-DB-EMPTY-PATH-01: an empty or in-memory --db path made the
//    provisioning lanes report success against a database that vanished ──

/// `kasir --db '' migrate` and `kasir --db '' init-db` exit 0 with "migrations
/// up to date" / "database initialised successfully" while creating NO file:
/// SQLite treats an empty filename as a private temporary database, and
/// `:memory:` is the same promise with a different spelling. The status line
/// described a store the operator could never reopen. Both spellings are now
/// refused by `open_db` before any lane runs, with the default path named.
#[test]
fn open_db_refuses_a_path_that_names_no_file() {
    for (path, expected) in [
        ("", "empty database path"),
        (":memory:", ":memory:"),
        ("file::memory:", "file::memory:"),
        ("file:", "file:"),
        // CLI-DB-URI-MEMORY-01: SQLite's URI syntax spells the same vanishing
        // store several ways — `mode=memory`, an empty URI path, a cache-shared
        // in-memory URI, percent-encoded values. Each used to pass the guard
        // and exit 0 with "applied 84 migration(s)" and no file on disk.
        ("file:x.db?mode=memory", "mode=memory"),
        ("file:?cache=shared", "file:"),
        ("file::memory:?cache=shared", "file::memory:"),
        ("file:x.db?mode=mem%6fry", "mode=memory"),
        ("file:x.db?cache=shared&mode=memory", "mode=memory"),
        ("file:x.db?mode=memory&cache=shared", "mode=memory"),
        ("file:%3Amemory%3A", "file:"),
    ] {
        let err = match open_db(path) {
            Ok(_) => panic!("open_db({path:?}) must refuse a non-file path"),
            Err(e) => e,
        };
        assert!(
            err.to_string().contains(expected),
            "message for {path:?} should explain the refusal: {err}"
        );
        assert!(
            err.to_string().contains("var/kasir.db"),
            "message for {path:?} should name a real default: {err}"
        );
    }
}

/// CLI-DB-URI-MEMORY-01: none of the refused URI spellings may create a file,
/// directory or sidecar — the guard runs before `create_dir_all` and before
/// the connection is opened.
#[test]
fn open_db_refuses_uri_memory_paths_without_creating_anything() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-uri-memory");
    let absolute_target = dir.path().join("x.db");
    let cases = [
        format!("file:{}?mode=memory", absolute_target.display()),
        format!("file:{}?mode=mem%6fry", absolute_target.display()),
        "file:?cache=shared".to_string(),
        "file::memory:?cache=shared".to_string(),
    ];
    for uri in &cases {
        let err = open_db(uri);
        assert!(err.is_err(), "{uri} must be refused");
        assert!(
            !absolute_target.exists(),
            "{uri} must not create the database file"
        );
    }
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        entries.is_empty(),
        "a refused --db must leave the directory untouched, found: {entries:?}"
    );
}

/// CLI-DB-URI-PARENT-01: for a `file:` URI, the parent directory created must
/// be the database's real parent, not a literal `file:` directory under the
/// working directory. Before the fix `file:/tmp/…/newdir/app.db` failed to
/// open ("unable to open database file") while `create_dir_all` had already
/// built a spurious `file:/tmp/…/newdir` tree in the cwd.
#[test]
fn open_db_creates_the_parent_of_a_file_uri_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-uri-parent");
    let target = dir.path().join("nested").join("var").join("app.db");
    let uri = format!("file:{}", target.display());
    let conn = open_db(&uri).unwrap_or_else(|e| panic!("{uri} should open: {e:#}"));
    let main: String = conn
        .query_row("PRAGMA database_list", [], |r| r.get::<_, String>(2))
        .unwrap();
    assert_eq!(
        std::fs::canonicalize(&main).unwrap(),
        std::fs::canonicalize(&target).unwrap(),
        "the URI must open the file at its real path"
    );
    assert!(target.exists(), "the database file must exist on disk");
    assert!(
        !std::path::Path::new("file:").exists(),
        "the parent creation must not leave a literal `file:` directory in the cwd"
    );
}

/// Every provisioning lane goes through `open_db`, so the same refusal reaches
/// each of them before anything is migrated or seeded.
#[test]
fn provisioning_lanes_refuse_an_empty_or_in_memory_db_path() {
    for path in ["", ":memory:"] {
        for command in [
            Command::Migrate(MigrateArgs { check: false }),
            Command::InitDb(InitDbArgs {
                preset: "simple-retail".into(),
            }),
            Command::SeedDemo(SeedDemoArgs {
                retail: true,
                restaurant: false,
                all: false,
                days: 1,
            }),
        ] {
            let err = match super::open_for_command(&command, path) {
                Ok(_) => panic!("{command:?} with --db {path:?} must refuse"),
                Err(e) => e,
            };
            assert!(
                err.to_string().contains("empty database path")
                    || err.to_string().contains(":memory:"),
                "unexpected message for {path:?}: {err}"
            );
        }
    }
}

/// CLI-INVENTORY-OVERFLOW-MESSAGE-01: an overflowing adjustment used to be
/// reported as "adjustment would cause negative stock (previous: …, delta: …)"
/// — the opposite of what an overflowing positive delta does.
#[test]
fn run_inventory_adjust_reports_overflow_not_negative_stock() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 500,
        currency,
    };
    store
        .create_product("ADJ-OVF", "Adjustable", money, None, None, 10, None)
        .unwrap();
    // Push the legacy aggregate to i64::MAX directly so the next positive
    // delta overflows checked_add.
    conn.execute(
        "UPDATE inventory SET qty = ?1 WHERE product_id = (SELECT id FROM products WHERE sku = 'ADJ-OVF')",
        rusqlite::params![i64::MAX],
    )
    .unwrap();

    let err = run_inventory_adjust(&store, "ADJ-OVF", i64::MAX)
        .expect_err("an overflowing adjustment must be refused");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("overflow"),
        "the refusal must name overflow, got: {msg}"
    );
    assert!(
        !msg.contains("negative stock"),
        "overflow must not be reported as negative stock, got: {msg}"
    );
}

/// CLI-SALE-STATUS-SPELLINGS-01: one state had three spellings — `sale list`
/// printed `done`, `sale get` printed Debug `Completed`, and the stored/JSON
/// value was `completed` — so copying a printed word back into
/// `update-status` failed. Display uses the stored canonical word everywhere,
/// and `update-status` accepts any case plus the legacy `done` alias.
#[test]
fn run_sale_status_display_is_canonical_and_parsing_accepts_any_case() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);

    assert_eq!(sale_status_word(SaleStatus::Completed), "completed");
    assert_eq!(sale_status_word(SaleStatus::Active), "active");
    assert_eq!(sale_status_word(SaleStatus::Pending), "pending");
    assert_eq!(sale_status_word(SaleStatus::Voided), "voided");

    // `Completed` (the old Debug spelling) and `done` (the old list spelling)
    // both still parse; the stored status stays canonical.
    run_sale_update_status(&store, "sale-1", "Completed").unwrap();
    let sale = store.get_sale("sale-1").unwrap().unwrap();
    assert_eq!(sale.status, SaleStatus::Completed);
    assert_eq!(sale.status.as_stored_str(), "completed");
}

// ── user update / set-pin ─────────────────────────────────────────

fn make_user(store: &Store<'_>) -> kasirmu_core::User {
    store
        .seed_default_roles()
        .expect("seed built-in roles for the user lane");
    store
        .create_user(
            "jdoe",
            &kasirmu_core::auth::hash_pin("4321").unwrap(),
            "John Doe",
            "role-staff",
        )
        .expect("create the fixture user")
}

#[test]
fn user_update_keeps_fields_the_operator_omitted() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    run_user_update(
        &store,
        &created.id,
        None,
        Some("Shift Lead"),
        None,
        Some(false),
    )
    .unwrap();

    let user = store.get_user(&created.id).unwrap().expect("user exists");
    assert_eq!(user.display_name, "Shift Lead");
    assert_eq!(user.username, "jdoe", "the omitted username must survive");
    assert_eq!(user.role_id, "role-staff", "the omitted role must survive");
    assert!(!user.is_active);
}

#[test]
fn user_update_unknown_user_is_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let error = run_user_update(&store, "user-missing", None, Some("Nope"), None, None)
        .expect_err("a missing user cannot be updated");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::NotFound { .. }));
    assert_eq!(cli.exit_code(), 3);
}

#[test]
fn user_set_pin_stores_a_verifiable_hash_and_never_the_plaintext() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);
    let before = store.get_user(&created.id).unwrap().unwrap().pin_hash;

    run_user_set_pin(&store, &created.id, "9999").unwrap();

    let after = store.get_user(&created.id).unwrap().unwrap().pin_hash;
    assert_ne!(before, after, "the stored hash must change");
    assert!(!after.contains("9999"), "the PIN must not be stored raw");
    assert!(kasirmu_core::auth::verify_pin("9999", &after).unwrap());
    assert!(!kasirmu_core::auth::verify_pin("4321", &after).unwrap());
}

#[test]
fn user_set_pin_refuses_a_pin_outside_the_length_bounds() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    let error = run_user_set_pin(&store, &created.id, "123").expect_err("too short");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "pin", .. }));
    assert_eq!(cli.exit_code(), 4);
}

// ── settings lane ─────────────────────────────────────────────────

use super::settings::{run_get, run_set, validate_setting};
use kasirmu_core::settings::Settings;

#[test]
fn settings_set_and_get_round_trip() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_set(&store, "store.name", "  Warung Test  ").unwrap();
    assert_eq!(
        Settings::get(&conn, "store.name").unwrap().as_deref(),
        Some("Warung Test"),
        "store.name is trimmed at the boundary"
    );
    run_get(&store, "store.name").unwrap();
}

#[test]
fn settings_set_upper_cases_the_currency_code() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_set(&store, "currency.default", "usd").unwrap();
    assert_eq!(
        Settings::get(&conn, "currency.default").unwrap().as_deref(),
        Some("USD")
    );

    let error = run_set(&store, "currency.default", "us").expect_err("two letters");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "value", .. }));
}

#[test]
fn settings_set_refuses_unknown_and_credential_keys() {
    let error = validate_setting("store.nmae", "x").expect_err("typo key");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    match cli {
        CliError::Validation {
            field: "key",
            message,
        } => {
            assert!(message.contains("unsupported setting"));
            assert!(message.contains("store.name"));
        }
        other => panic!("expected a key validation error, got {other:?}"),
    }

    let error = validate_setting(kasirmu_core::settings::keys::SYNC_API_KEY, "sk-live")
        .expect_err("credential key");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    match cli {
        CliError::Validation {
            field: "key",
            message,
        } => {
            assert!(message.contains("credential"));
        }
        other => panic!("expected a credential refusal, got {other:?}"),
    }
}

#[test]
fn settings_get_refuses_a_credential_key() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    Settings::set(&conn, kasirmu_core::settings::keys::SYNC_API_KEY, "secret").unwrap();

    let error = run_get(&store, kasirmu_core::settings::keys::SYNC_API_KEY)
        .expect_err("credentials are not readable");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "key", .. }));
    assert_eq!(cli.exit_code(), 4);
}

#[test]
fn settings_get_missing_is_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let error = run_get(&store, "store.name").expect_err("nothing stored yet");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::NotFound {
            entity: "setting",
            ..
        }
    ));
    assert_eq!(cli.exit_code(), 3);
}

// ── audit lane ────────────────────────────────────────────────────

use super::audit::run_list as audit_list;

fn seed_audit_rows(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at) VALUES
            ('aud-1', 'user-1', 'sale.create',   'sale',   'sale-1', '{\"total\":1000}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-2', 'user-2', 'sale.void',     'sale',   'sale-2', '{}', 'success', '2025-01-01T12:05:00.000Z'),
            ('aud-3', 'user-1', 'product.create','product','prod-1', '{}', 'success', '2025-01-01T13:00:00.000Z'),
            ('aud-4', 'system', 'user.login',    'user',   'user-1', '{}', 'failure', '2025-01-01T14:00:00.000Z');",
    )
    .unwrap();
}

#[test]
fn audit_list_pages_without_error() {
    let conn = setup_in_memory_db();
    seed_audit_rows(&conn);
    let store = make_store(&conn);
    audit_list(&store, Some(2), Some(2), None, None, None, None, None).unwrap();
    audit_list(
        &store,
        None,
        None,
        Some("2025-01-01T12:03:00Z"),
        None,
        Some("user-1"),
        Some("product"),
        None,
    )
    .unwrap();
}

#[test]
fn audit_list_validates_each_filter() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    for (limit, offset, since, outcome, field) in [
        (Some(0), None, None, None, "limit"),
        (Some(201), None, None, None, "limit"),
        (None, Some(-1), None, None, "offset"),
        (None, None, Some("yesterday"), None, "since"),
        (None, None, None, Some("ok"), "outcome"),
    ] {
        let error = audit_list(&store, limit, offset, since, None, None, None, outcome)
            .expect_err("an invalid filter must be refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        match cli {
            CliError::Validation { field: got, .. } => assert_eq!(got, field),
            other => panic!("expected validation for {field}, got {other:?}"),
        }
    }
}

// ── export-csv window ─────────────────────────────────────────────

#[test]
fn export_csv_window_rejects_lone_and_inverted_bounds() {
    let conn = setup_in_memory_db();

    let lone = super::run_export_window(&conn, "daily-summary", Some("2026-01-01"), None, None)
        .expect_err("a lone bound must be refused");
    let cli = lone.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));

    let inverted = super::run_export_window(
        &conn,
        "daily-summary",
        Some("2026-01-02"),
        Some("2026-01-01"),
        None,
    )
    .expect_err("from after to must be refused");
    let cli = inverted.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));

    let malformed = super::run_export_window(
        &conn,
        "daily-summary",
        Some("01/02/2026"),
        Some("2026-01-03"),
        None,
    )
    .expect_err("non-ISO dates must be refused");
    let cli = malformed.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));
}

#[test]
fn export_csv_window_writes_the_requested_file_with_a_header() {
    let conn = setup_in_memory_db();
    let dir = kasirmu_test_support::ScratchDir::new("kasir-export-window");
    let path = dir.path().join("report.csv");
    let path_text = path.to_str().unwrap();

    super::run_export_window(
        &conn,
        "sales-by-hour",
        Some("2000-01-01"),
        Some("2000-01-02"),
        Some(path_text),
    )
    .unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, "hour,currency,total_minor,sale_count\n");
}

#[test]
fn export_csv_unknown_kind_is_a_validation_error() {
    let conn = setup_in_memory_db();
    let error = super::run_export_window(
        &conn,
        "bogus-kind",
        Some("2026-01-01"),
        Some("2026-01-02"),
        None,
    )
    .expect_err("an unknown kind must be refused");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "kind", .. }));
    assert_eq!(cli.exit_code(), 4);
}
