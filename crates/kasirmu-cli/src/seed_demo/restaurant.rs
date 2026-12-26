//! Restaurant demo seeder: menu, tables and historical orders.
//!
//! Split out of `seed_demo.rs` for size only; shared helpers arrive through
//! `use super::*`.

use super::*;

pub(crate) fn restaurant_payment_method(roll: u32) -> &'static str {
    match roll {
        0..=39 => "cash",
        40..=69 => "qris",
        70..=89 => "debit",
        _ => "split",
    }
}

const RESTAURANT_MENU: &[(&str, &str, i64, &str)] = &[
    ("RM-001", "Nasi Goreng Spesial", 35000, "cat-makanan"),
    ("RM-002", "Mie Goreng Jawa", 28000, "cat-makanan"),
    ("RM-003", "Ayam Bakar Madu", 38000, "cat-makanan"),
    ("RM-004", "Sate Ayam 10tusuk", 32000, "cat-makanan"),
    ("RM-005", "Gado-Gado", 22000, "cat-makanan"),
    ("RM-006", "Soto Ayam", 25000, "cat-makanan"),
    ("RM-007", "Rawon Daging", 35000, "cat-makanan"),
    ("RM-008", "Nasi Campur Bali", 38000, "cat-makanan"),
    ("RM-009", "Ikan Bakar Sambal", 42000, "cat-special"),
    ("RM-010", "Udang Goreng Tepung", 45000, "cat-special"),
    ("RM-011", "Es Teh Manis", 8000, "cat-minuman"),
    ("RM-012", "Es Jeruk Peras", 12000, "cat-minuman"),
    ("RM-013", "Kopi Tubruk", 15000, "cat-minuman"),
    ("RM-014", "Jus Alpukat", 20000, "cat-minuman"),
    ("RM-015", "Teh Tarik", 18000, "cat-minuman"),
    ("RM-016", "Soda Gembira", 20000, "cat-minuman"),
    ("RM-017", "Air Mineral", 5000, "cat-minuman"),
    ("RM-018", "Pisang Goreng", 15000, "cat-dessert"),
    ("RM-019", "Es Krim Coklat", 18000, "cat-dessert"),
    ("RM-020", "Klepon", 12000, "cat-dessert"),
    ("RM-021", "Tahu Goreng", 12000, "cat-side"),
    ("RM-022", "Tempe Goreng", 10000, "cat-side"),
    ("RM-023", "Kerupuk Udang", 8000, "cat-side"),
    ("RM-024", "Lalapan Segar", 10000, "cat-side"),
    ("RM-025", "Tahu Isi", 15000, "cat-appetizer"),
    ("RM-026", "Lumpia Goreng", 18000, "cat-appetizer"),
    ("RM-027", "Sate Lilit Ayam", 25000, "cat-appetizer"),
    ("RM-028", "Sup Buntut", 55000, "cat-special"),
    ("RM-029", "Gurame Asam Manis", 65000, "cat-special"),
    ("RM-030", "Es Campur", 18000, "cat-dessert"),
];

/// Seed restaurant categories and tax rates + category links.
fn seed_restaurant_categories(tx: &rusqlite::Transaction<'_>, now: &str) -> Result<()> {
    // ── Categories ──────────────────────────────────────────────
    let categories = [
        ("cat-makanan", "Makanan", "#ef4444", "utensils"),
        ("cat-minuman", "Minuman", "#3b82f6", "coffee"),
        ("cat-dessert", "Dessert", "#f59e0b", "cake"),
        ("cat-side", "Side Dish", "#22c55e", "salad"),
        ("cat-appetizer", "Appetizer", "#a855f7", "croissant"),
        ("cat-special", "Menu Spesial", "#ec4899", "star"),
    ];
    for (id, name, colour, _icon) in &categories {
        tx.execute(
            "INSERT OR IGNORE INTO categories (id, name, colour, created_at, updated_at) VALUES (?1,?2,?3,?4,?4)",
            params![id, name, colour, now],
        )?;
    }
    crate::output::status_line(format_args!("  ✅ {} categories", categories.len()));

    // ── Tax rates ───────────────────────────────────────────────
    tx.execute(
        "INSERT OR IGNORE INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at) VALUES ('tax-ppn-11','PPN 11%',1100,0,0,?1,?1)",
        params![now],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at) VALUES ('tax-service-5','Service 5%',500,0,0,?1,?1)",
        params![now],
    )?;
    for cat in &[
        "cat-makanan",
        "cat-minuman",
        "cat-dessert",
        "cat-side",
        "cat-appetizer",
        "cat-special",
    ] {
        tx.execute("INSERT OR IGNORE INTO category_taxes (category_id, tax_rate_id) VALUES (?1,'tax-ppn-11')", params![cat])?;
        tx.execute("INSERT OR IGNORE INTO category_taxes (category_id, tax_rate_id) VALUES (?1,'tax-service-5')", params![cat])?;
    }

    Ok(())
}

/// Seed menu items as restaurant products; returns their ids.
fn seed_restaurant_menu(tx: &rusqlite::Transaction<'_>, now: &str) -> Result<Vec<String>> {
    // ── Menu items ──────────────────────────────────────────────

    let mut menu_ids: Vec<String> = Vec::new();
    for (sku, name, price, cat_id) in RESTAURANT_MENU {
        tx.execute(
            "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, cost_minor, category_id, product_type, created_at, updated_at) VALUES (?1,?2,?3,?4,'IDR',?5,?6,'restaurant',?7,?7)",
            params![
                uuid::Uuid::now_v7().to_string(),
                sku,
                name,
                price,
                *price * 40 / 100,
                cat_id,
                now
            ],
        )?;
        let pid = existing_product_id_by_sku(tx, sku)?
            .with_context(|| format!("demo menu item {sku} missing after its insert"))?;
        menu_ids.push(pid);
    }
    crate::output::status_line(format_args!("  ✅ {} menu items", RESTAURANT_MENU.len()));

    Ok(menu_ids)
}

/// Seed the twelve demo tables.
fn seed_restaurant_tables(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    // ── Tables ──────────────────────────────────────────────────
    for t in 1..=12 {
        let tid = format!("table-{t:02}");
        tx.execute(
            "INSERT OR IGNORE INTO tables (id, name, capacity, status) VALUES (?1,?2,4,'available')",
            params![tid, format!("Table {}", t)],
        )?;
    }
    crate::output::status_line(format_args!("  ✅ 12 tables"));

    Ok(())
}

/// Seed historical restaurant orders over `days`; returns the count.
fn seed_restaurant_orders(
    tx: &rusqlite::Transaction<'_>,
    rng: &mut rand::rngs::ThreadRng,
    days: u32,
) -> Result<u64> {
    // ── Staff — skipped (roles stored at runtime) ──
    let staff_ids: Vec<String> = vec!["owner".into()];

    // ── Orders over N days ─────────────────────────────────────
    let mut total_orders = 0u64;
    let num_menu = RESTAURANT_MENU.len();

    for day_offset in (0..days).rev() {
        let base = chrono::Utc::now();
        let date = base - chrono::Duration::days(day_offset as i64);
        let is_weekend = date.format("%u").to_string().parse::<u32>().unwrap_or(1) >= 6;
        let daily_base = if is_weekend { 50u32 } else { 40u32 };
        let daily_orders: u32 = rng.random_range(daily_base.saturating_sub(5)..daily_base + 5);

        for _ in 0..daily_orders {
            // Peak hours: lunch 11-14, dinner 18-21
            let hour = if rng.random_bool(0.6) {
                if rng.random_bool(0.5) {
                    rng.random_range(11u32..14)
                } else {
                    rng.random_range(18u32..21)
                }
            } else {
                rng.random_range(10u32..22)
            };
            // SAFETY: `hour` is bounded to 10..=21 and minutes to 0..59
            // above, so from_hms_opt is always Some; with_time on a valid
            // date with a valid time is likewise always Some.
            let order_time = date
                .with_time(
                    // SAFETY: bounded ranges above always form a valid time.
                    chrono::NaiveTime::from_hms_opt(hour, rng.random_range(0u32..60), 0).unwrap(),
                )
                // SAFETY: valid date + valid time is always Some.
                .unwrap()
                .to_utc()
                .to_rfc3339();

            let order_id = uuid::Uuid::now_v7().to_string();
            let line_count: usize = rng.random_range(2usize..7);
            let mut total_minor: i64 = 0;

            // At least 1 drink
            let drink_idx = rng.random_range(10usize..17.min(num_menu));
            let drink = RESTAURANT_MENU[drink_idx];
            let (drink_sku, drink_price) = (drink.0, drink.2);
            let drink_qty = rng.random_range(1i64..3);
            total_minor += drink_price * drink_qty;
            let dlid = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES (?1,?2,?3,?4,?5,?6,'IDR',1)",
                params![dlid, order_id, drink_sku, drink_qty, drink_price, drink_price * drink_qty],
            )?;

            for i in 0..(line_count - 1) {
                let idx = rng.random_range(0usize..num_menu);
                let item = RESTAURANT_MENU[idx];
                let (sku, price) = (item.0, item.2);
                let qty = rng.random_range(1i64..3);
                total_minor += price * qty;
                let lid = uuid::Uuid::now_v7().to_string();
                tx.execute(
                    "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES (?1,?2,?3,?4,?5,?6,'IDR',?7)",
                    params![lid, order_id, sku, qty, price, price * qty, i64::try_from(i + 2).unwrap_or(i64::MAX)],
                )?;
            }

            let status = if rng.random_bool(0.95) {
                "completed"
            } else {
                "pending"
            };
            let payment_method = restaurant_payment_method(rng.random_range(0u32..100));
            let _table = format!("table-{:02}", rng.random_range(1u32..13));
            let _cashier = &staff_ids[0];

            tx.execute(
                "INSERT INTO sales (id, status, total_minor, line_count, currency, payment_method, user_id, created_at, updated_at, subtotal_minor) VALUES (?1,?2,?3,?4,'IDR',?5,?6,?7,?7,?3)",
                params![order_id, status, total_minor, line_count as i64, payment_method, None::<&str>, order_time],
            )?;

            if status == "completed" {
                for (method, amount) in demo_tender_rows(payment_method, total_minor) {
                    tx.execute(
                        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES (?1,?2,?3,?4,'IDR',?5)",
                        params![uuid::Uuid::now_v7().to_string(), order_id, method, amount, order_time],
                    )?;
                }
            }
            total_orders += 1;
        }
        if day_offset % 10 == 0 {
            crate::output::status_line(format_args!(
                "  ... day {} of {} ({} orders so far)",
                days - day_offset,
                days,
                total_orders
            ));
        }
    }
    crate::output::status_line(format_args!("  ✅ {total_orders} orders over {days} days"));

    Ok(total_orders)
}

/// Map a demo sale's payment classification to the schema-valid tender rows
/// the `payments` table accepts.
///
/// The two classifiers above answer "how did this demo sale pay" (`debit`,
/// `split`); `payments.method` has its own CHECK vocabulary
/// (`crates/kasirmu-core/migrations/20261107_payments_gift_card_method.sql`):
/// `card_debit`, never `debit`, and no `split` at all. That gap made every
/// `seed-demo` run die on a CHECK constraint once a sale drew the 20% debit
/// slice. A split sale carries several tenders that sum to the total, which
/// is exactly how checkout records one.
pub(crate) fn seed_restaurant(conn: &Connection, days: u32) -> Result<()> {
    let mut rng = rand::rng();
    let now = chrono::Utc::now().to_rfc3339();

    // One transaction for the whole slice (AGENTS.md: SQLite writes live inside a
    // rusqlite transaction). A refused insert halfway through used to leave the
    // demo database populated but inconsistent -- categories and products in,
    // half the sale graph missing.
    let tx = conn.unchecked_transaction()?;

    seed_restaurant_categories(&tx, &now)?;
    let _menu_ids = seed_restaurant_menu(&tx, &now)?;
    seed_restaurant_tables(&tx)?;
    let _total_orders = seed_restaurant_orders(&tx, &mut rng, days)?;

    tx.commit()?;
    Ok(())
}
