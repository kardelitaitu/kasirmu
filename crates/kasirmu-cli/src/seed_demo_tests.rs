//! Tests for `seed_demo.rs` pure helpers.
//!
//! The full seeder is DB-integration heavy (raw INSERT loops over
//! migrated SQLite), so these tests pin the extractable pure logic:
//! payment-method threshold boundaries and the per-store filename
//! matcher.

use super::*;

/* ── retail_payment_method thresholds ────────────────────────────── */

#[test]
fn retail_payment_method_boundaries() {
    // 45% cash: rolls 0..=44.
    assert_eq!(retail_payment_method(0), "cash");
    assert_eq!(retail_payment_method(44), "cash");
    // 30% QRIS: rolls 45..=74.
    assert_eq!(retail_payment_method(45), "qris");
    assert_eq!(retail_payment_method(74), "qris");
    // 20% debit: rolls 75..=94.
    assert_eq!(retail_payment_method(75), "debit");
    assert_eq!(retail_payment_method(94), "debit");
    // 5% split: rolls 95..=99.
    assert_eq!(retail_payment_method(95), "split");
    assert_eq!(retail_payment_method(99), "split");
}

#[test]
fn retail_payment_method_is_total_over_0_99() {
    let mut seen = std::collections::HashSet::new();
    for roll in 0..100 {
        seen.insert(retail_payment_method(roll));
    }
    assert_eq!(
        seen,
        ["cash", "qris", "debit", "split"].into_iter().collect(),
        "every bucket must be reachable in 0..100"
    );
}

/* ── restaurant_payment_method thresholds ────────────────────────── */

#[test]
fn restaurant_payment_method_boundaries() {
    // 40% cash: rolls 0..=39.
    assert_eq!(restaurant_payment_method(0), "cash");
    assert_eq!(restaurant_payment_method(39), "cash");
    // 30% QRIS: rolls 40..=69.
    assert_eq!(restaurant_payment_method(40), "qris");
    assert_eq!(restaurant_payment_method(69), "qris");
    // 20% debit: rolls 70..=89.
    assert_eq!(restaurant_payment_method(70), "debit");
    assert_eq!(restaurant_payment_method(89), "debit");
    // 10% split: rolls 90..=99.
    assert_eq!(restaurant_payment_method(90), "split");
    assert_eq!(restaurant_payment_method(99), "split");
}

#[test]
fn restaurant_payment_method_is_total_over_0_99() {
    let mut seen = std::collections::HashSet::new();
    for roll in 0..100 {
        seen.insert(restaurant_payment_method(roll));
    }
    assert_eq!(
        seen,
        ["cash", "qris", "debit", "split"].into_iter().collect(),
        "every bucket must be reachable in 0..100"
    );
}

#[test]
fn retail_and_restaurant_distributions_differ() {
    // The retail split bucket starts later (95 vs 90) — the two seeder
    // profiles must not have silently converged.
    assert_ne!(
        retail_payment_method(90),
        restaurant_payment_method(90),
        "retail roll 90 is still debit; restaurant roll 90 is split"
    );
    assert_eq!(retail_payment_method(94), "debit");
    assert_eq!(restaurant_payment_method(94), "split");
}

/* ── is_store_db_filename ────────────────────────────────────────── */

#[test]
fn store_db_filename_matcher() {
    assert!(is_store_db_filename("store-abc.sqlite"));
    assert!(is_store_db_filename("store-1.sqlite"));
    assert!(is_store_db_filename("store-branch-02.sqlite"));
}

#[test]
fn store_db_filename_rejects_non_matches() {
    assert!(
        !is_store_db_filename("kasir.db"),
        "main db is not a store db"
    );
    assert!(
        !is_store_db_filename("products.sqlite"),
        "missing store- prefix"
    );
    assert!(!is_store_db_filename("store-abc.db"), "wrong extension");
    // The prefix must anchor at the start: a foreign file that merely
    // contains the marker would otherwise be migrated and seeded by the
    // per-store loop (mutation survivor: starts_with -> contains).
    assert!(
        !is_store_db_filename("xstore-abc.sqlite"),
        "prefix not anchored"
    );
    assert!(
        !is_store_db_filename("my-store-abc.sqlite"),
        "prefix not anchored"
    );
    assert!(!is_store_db_filename(""), "empty name");
}

#[test]
fn store_db_filename_excludes_wal_and_shm() {
    assert!(!is_store_db_filename("store-abc.sqlite-wal"));
    assert!(!is_store_db_filename("store-abc.sqlite-shm"));
    // The exact file (with .sqlite suffix) still matches — the WAL/SHM
    // siblings end with -wal/-shm AFTER the .sqlite extension.
    assert!(is_store_db_filename("store-abc.sqlite"));
}

/* ── the seeder is one transaction ─────────────────────────────────── */

/// A refused write halfway through the seed must leave NOTHING behind.
///
/// The seeder runs ~10k raw INSERTs on a demo database; before this test
/// the two seed functions wrote in autocommit, so a failure on the nth
/// row kept every row before it and produced a half-seeded database that
/// looks populated (categories, products, some sales) while the sale
/// graph is inconsistent. AGENTS.md requires SQLite writes inside a
/// rusqlite transaction.
fn assert_seed_is_atomic(seed: fn(&Connection, u32) -> Result<()>, trigger: &str) {
    let mut conn = Connection::open_in_memory().expect("in-memory demo db");
    kasirmu_core::migrations::run(&mut conn).expect("migrate the demo db");
    conn.execute_batch(trigger)
        .expect("install the refusal trigger");

    let err = seed(&conn, 1).expect_err("a refused write must fail the seed");
    assert!(
        !format!("{err}").is_empty(),
        "the seed must report the refused write, got an empty error"
    );

    for table in [
        "categories",
        "products",
        "customers",
        "inventory",
        "sales",
        "sale_lines",
        "payments",
    ] {
        let rows: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap_or_else(|e| panic!("counting {table}: {e}"));
        assert_eq!(
            rows, 0,
            "{table} kept {rows} rows from a seed that failed — the seeder is not atomic"
        );
    }
}

#[test]
fn seed_retail_is_one_transaction() {
    assert_seed_is_atomic(
        seed_retail,
        "CREATE TRIGGER seed_demo_refuse_payment BEFORE INSERT ON payments BEGIN SELECT RAISE(ABORT, 'seeded payment refused'); END;",
    );
}

#[test]
fn seed_restaurant_is_one_transaction() {
    assert_seed_is_atomic(
        seed_restaurant,
        "CREATE TRIGGER seed_demo_refuse_payment BEFORE INSERT ON payments BEGIN SELECT RAISE(ABORT, 'seeded payment refused'); END;",
    );
}

/* ── the seeder can actually finish ─────────────────────────────────── */

/// Every method the schema allows on `payments.method`
/// (crates/kasirmu-core/migrations/20261107_payments_gift_card_method.sql).
const PAYMENT_METHODS: &[&str] = &[
    "cash",
    "card",
    "card_debit",
    "card_credit",
    "qris_manual",
    "qris",
    "bank_transfer",
    "ewallet",
    "open_bill",
    "credit",
    "pay_later",
    "gift_card",
    "other",
];

/// Seed a fresh migrated DB the way `run_seed_demo` does (FKs off during the
/// bulk insert) and assert the slice finished with schema-valid tenders.
fn assert_seed_finishes_and_tenders_balance(seed: fn(&Connection, u32) -> Result<()>) {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("seed-happy.db");
    let mut conn = Connection::open(&path).expect("open seeded db");
    kasirmu_core::migrations::run(&mut conn).expect("migrate");
    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("relax fks during bulk seed");

    seed(&conn, 1).expect("the demo seeder must be able to finish a one-day slice");

    let payments: i64 = conn
        .query_row("SELECT COUNT(*) FROM payments", [], |r| r.get(0))
        .unwrap();
    assert!(
        payments > 0,
        "a one-day slice must record at least one payment"
    );

    let mut stmt = conn
        .prepare("SELECT method, amount_minor FROM payments")
        .unwrap();
    let rows: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let mut tendered: i64 = 0;
    for (method, amount) in &rows {
        assert!(
            PAYMENT_METHODS.contains(&method.as_str()),
            "payments.method = {method:?} is not in the schema CHECK"
        );
        tendered += amount;
    }

    let completed_total: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(total_minor), 0) FROM sales WHERE status = 'completed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        tendered, completed_total,
        "the tenders recorded for completed sales must sum to their totals"
    );
}

#[test]
fn seed_retail_finishes_with_schema_valid_tenders() {
    assert_seed_finishes_and_tenders_balance(seed_retail);
}

#[test]
fn seed_restaurant_finishes_with_schema_valid_tenders() {
    assert_seed_finishes_and_tenders_balance(seed_restaurant);
}

/* ── CLI-SEED-SALE-SUBTOTAL-ZERO-01: the demo sales INSERT left
 *    `subtotal_minor` at its column DEFAULT 0 while the lines it just wrote
 *    summed to `total_minor`. `kasir sale list --format json` and `sale get`
 *    reported `"subtotal": 0` against a real total, and the desktop Sales
 *    History showed "Subtotal: 0" for every seeded sale. */

fn assert_seeded_sales_carry_their_subtotal(seed: fn(&Connection, u32) -> Result<()>) {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("seed-subtotal.db");
    let mut conn = Connection::open(&path).expect("open seeded db");
    kasirmu_core::migrations::run(&mut conn).expect("migrate");
    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("relax fks during bulk seed");

    seed(&conn, 1).expect("the demo seeder must be able to finish a one-day slice");

    let mut stmt = conn
        .prepare(
            "SELECT s.id, s.total_minor, s.subtotal_minor,
                    COALESCE(SUM(l.line_minor), 0)
             FROM sales s LEFT JOIN sale_lines l ON l.sale_id = s.id
             GROUP BY s.id",
        )
        .unwrap();
    let rows: Vec<(String, i64, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(!rows.is_empty(), "the seeder must create demo sales");
    for (id, total, subtotal, lines) in &rows {
        assert_eq!(
            subtotal, lines,
            "sale {id}: subtotal_minor must equal the sum of its demo lines ({lines}), not the column default"
        );
        assert_eq!(
            total, subtotal,
            "sale {id}: demo sales carry no tax, so total_minor must equal subtotal_minor"
        );
    }
}

#[test]
fn seed_retail_sales_carry_a_subtotal_matching_their_total() {
    assert_seeded_sales_carry_their_subtotal(seed_retail);
}

#[test]
fn seed_restaurant_sales_carry_a_subtotal_matching_their_total() {
    assert_seeded_sales_carry_their_subtotal(seed_restaurant);
}

/* ── demo_tender_rows ───────────────────────────────────────────────── */

#[test]
fn demo_tender_rows_speaks_the_payments_check_vocabulary() {
    for classifier in ["cash", "qris", "debit", "split", ""] {
        for total in [0i64, 1, 2, 7, 123_456] {
            let rows = demo_tender_rows(classifier, total);
            assert!(!rows.is_empty(), "{classifier}/{total} produced no tender");
            let sum: i64 = rows.iter().map(|(_, amount)| *amount).sum();
            assert_eq!(
                sum, total,
                "{classifier}/{total} tenders must sum to the total"
            );
            for (method, amount) in rows {
                assert!(
                    PAYMENT_METHODS.contains(&method),
                    "{classifier} maps to {method:?}, which payments.method rejects"
                );
                assert!(amount >= 0, "{classifier}/{total} wrote a negative tender");
            }
        }
    }
}

#[test]
fn demo_tender_rows_splits_a_split_sale_in_two() {
    assert_eq!(
        demo_tender_rows("split", 10_001),
        vec![("cash", 5_000), ("card_debit", 5_001)],
        "an odd total must not lose the odd minor unit"
    );
    assert_eq!(
        demo_tender_rows("split", 1),
        vec![("cash", 1)],
        "a one-minor-unit total cannot carry two non-zero tenders"
    );
}

/* ── per-store directory resolution and read errors ─────────────────── */

/// A directory that cannot be read is not an empty directory.
///
/// `seed_store_databases` read `db_dir` with `if let Ok(dir) = read_dir(..)`,
/// so an unreadable directory (permissions, wrong path) looked the same as
/// "no store-*.sqlite files here": the per-store loop was skipped, the command
/// printed its no-files note, and still exited 0 with `Done.`.
#[test]
fn seed_demo_without_a_slice_refuses_and_writes_nothing() {
    // CLI-SEED-DEMO-NO-SLICE-01: a bare `seed-demo` printed "No slice
    // selected", still migrated the store, wrote the opening-stock ledger and
    // exited 0 — setup-dev.ps1 then reported "Demo data loaded".
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("no-slice.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    // A pre-existing inventory row that the old code would have turned into
    // an opening-stock movement.
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('p1','COFFEE','Coffee',350,'USD','retail');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 7, '2026-12-22T00:00:00.000Z');",
    )
    .unwrap();
    let args = SeedDemoArgs {
        retail: false,
        restaurant: false,
        all: false,
        days: 1,
    };

    let err = run_seed_demo(&conn, &args).expect_err("no slice must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("--retail") && rendered.contains("--all"),
        "the refusal must name the slices: {rendered}"
    );
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements, 0, "a refused run must write no opening ledger");
    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    assert_eq!(products, 1, "the store must be untouched");
}

/// CLI-SEED-DEMO-FOREIGN-FILE-01: `seed-demo` used to run migrations on
/// whatever SQLite file `--db` named. A foreign file with a `settings` table
/// migrated 131 kasir tables into it and then died with
/// `recording the demo store's currency default / no such column: updated_at`;
/// one with a `products` table died inside migration SQL with `no such column:
/// category_id in CREATE INDEX …`. It now refuses a non-empty non-kasir file
/// before migrating, seeding or writing anything.
#[test]
fn seed_demo_refuses_a_foreign_settings_table_store() {
    let dir = kasirmu_test_support::tempdir();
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
    let conn = Connection::open(&path).unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };

    let err = run_seed_demo(&conn, &args).expect_err("seed-demo must refuse a foreign store");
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

    // The file is untouched: only the two foreign tables exist (no migration
    // ran), the foreign row is intact, and nothing was seeded.
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 2, "the refused seed-demo must create no table");
    let name: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Other App");
}

#[test]
fn seed_store_databases_propagates_a_directory_read_failure() {
    let dir = kasirmu_test_support::tempdir();
    let not_a_dir = dir.path().join("store-dir-is-a-file");
    std::fs::write(&not_a_dir, b"not a directory").unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };

    let err = seed_store_databases(&not_a_dir, &args, "unused-main.db")
        .expect_err("an unreadable per-store directory must fail the seed");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("store-dir-is-a-file"),
        "the error must name the directory: {rendered}"
    );
}

/// A bare `--db kasir.db` has an EMPTY parent, not the current directory.
///
/// `Path::new("kasir.db").parent()` is `Some("")`, so the old
/// `.parent().unwrap_or(".")` left `db_dir` empty and `read_dir("")` failed
/// (silently, see above): per-store `store-*.sqlite` databases beside a bare
/// relative `--db` were never seeded.
#[test]
fn store_db_directory_resolves_a_bare_filename_to_the_current_directory() {
    use std::path::PathBuf;

    assert_eq!(store_db_directory("kasir.db"), PathBuf::from("."));
    assert_eq!(store_db_directory("var/kasir.db"), PathBuf::from("var"));
    assert_eq!(store_db_directory("/data/kasir.db"), PathBuf::from("/data"));
}

// ── DEMO-SEED-NO-OPENING-LEDGER-01: a demo store carried inventory rows and
//    sales but no ledger and no summary, so the stock-variance report could
//    never see anything on it.

#[test]
fn opening_stock_baseline_makes_the_ledger_and_summary_agree() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('p1','COFFEE','Coffee',350,'USD','retail');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 7, '2026-12-22T00:00:00.000Z');",
    )
    .unwrap();

    let seeded = super::seed_opening_stock_baseline(&conn).unwrap();
    assert_eq!(seeded, 1);

    let (delta, reason): (i64, String) = conn
        .query_row(
            "SELECT delta, reason FROM stock_movements WHERE item_id = 'p1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(delta, 7);
    assert_eq!(reason, "demo-opening-stock");

    let summary: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'p1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(summary, 7);

    let store = kasirmu_core::db::Store::new(&conn);
    assert!(
        store.stock_variance_report(1, 100).unwrap().is_empty(),
        "the opening balance must leave ledger and summary in agreement"
    );

    // Idempotent: a second run must not double the opening balance.
    assert_eq!(super::seed_opening_stock_baseline(&conn).unwrap(), 0);
}

// ── CLI-SEED-DEMO-RERUN-FK-01: re-running seed-demo on an already seeded
//    store used to write inventory rows against a freshly generated product id
//    that `INSERT OR IGNORE` had not inserted, then fail with
//    `FOREIGN KEY constraint failed` in the opening-stock pass.

#[test]
fn seed_demo_can_be_run_twice_without_orphan_inventory_or_fk_failure() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("rerun.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };

    // FK enforcement ON, exactly as the opening-stock pass runs after a seed.
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    run_seed_demo(&conn, &args).expect("first seed-demo run must succeed");
    let first_products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    let first_inventory: i64 = conn
        .query_row("SELECT COUNT(*) FROM inventory", [], |r| r.get(0))
        .unwrap();
    let first_customers: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(first_products, 35);
    assert_eq!(first_inventory, 35);
    assert_eq!(first_customers, 30);

    let second = run_seed_demo(&conn, &args);
    assert!(
        second.is_ok(),
        "a second seed-demo run must not fail with a foreign-key error: {second:?}"
    );

    let second_products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    let second_inventory: i64 = conn
        .query_row("SELECT COUNT(*) FROM inventory", [], |r| r.get(0))
        .unwrap();
    let second_customers: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(second_products, 35, "products must be reused, not appended");
    assert_eq!(
        second_inventory, 35,
        "inventory must not gain rows for duplicate products"
    );
    assert_eq!(
        second_customers, 30,
        "customers must be reused by email, not appended"
    );

    let orphan_inventory: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory WHERE product_id NOT IN (SELECT id FROM products)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        orphan_inventory, 0,
        "no inventory row may reference a missing product"
    );

    // The opening ledger is idempotent: one movement per stocked product.
    let movements: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE reason = 'demo-opening-stock'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(movements, 35);

    // The second run's sales still had valid product_ids/customer_ids to draw
    // from (the random selection must not have panicked on an empty vector).
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert!(sales > 0);
}

#[test]
fn seed_demo_refuses_zero_days_and_writes_nothing() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("zero-days.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 0,
    };

    let err = run_seed_demo(&conn, &args).expect_err("--days 0 must be refused");
    assert!(
        err.to_string().contains("--days must be at least 1"),
        "unexpected message: {err}"
    );

    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        products, 0,
        "nothing may be seeded when zero days is refused"
    );
    assert_eq!(sales, 0);
}

/* ── restaurant menu items carry the restaurant product type ────────── */

/// `seed_restaurant` used to write `product_type = 'retail'` for every menu
/// item. `ProductType::tracks_inventory()` is true only for Retail, so a
/// restaurant menu item — which has no `inventory` row (the seeder writes
/// none for the menu) — read as `Stock: (no inventory)` and `is_in_stock()`
/// required ledger stock that a restaurant item is prepared to order without.
/// A restaurant demo must label its menu items `restaurant`.
#[test]
fn seed_restaurant_marks_its_menu_items_as_restaurant_products() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("seed-restaurant-type.db");
    let mut conn = Connection::open(&path).expect("open seeded db");
    kasirmu_core::migrations::run(&mut conn).expect("migrate");
    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("relax fks during bulk seed");

    seed_restaurant(&conn, 1).expect("the restaurant demo seeder must finish");

    let mut stmt = conn
        .prepare("SELECT sku, product_type FROM products ORDER BY sku")
        .expect("read seeded menu types");
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("query seeded menu types")
        .map(|r| r.expect("row"))
        .collect();
    assert!(
        !rows.is_empty(),
        "the restaurant seeder wrote no menu items"
    );
    for (sku, product_type) in &rows {
        assert_eq!(
            product_type, "restaurant",
            "{sku} is a restaurant menu item and must carry product_type 'restaurant', not {product_type:?}"
        );
    }

    // The retail slice keeps its own type — the two presets must not blur.
    let path = dir.path().join("seed-retail-type.db");
    let mut conn = Connection::open(&path).expect("open seeded db");
    kasirmu_core::migrations::run(&mut conn).expect("migrate");
    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("relax fks during bulk seed");
    seed_retail(&conn, 1).expect("the retail demo seeder must finish");
    let retail_types: Vec<String> = conn
        .prepare("SELECT DISTINCT product_type FROM products")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        retail_types,
        vec!["retail".to_owned()],
        "the retail slice must stay retail"
    );
}

// ── CLI-SEED-CUSTOMER-SPEND-01: `seed_retail` links 40% of its sales to a
//    demo customer (and always to a completed or pending status), but never
//    accrued the completed sale totals into `customers.total_spent_minor`.
//    `kasir customer get` then printed `Spent: 0 IDR` for a customer who had
//    attributed completed sales — the column the CRM/loyalty lanes read.

#[test]
fn seed_demo_records_customer_lifetime_spend_from_completed_sales() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("customer-spend.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    run_seed_demo(&conn, &args).expect("the retail demo seeder must succeed");

    let mut stmt = conn
        .prepare(
            "SELECT c.id,
                    COALESCE((SELECT SUM(s.total_minor) FROM sales s
                              WHERE s.customer_id = c.id AND s.status = 'completed'), 0),
                    c.total_spent_minor
             FROM customers c",
        )
        .unwrap();
    let rows: Vec<(String, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(!rows.is_empty(), "the seeder must create demo customers");
    let mut attributed = 0i64;
    for (id, expected, stored) in &rows {
        attributed += expected;
        assert_eq!(
            stored, expected,
            "customer {id} total_spent_minor must equal the completed sales attributed to it"
        );
    }
    assert!(
        attributed > 0,
        "the one-day demo seed must attribute at least one completed sale to a customer"
    );
}

// ── CLI-SEED-DEMO-CURRENCY-DEFAULT-01: every demo row is written as IDR
//    (products, customers, sales, sale_lines, payments), but the seeder wrote
//    NO settings row, so `currency.default` stayed unset in a freshly migrated
//    store. The CLI lanes that now honour the store default (product create,
//    customer create) then fell back to USD inside a demo store, pricing new
//    products 100x off against the IDR demo catalogue. The seeder must record
//    the currency its data is actually in.

#[test]
fn seed_demo_records_the_idr_currency_its_data_is_written_in() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("demo-currency.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn).unwrap(),
        None,
        "precondition: a freshly migrated store has no currency.default"
    );
    run_seed_demo(&conn, &args).expect("the retail demo seeder must succeed");

    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn)
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "seed-demo writes IDR rows, so the store default must be IDR — otherwise CLI \
         product/customer create silently falls back to USD in the demo store"
    );
    // And the rows really are IDR.
    let non_idr: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM products WHERE currency <> 'IDR') + \
                    (SELECT COUNT(*) FROM customers WHERE currency <> 'IDR') + \
                    (SELECT COUNT(*) FROM sales WHERE currency <> 'IDR')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(non_idr, 0, "every seeded money row must be IDR");
}

#[test]
fn seed_demo_does_not_overwrite_a_currency_default_the_store_already_has() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("demo-currency-existing.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::Settings::set_default_currency(&conn, "SGD").unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    run_seed_demo(&conn, &args).expect("the retail demo seeder must succeed");
    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn)
            .unwrap()
            .as_deref(),
        Some("SGD"),
        "an operator's configured currency.default must not be clobbered by seed-demo"
    );
}

// ── CLI-SEED-STORE-NO-OPENING-LEDGER-01: seed-demo documented a per-store
//    `stock-*.sqlite` copy, but the opening-stock baseline ran only on the
//    main DB, so the copied per-store databases had `inventory` rows with
//    no stock_summary and no stock_movements — a vacuous variance report
//    and phantom variance after the first sale there.

#[test]
fn seeded_per_store_database_carries_the_opening_stock_ledger() {
    let dir = kasirmu_test_support::tempdir();
    let main_path = dir.path().join("main.db");
    let mut conn = Connection::open(&main_path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();

    // The app creates per-store databases lazily; one already exists beside
    // the main DB before the demo seed runs (the documented seed-demo flow
    // says: run again after opening a workspace to populate them).
    let store_path = dir.path().join("store-demo.sqlite");
    let mut store_conn = Connection::open(&store_path).unwrap();
    kasirmu_core::migrations::run(&mut store_conn).unwrap();
    drop(store_conn);

    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    run_seed_demo(&conn, &args).expect("seed-demo must succeed");

    let store = Connection::open(&store_path).unwrap();
    let inventory: i64 = store
        .query_row("SELECT COUNT(*) FROM inventory WHERE qty <> 0", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        inventory, 35,
        "the reference copy carries 35 stocked products"
    );
    let summary: i64 = store
        .query_row("SELECT COUNT(*) FROM stock_summary", [], |r| r.get(0))
        .unwrap();
    let movements: i64 = store
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        (summary, movements),
        (35, 35),
        "the per-store DB must carry the same opening-stock baseline as the main DB"
    );
    let variance = kasirmu_core::db::Store::new(&store)
        .stock_variance_report(1, 100)
        .unwrap();
    assert!(
        variance.is_empty(),
        "the per-store variance report must be clean over real pairs: {variance:?}"
    );
}

/* ── CLI-SEED-DEMO-FOREIGN-PER-STORE-01: a foreign store-*.sqlite beside the
main DB was migrated and "seeded" with exit 0 ── */

/// `seed_store_databases` opens every `store-*.sqlite` in the main DB's
/// directory and runs the full migration chain on it. The main-file guard in
/// `run_seed_demo` never looked at those files: a foreign SQLite file that
/// merely shared the naming pattern had 132 kasir tables migrated into it and
/// `seed-demo` printed Done and exited 0. It must be refused before the main
/// DB is migrated or seeded, so a refused run writes nothing anywhere.
#[test]
fn seed_demo_refuses_a_foreign_per_store_database_and_writes_nothing() {
    let dir = kasirmu_test_support::tempdir();
    let main_path = dir.path().join("main.db");
    let conn = Connection::open(&main_path).unwrap();
    // Deliberately leave the main DB unmigrated: the refusal must happen
    // before the main DB is migrated too.
    let foreign_path = dir.path().join("store-foreign.sqlite");
    {
        let foreign = Connection::open(&foreign_path).unwrap();
        foreign
            .execute_batch(
                "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
                 INSERT INTO settings VALUES ('store.name', 'Other App');
                 CREATE TABLE t(x TEXT);",
            )
            .unwrap();
    }

    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    let err = run_seed_demo(&conn, &args).expect_err("a foreign per-store DB must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("per-store database")
            && rendered.contains("not a kasir.mu store")
            && rendered.contains("missing core table(s)"),
        "the refusal must name the real problem: {rendered}"
    );
    assert!(
        rendered.contains("store-foreign.sqlite"),
        "the refusal must name the foreign file: {rendered}"
    );
    assert!(
        !rendered.contains("no such column") && !rendered.contains("no such table"),
        "the raw SQL chain must not be what the operator sees: {rendered}"
    );

    // Nothing was written: the foreign file still has its two tables and no
    // kasir tables, and the main DB was not migrated or seeded.
    let foreign = Connection::open(&foreign_path).unwrap();
    let foreign_tables: i64 = foreign
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        foreign_tables, 2,
        "the foreign per-store file must be untouched"
    );
    let main_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        main_tables, 0,
        "the main DB must not be migrated when a per-store file is refused"
    );
}

/// An unrelated SQLite file whose name does NOT match `store-*.sqlite` is
/// never opened by the per-store loop and must not block a seed.
#[test]
fn seed_demo_ignores_a_foreign_file_not_named_like_a_store() {
    let dir = kasirmu_test_support::tempdir();
    let main_path = dir.path().join("main.db");
    let conn = Connection::open(&main_path).unwrap();
    {
        let foreign = Connection::open(dir.path().join("other.db")).unwrap();
        foreign
            .execute_batch(
                "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
                 INSERT INTO settings VALUES ('x', 'y');",
            )
            .unwrap();
    }
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    run_seed_demo(&conn, &args).expect("an unrelated non-store file must not block seed-demo");
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(tables > 0, "the seed must have migrated the main DB");
}

/* ── CLI-SEED-DEMO-DAYS-OVERFLOW-01: an unbounded --days panicked in chrono ── */

/// `--days 4000000000` is accepted by clap (u32) and `seed_retail` computed
/// `Utc::now() - Duration::days(day_offset)` with chrono's panicking
/// subtraction: the process aborted with "`DateTime - TimeDelta` overflowed"
/// AFTER migrating the database and writing the reference rows, leaving the
/// store half-seeded and the command exiting 101. The window is now bounded
/// before anything is touched.
#[test]
fn seed_demo_refuses_a_days_window_that_would_overflow_and_writes_nothing() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("huge-days.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 4_000_000_000,
    };

    let err = run_seed_demo(&conn, &args).expect_err("an overflowing --days must be refused");
    assert!(
        err.to_string().contains("--days must be at most"),
        "unexpected message: {err}"
    );

    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(products, 0, "nothing may be seeded when days is refused");
    assert_eq!(sales, 0);
}

#[test]
fn seed_days_validation_bounds_the_window_at_both_ends() {
    assert!(validate_seed_days(0).is_err());
    assert!(validate_seed_days(1).is_ok());
    assert!(validate_seed_days(SEED_DEMO_MAX_DAYS).is_ok());
    assert!(validate_seed_days(SEED_DEMO_MAX_DAYS + 1).is_err());
    let err = validate_seed_days(u32::MAX).expect_err("u32::MAX must be refused");
    assert!(err.to_string().contains("3650"), "names the cap: {err}");
}

// ── CLI-SEED-DEMO-FK-LEAK-01: a failed seed left foreign_keys OFF ──

/// `run_seed_demo` relaxes FK checks for the bulk slice and re-enables
/// them only on the success path. A refused write halfway (here a
/// trigger aborting the first payment, the same refusal shape as the
/// atomicity tests above) propagated with `?` and left the caller's
/// connection with FK enforcement OFF, so every later write on that
/// connection silently skipped referential checks. The temporary
/// relaxation must be restored on the failure path too.
#[test]
fn failed_seed_demo_restores_the_callers_foreign_key_setting() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("fk-leak.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TRIGGER seed_demo_refuse_payment BEFORE INSERT ON payments
         BEGIN SELECT RAISE(ABORT, 'seeded payment refused'); END;",
    )
    .unwrap();
    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };

    let err = run_seed_demo(&conn, &args).expect_err("a refused payment must fail the seed");
    assert!(
        format!("{err:#}").contains("seeded payment refused"),
        "the refusal must surface, got: {err:#}"
    );

    let foreign_keys: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        foreign_keys, 1,
        "a failed seed must not leave the caller's connection with FK checks off"
    );
}

// ── restaurant-only dispatch through run_seed_demo ──

/// The restaurant slice is exercised directly (`seed_restaurant`) and
/// through `--all`, but a restaurant-only `run_seed_demo` dispatch was
/// not pinned: a routing slip there would seed the retail catalogue
/// (or nothing) while reporting success. Restaurant-only must seed
/// menu items and sales, and no retail-type products.
#[test]
fn seed_demo_restaurant_only_seeds_no_retail_products() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("restaurant-only.db");
    let mut conn = Connection::open(&path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let args = SeedDemoArgs {
        retail: false,
        restaurant: true,
        all: false,
        days: 1,
    };

    run_seed_demo(&conn, &args).expect("restaurant-only seed-demo must succeed");

    let restaurant_products: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE product_type = 'restaurant'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        restaurant_products > 0,
        "restaurant-only must seed menu items"
    );
    let retail_products: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE product_type = 'retail'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        retail_products, 0,
        "restaurant-only must not seed the retail catalogue"
    );
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert!(sales > 0, "restaurant-only must seed sales history");
}

// ── empty per-store file is a store to populate, not a foreign file ──

/// The per-store preflight refuses a `store-*.sqlite` that already holds
/// tables but is not a kasir.mu store. The other side of that guard was
/// unpinned: a zero-byte file the app (or an operator) created ahead of
/// time has no schema at all, so it must pass preflight and be migrated,
/// reference-copied and ledger-seeded like any other per-store database
/// — not refused as foreign, and not silently skipped while the run
/// reports success.
#[test]
fn seed_demo_populates_an_empty_per_store_file() {
    let dir = kasirmu_test_support::tempdir();
    let main_path = dir.path().join("main.db");
    let conn = Connection::open(&main_path).unwrap();

    let store_path = dir.path().join("store-empty.sqlite");
    std::fs::write(&store_path, b"").unwrap();

    let args = SeedDemoArgs {
        retail: true,
        restaurant: false,
        all: false,
        days: 1,
    };
    run_seed_demo(&conn, &args).expect("an empty per-store file must be populated, not refused");

    let store = Connection::open(&store_path).unwrap();
    let inventory: i64 = store
        .query_row("SELECT COUNT(*) FROM inventory WHERE qty <> 0", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        inventory, 35,
        "the empty per-store file must receive the retail reference copy"
    );
    let movements: i64 = store
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        movements, 35,
        "the empty per-store file must carry the opening-stock ledger"
    );
}

// ── opening-stock baseline is one transaction ────────────────────────

/// The baseline writes a `stock_movements` row AND its `stock_summary`
/// twin per product; the pair only means anything together
/// (`SUM(delta) == summary.qty`). A refused write on either side must
/// roll the whole baseline back — a movement without its summary (or
/// the reverse) is exactly the ledger/summary disagreement the
/// baseline exists to prevent, and a later re-run would skip the
/// product because movement history already exists, cementing it.
fn assert_opening_stock_baseline_is_atomic(trigger: &str, refusal: &str) {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('p1','COFFEE','Coffee',350,'USD','retail'),
                    ('p2','TEA','Tea',300,'USD','retail');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 7, '2026-12-22T00:00:00.000Z'),
                    ('p2', 3, '2026-12-22T00:00:00.000Z');",
    )
    .unwrap();
    conn.execute_batch(trigger).unwrap();

    let err = super::seed_opening_stock_baseline(&conn)
        .expect_err("a refused baseline write must fail the baseline");
    assert!(
        format!("{err:#}").contains(refusal),
        "the refusal must surface: {err:#}"
    );

    for table in ["stock_movements", "stock_summary"] {
        let rows: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            rows, 0,
            "{table} kept {rows} rows from a refused baseline — ledger and summary can now disagree"
        );
    }
}

#[test]
fn opening_stock_baseline_rolls_back_when_the_movement_write_is_refused() {
    assert_opening_stock_baseline_is_atomic(
        "CREATE TRIGGER refuse_movement BEFORE INSERT ON stock_movements
         BEGIN SELECT RAISE(ABORT, 'movement refused'); END;",
        "movement refused",
    );
}

#[test]
fn opening_stock_baseline_rolls_back_when_the_summary_write_is_refused() {
    assert_opening_stock_baseline_is_atomic(
        "CREATE TRIGGER refuse_summary BEFORE INSERT ON stock_summary
         BEGIN SELECT RAISE(ABORT, 'summary refused'); END;",
        "summary refused",
    );
}

// ── reference copy must not silently skip a missing table ────────────

/// `copy_reference_data` read each reference table's columns from the
/// main DB and `continue`d when the list was empty — which is also
/// what `PRAGMA table_info` returns for a table that does not exist.
/// In the real flow the main DB was migrated and seeded immediately
/// before the copy, so a missing reference table means schema drift
/// or corruption; skipping it left the per-store database silently
/// incomplete while seed-demo reported success. The copy must refuse
/// loudly, naming the table, and copy nothing at all.
#[test]
fn copy_reference_data_refuses_a_reference_table_missing_from_the_main_db() {
    let dir = kasirmu_test_support::tempdir();
    let main_path = dir.path().join("main.db");
    {
        let mut main = Connection::open(&main_path).unwrap();
        kasirmu_core::migrations::run(&mut main).unwrap();
        main.execute_batch(
            "INSERT INTO categories (id, name, colour, created_at, updated_at)
                 VALUES ('cat-x','X','#000000','2026-12-22T00:00:00.000Z','2026-12-22T00:00:00.000Z');
             DROP TABLE suppliers;",
        )
        .unwrap();
    }
    let store = kasirmu_core::migrations::fresh_db();

    let err = super::copy_reference_data(main_path.to_str().unwrap(), &store)
        .expect_err("a missing reference table must refuse the copy");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("suppliers") && rendered.contains("main.db"),
        "the refusal must name the missing table and the main DB: {rendered}"
    );

    let categories: i64 = store
        .query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        categories, 0,
        "a refused copy must leave the per-store DB untouched, not half-copied"
    );
}
