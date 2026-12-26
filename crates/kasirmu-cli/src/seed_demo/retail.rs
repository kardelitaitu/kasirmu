//! Retail demo seeder: products, categories, customers and historical sales.
//!
//! Split out of `seed_demo.rs` for size only; the shared helpers, RNG setup and
//! transaction discipline live in the parent and arrive through `use super::*`.

use super::*;

pub(crate) fn retail_payment_method(roll: u32) -> &'static str {
    match roll {
        0..=44 => "cash",
        45..=74 => "qris",
        75..=94 => "debit",
        _ => "split",
    }
}

const RETAIL_PRODUCTS: &[(&str, &str, i64, &str, i64)] = &[
    ("SKU-001", "Beras Premium 5kg", 75000, "cat-grocery", 50),
    ("SKU-002", "Minyak Goreng 2L", 38000, "cat-grocery", 40),
    ("SKU-003", "Gula Pasir 1kg", 16000, "cat-grocery", 60),
    ("SKU-004", "Telur Ayam 10 butir", 28000, "cat-grocery", 30),
    ("SKU-005", "Tepung Terigu 1kg", 12000, "cat-grocery", 45),
    ("SKU-006", "Kopi Sachet 10pcs", 15000, "cat-beverages", 80),
    ("SKU-007", "Teh Celup 25pcs", 8500, "cat-beverages", 70),
    ("SKU-008", "Susu UHT 1L", 22000, "cat-beverages", 35),
    ("SKU-009", "Air Mineral 600ml", 4000, "cat-beverages", 100),
    ("SKU-010", "Minuman Soda 330ml", 8000, "cat-beverages", 90),
    ("SKU-011", "Keripik Kentang 150g", 18000, "cat-snacks", 55),
    ("SKU-012", "Coklat Batang 100g", 25000, "cat-snacks", 40),
    ("SKU-013", "Biskuit Kaleng 200g", 32000, "cat-snacks", 30),
    ("SKU-014", "Kacang Panggang 250g", 22000, "cat-snacks", 35),
    ("SKU-015", "Sabun Mandi 100g", 5500, "cat-household", 120),
    ("SKU-016", "Shampoo 200ml", 18000, "cat-household", 60),
    ("SKU-017", "Pasta Gigi 150g", 15000, "cat-health", 50),
    ("SKU-018", "Sikat Gigi 3pcs", 12000, "cat-health", 65),
    ("SKU-019", "Deterjen 1kg", 20000, "cat-household", 40),
    ("SKU-020", "Pembersih Lantai 1L", 16000, "cat-household", 35),
    ("SKU-021", "Kaos Polos Dewasa", 55000, "cat-apparel", 25),
    ("SKU-022", "Celana Pendek", 75000, "cat-apparel", 20),
    ("SKU-023", "Sandal Jepit", 25000, "cat-apparel", 40),
    ("SKU-024", "Handuk Mandi", 45000, "cat-household", 30),
    ("SKU-025", "Charger HP USB-C", 65000, "cat-electronics", 15),
    ("SKU-026", "Kabel Data 2m", 35000, "cat-electronics", 25),
    ("SKU-027", "Earphone Wired", 45000, "cat-electronics", 20),
    (
        "SKU-028",
        "Powerbank 10000mAh",
        180000,
        "cat-electronics",
        10,
    ),
    ("SKU-029", "Pulpen 5pcs", 12000, "cat-stationery", 80),
    ("SKU-030", "Buku Tulis A5", 8000, "cat-stationery", 100),
    (
        "SKU-031",
        "Kertas HVS A4 100lmbr",
        25000,
        "cat-stationery",
        50,
    ),
    ("SKU-032", "Sticky Notes", 10000, "cat-stationery", 60),
    ("SKU-033", "Botol Minum 750ml", 35000, "cat-household", 35),
    ("SKU-034", "Lilin Aromaterapi", 28000, "cat-household", 20),
    ("SKU-035", "Vitamin C 100mg 30tbl", 35000, "cat-health", 30),
];

/// Seed retail categories and the PPN tax rate + category links.
fn seed_retail_categories(tx: &rusqlite::Transaction<'_>, now: &str) -> Result<()> {
    // ── Categories ──────────────────────────────────────────────
    let categories = [
        ("cat-electronics", "Electronics", "#3b82f6", "zap"),
        ("cat-grocery", "Grocery", "#22c55e", "shopping-cart"),
        ("cat-beverages", "Beverages", "#06b6d4", "coffee"),
        ("cat-snacks", "Snacks", "#f59e0b", "cookie"),
        ("cat-household", "Household", "#8b5cf6", "home"),
        ("cat-apparel", "Apparel", "#ec4899", "shirt"),
        ("cat-health", "Health & Beauty", "#14b8a6", "heart"),
        ("cat-stationery", "Stationery", "#6366f1", "pen"),
    ];
    for (id, name, colour, _icon) in &categories {
        tx.execute(
            "INSERT OR IGNORE INTO categories (id, name, colour, created_at, updated_at) VALUES (?1,?2,?3,?4,?4)",
            params![id, name, colour, now],
        )?;
    }
    crate::output::status_line(format_args!("  ✅ {} categories", categories.len()));

    // ── Tax rate ────────────────────────────────────────────────
    let tax_id = "tax-ppn-11";
    tx.execute(
        "INSERT OR IGNORE INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at) VALUES (?1,'PPN 11%',1100,0,0,?2,?2)",
        params![tax_id, now],
    )?;
    for cat in &[
        "cat-electronics",
        "cat-grocery",
        "cat-apparel",
        "cat-health",
        "cat-stationery",
    ] {
        tx.execute(
            "INSERT OR IGNORE INTO category_taxes (category_id, tax_rate_id) VALUES (?1,?2)",
            params![cat, tax_id],
        )?;
    }

    Ok(())
}

/// Seed retail products + opening inventory; returns product ids in
/// `RETAIL_PRODUCTS` order.
fn seed_retail_products(tx: &rusqlite::Transaction<'_>, now: &str) -> Result<Vec<String>> {
    // ── Products ────────────────────────────────────────────────

    let mut product_ids: Vec<String> = Vec::new();
    for (sku, name, price, cat_id, stock) in RETAIL_PRODUCTS {
        tx.execute(
            "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, cost_minor, category_id, product_type, created_at, updated_at) VALUES (?1,?2,?3,?4,'IDR',0,?5,'retail',?6,?6)",
            params![uuid::Uuid::now_v7().to_string(), sku, name, price, cat_id, now],
        )?;
        let pid = existing_product_id_by_sku(tx, sku)?
            .with_context(|| format!("demo product {sku} missing after its insert"))?;
        if *stock > 0 {
            // INSERT OR IGNORE: the inventory PK is product_id, so a re-run
            // must not double the opening quantity of a product that is
            // already tracked.
            tx.execute(
                "INSERT OR IGNORE INTO inventory (product_id, qty, updated_at) VALUES (?1,?2,?3)",
                params![pid, stock, now],
            )?;
        }
        product_ids.push(pid);
    }
    crate::output::status_line(format_args!("  ✅ {} products", RETAIL_PRODUCTS.len()));

    Ok(product_ids)
}

/// Seed demo customers, reusing existing rows by email; returns their ids.
fn seed_retail_customers(tx: &rusqlite::Transaction<'_>, now: &str) -> Result<Vec<String>> {
    // ── Customers ───────────────────────────────────────────────
    let customer_data = [
        ("Budi Santoso", "budi@email.com", "081234567890"),
        ("Siti Nurhaliza", "siti@email.com", "081234567891"),
        ("Ahmad Dhani", "ahmad@email.com", "081234567892"),
        ("Dewi Lestari", "dewi@email.com", "081234567893"),
        ("Rudi Hermawan", "rudi@email.com", "081234567894"),
        ("Lina Marlina", "lina@email.com", "081234567895"),
        ("Hendra Gunawan", "hendra@email.com", "081234567896"),
        ("Rina Wijaya", "rina@email.com", "081234567897"),
        ("Andi Prasetyo", "andi@email.com", "081234567898"),
        ("Mega Sari", "mega@email.com", "081234567899"),
        ("Donny Kusuma", "donny@email.com", "081234567800"),
        ("Tina Agustina", "tina@email.com", "081234567801"),
        ("Eko Susanto", "eko@email.com", "081234567802"),
        ("Putri Ayu", "putri@email.com", "081234567803"),
        ("Bayu Firmansyah", "bayu@email.com", "081234567804"),
        ("Nina Amelia", "nina@email.com", "081234567805"),
        ("Rizky Ramadhan", "rizky@email.com", "081234567806"),
        ("Anisa Putri", "anisa@email.com", "081234567807"),
        ("Farhan Maulana", "farhan@email.com", "081234567808"),
        ("Citra Dewi", "citra@email.com", "081234567809"),
        ("Agus Wijoyo", "agus@email.com", "081234567810"),
        ("Dian Permata", "dian@email.com", "081234567811"),
        ("Imam Syafii", "imam@email.com", "081234567812"),
        ("Rani Safitri", "rani@email.com", "081234567813"),
        ("Yoga Pratama", "yoga@email.com", "081234567814"),
        ("Sari Murni", "sari@email.com", "081234567815"),
        ("Dimas Ardian", "dimas@email.com", "081234567816"),
        ("Fitri Handayani", "fitri@email.com", "081234567817"),
        ("Irfan Hakim", "irfan@email.com", "081234567818"),
        ("Wulan Sari", "wulan@email.com", "081234567819"),
    ];

    let mut customer_ids: Vec<String> = Vec::new();
    for (name, email, phone) in &customer_data {
        // customers.email is not UNIQUE, so `INSERT OR IGNORE` never ignored:
        // every re-run inserted another copy of each demo customer. Reuse the
        // existing row by its natural key instead.
        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM customers WHERE email = ?1 LIMIT 1",
                params![email],
                |row| row.get(0),
            )
            .optional()?;
        let cid = match existing {
            Some(cid) => cid,
            None => {
                let cid = uuid::Uuid::now_v7().to_string();
                tx.execute(
                    "INSERT INTO customers (id, name, email, phone, notes, loyalty_points, total_spent_minor, currency, created_at, updated_at) VALUES (?1,?2,?3,?4,'',0,0,'IDR',?5,?5)",
                    params![cid, name, email, phone, now],
                )?;
                cid
            }
        };
        customer_ids.push(cid);
    }
    crate::output::status_line(format_args!("  ✅ {} customers", customer_data.len()));

    Ok(customer_ids)
}

/// Seed historical retail sales over `days`; returns the sale count.
fn seed_retail_sales(
    tx: &rusqlite::Transaction<'_>,
    rng: &mut rand::rngs::ThreadRng,
    days: u32,
    product_ids: &[String],
    customer_ids: &[String],
) -> Result<u64> {
    // ── Staff — skipped (roles are seeded at runtime, not in migrations) ──
    let staff_ids: Vec<String> = vec!["owner".into()];

    // ── Sales over N days ───────────────────────────────────────
    let mut total_sales = 0u64;
    let num_products = RETAIL_PRODUCTS.len();

    for day_offset in (0..days).rev() {
        let base = chrono::Utc::now();
        let date = base - chrono::Duration::days(day_offset as i64);
        let is_weekend = date.format("%u").to_string().parse::<u32>().unwrap_or(1) >= 6;
        let daily_base = if is_weekend { 42u32 } else { 30u32 };
        let daily_sales: u32 = rng.random_range(daily_base.saturating_sub(5)..daily_base + 5);

        for _ in 0..daily_sales {
            let hour = if rng.random_bool(0.7) {
                rng.random_range(10u32..20)
            } else {
                rng.random_range(8u32..22)
            };
            // SAFETY: `hour` is bounded to 8..=21 and minutes/seconds to
            // 0..59 above, so from_hms_opt is always Some; with_time on a
            // valid date with a valid time is likewise always Some.
            let sale_time = date
                .with_time(
                    chrono::NaiveTime::from_hms_opt(
                        hour,
                        rng.random_range(0u32..60),
                        rng.random_range(0u32..60),
                    )
                    // SAFETY: ranges above always form a valid time.
                    .unwrap(),
                )
                // SAFETY: valid date + valid time is always Some.
                .unwrap()
                .to_utc()
                .to_rfc3339();

            let sale_id = uuid::Uuid::now_v7().to_string();
            let line_count: usize = rng.random_range(1usize..6);
            let mut total_minor: i64 = 0;

            for line_idx in 0..line_count {
                let idx = if rng.random_bool(0.8) {
                    rng.random_range(0usize..12.min(num_products))
                } else {
                    rng.random_range(0usize..num_products)
                };
                let product = RETAIL_PRODUCTS[idx];
                let (sku, price_minor) = (product.0, product.2);
                let qty = rng.random_range(1i64..4);
                let line_total = price_minor * qty;
                total_minor += line_total;

                let line_id = uuid::Uuid::now_v7().to_string();
                let _pid = &product_ids[idx];
                tx.execute(
                    "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES (?1,?2,?3,?4,?5,?6,'IDR',?7)",
                    params![line_id, sale_id, sku, qty, price_minor, line_total, i64::try_from(line_idx + 1).unwrap_or(i64::MAX)],
                )?;
            }

            let status = if rng.random_bool(0.9) {
                "completed"
            } else {
                "pending"
            };
            let payment_method = retail_payment_method(rng.random_range(0u32..100));
            let customer_id = if rng.random_bool(0.4) {
                Some(&customer_ids[rng.random_range(0usize..customer_ids.len())])
            } else {
                None
            };
            let _cashier = &staff_ids[0];

            tx.execute(
                "INSERT INTO sales (id, status, total_minor, line_count, currency, payment_method, user_id, customer_id, created_at, updated_at, subtotal_minor) VALUES (?1,?2,?3,?4,'IDR',?5,?6,?7,?8,?8,?3)",
                params![sale_id, status, total_minor, line_count as i64, payment_method, None::<&str>, customer_id, sale_time],
            )?;

            if status == "completed" {
                for (method, amount) in demo_tender_rows(payment_method, total_minor) {
                    tx.execute(
                        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES (?1,?2,?3,?4,'IDR',?5)",
                        params![uuid::Uuid::now_v7().to_string(), sale_id, method, amount, sale_time],
                    )?;
                }
            }
            total_sales += 1;
        }
        if day_offset % 10 == 0 {
            crate::output::status_line(format_args!(
                "  ... day {} of {} ({} sales so far)",
                days - day_offset,
                days,
                total_sales
            ));
        }
    }
    crate::output::status_line(format_args!("  ✅ {total_sales} sales over {days} days"));

    Ok(total_sales)
}

/// Resolve the payment method for a restaurant order from a 0..100 roll.
///
/// Mirrors the distribution seeded by `seed_restaurant`: 40% cash, 30%
/// QRIS, 20% debit, 10% split.
pub(crate) fn seed_retail(conn: &Connection, days: u32) -> Result<()> {
    let mut rng = rand::rng();
    let now = chrono::Utc::now().to_rfc3339();

    // One transaction for the whole slice (AGENTS.md: SQLite writes live inside a
    // rusqlite transaction). A refused insert halfway through used to leave the
    // demo database populated but inconsistent -- categories and products in,
    // half the sale graph missing.
    let tx = conn.unchecked_transaction()?;

    seed_retail_categories(&tx, &now)?;
    let product_ids = seed_retail_products(&tx, &now)?;
    let customer_ids = seed_retail_customers(&tx, &now)?;
    let _total_sales = seed_retail_sales(&tx, &mut rng, days, &product_ids, &customer_ids)?;

    // CLI-SEED-CUSTOMER-SPEND-01: the seeded sales carry `customer_id` on
    // ~40% of rows, but nothing ever accrued a completed sale into the
    // customer's `total_spent_minor` (the sale lifecycle does that through
    // `Store::accrue_lifetime_spend_in_tx`, which the bulk INSERT loop
    // bypasses). `kasir customer get` then printed `Spent: 0 IDR` for a demo
    // customer with attributed completed sales. Derive the column from the
    // rows this seeder just wrote: it is the whole demo store's completed
    // attribution, so a re-run recomputes the same total instead of doubling.
    tx.execute(
        "UPDATE customers
         SET total_spent_minor = COALESCE(
             (SELECT SUM(s.total_minor) FROM sales s
              WHERE s.customer_id = customers.id AND s.status = 'completed'), 0)",
        [],
    )?;

    tx.commit()?;
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
//  Restaurant POS
// ═══════════════════════════════════════════════════════════════════
