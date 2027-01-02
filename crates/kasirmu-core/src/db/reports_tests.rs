// P2-5: `float_cmp` assertions on aggregator output that the reports compute
// from integer minor units — a percentage of an exact total, or a zero. These
// compare against literals the code produces exactly, so an epsilon would make
// the assertion weaker, not safer.
#![allow(clippy::float_cmp)]

use crate::db::Store;
use crate::db::products::{CreateProductAttributes, UpdateProductAttributes};
use crate::kds::CreateKdsOrderInput;
use crate::money::Currency;
use crate::{Cart, CartLine, Money, Sale, SaleStatus, Sku, migrations};
use rusqlite::{Connection, params};

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn insert_user(conn: &Connection, id: &str) {
    // Ensure a role exists for the FK reference.
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-staff', 'staff', '', '[]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'x', ?1, 'role-staff', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![id],
    )
    .unwrap();
}

fn seed_completed_sale(conn: &Connection, sku: &str, qty: i64, unit_minor: i64) -> String {
    let s = store(conn);
    let money = Money {
        minor_units: unit_minor,
        currency: usd(),
    };
    s.create_product(sku, sku, money, None, None, 100, None)
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit_minor)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
    sale.id
}

/// Refund `qty` units of `sku` from `sale_id` (REP-08).
///
/// Partial refunds are the interesting case: the returned units go back into
/// stock, so their cost must leave COGS while the units that stayed sold keep
/// theirs. The helper refunds a quantity ON A NAMED LINE so the join back to
/// `sale_lines.cost_minor` is exercised the way production does it.
fn refund_units(conn: &Connection, sale_id: &str, sku: &str, qty: i64, unit_minor: i64) {
    let s = store(conn);
    let sale_line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1 AND sku = ?2",
            params![sale_id, sku],
            |r| r.get(0),
        )
        .unwrap();
    let line = crate::RefundLine::new(
        sale_line_id,
        sku,
        qty,
        price(unit_minor),
        price(unit_minor * qty),
    );
    let refund = crate::Refund::new(
        sale_id,
        price(unit_minor * qty),
        "test",
        "",
        "u1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();
}
// ── Daily revenue ──────────────────────────────────────────────

#[test]
fn daily_revenue_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn daily_revenue_with_sales() {
    let conn = fresh();
    seed_completed_sale(&conn, "COFFEE", 2, 350);
    seed_completed_sale(&conn, "BAGEL", 1, 450);
    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].total_minor, 1150);
    assert_eq!(rows[0].sale_count, 2);
    assert_eq!(rows[0].currency, "USD");
    // No costs were set on the seeded products → COGS 0, profit = revenue.
    assert_eq!(rows[0].cogs_minor, 0);
    assert_eq!(rows[0].gross_profit_minor, 1150);
    assert_eq!(rows[0].gross_margin_percent, 100.0);
}

#[test]
fn daily_revenue_gross_profit_from_product_costs() {
    let conn = fresh();
    // Seed a sale with a costed product and one with no cost at all.
    seed_completed_sale(&conn, "STEAK", 2, 2500);
    conn.execute(
        "UPDATE products SET cost_minor = 800 WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();
    seed_completed_sale(&conn, "FREE", 1, 500);

    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    // Revenue 5500, COGS 2 × 800 = 1600 → profit 3900 (~70.9%).
    assert_eq!(rows[0].total_minor, 5500);
    assert_eq!(rows[0].cogs_minor, 1600);
    assert_eq!(rows[0].gross_profit_minor, 3900);
    let expected = 3900.0 / 5500.0 * 100.0;
    assert!(
        (rows[0].gross_margin_percent - expected).abs() < 1e-9,
        "margin was {}",
        rows[0].gross_margin_percent
    );
}

/// Several refunds on one day/currency must net their cost out exactly once.
///
/// The refunds CTE is now a nested block so SQLite can use
/// `idx_refunds_currency_created_date` (measured: the inline form scanned).
/// That rewrote `(correlated cost subquery) AS rcost` into
/// `SUM((same subquery)) / COUNT(*)`. The two are equal ONLY if the subquery is
/// CONSTANT within each (day, currency) group — which it is, because it is
/// correlated on (day, currency) and not on the individual refund. This test
/// pins that: a group of THREE refunds whose aggregate is not a clean multiple
/// would expose a truncating division or a double count.
#[test]
fn several_refunds_in_one_day_net_their_cost_exactly_once() {
    let conn = fresh();
    insert_user(&conn, "u1");
    // 6 units at cost 400 = 2400 total cost.
    let sale_id = seed_completed_sale(&conn, "SHIRT", 6, 1000);
    conn.execute(
        "UPDATE sale_lines SET cost_minor = 400 WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();

    // THREE refunds, same day and currency: 1 + 2 + 1 = 4 of 6 units refunded.
    // At cost 400 per unit, refunded cost is 1600.
    refund_units(&conn, &sale_id, "SHIRT", 1, 1000);
    refund_units(&conn, &sale_id, "SHIRT", 2, 1000);
    refund_units(&conn, &sale_id, "SHIRT", 1, 1000);

    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows.len(), 1, "all three refunds fall on one day/currency");
    assert_eq!(
        rows[0].refund_minor, 4000,
        "three refunds of 1+2+1 units at 1000 each refund 4000"
    );
    // Two units stay sold at cost 400 = 800. The refunded 4 units of cost
    // (1600) leave COGS; the inline and nested forms must agree EXACTLY.
    assert_eq!(
        rows[0].cogs_minor, 800,
        "COGS must be the 2 unrefunded units only (2 * 400); a truncating rcost_sum/n or a double count would move this off 800",
    );
    assert_eq!(rows[0].total_minor, 6000);
    assert_eq!(rows[0].net_revenue_minor, 2000);
    assert_eq!(rows[0].gross_profit_minor, 1200);
}
// ── REP-08: refunded cost must leave COGS ──────────────────────

#[test]
fn daily_revenue_nets_refunded_cost_out_of_gross_profit() {
    let conn = fresh();
    insert_user(&conn, "u1");
    let sale_id = seed_completed_sale(&conn, "SHIRT", 4, 1000);
    conn.execute(
        "UPDATE products SET cost_minor = 400 WHERE sku = 'SHIRT'",
        [],
    )
    .unwrap();
    // Snapshot the cost the way checkout does, so the join back is meaningful.
    conn.execute(
        "UPDATE sale_lines SET cost_minor = 400 WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();

    // Refund 1 of the 4 units.
    refund_units(&conn, &sale_id, "SHIRT", 1, 1000);

    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_minor, 4000);
    assert_eq!(rows[0].refund_minor, 1000);
    assert_eq!(rows[0].net_revenue_minor, 3000);
    // 3 units remain sold at 400 each; the refunded unit's cost is gone.
    assert_eq!(
        rows[0].cogs_minor, 1200,
        "refunded units must not stay in COGS - got {}",
        rows[0].cogs_minor
    );
    assert_eq!(rows[0].gross_profit_minor, 1800);
}

#[test]
fn daily_revenue_full_refund_removes_all_cost() {
    let conn = fresh();
    insert_user(&conn, "u1");
    let sale_id = seed_completed_sale(&conn, "SHIRT", 2, 1000);
    conn.execute(
        "UPDATE sale_lines SET cost_minor = 300 WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    refund_units(&conn, &sale_id, "SHIRT", 2, 1000);
    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows[0].cogs_minor, 0, "a fully refunded sale has no COGS");
    assert_eq!(rows[0].gross_profit_minor, 0);
}

#[test]
fn weekly_revenue_nets_refunded_cost_out_of_gross_profit() {
    let conn = fresh();
    insert_user(&conn, "u1");
    let sale_id = seed_completed_sale(&conn, "SHIRT", 4, 1000);
    conn.execute(
        "UPDATE sale_lines SET cost_minor = 400 WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    refund_units(&conn, &sale_id, "SHIRT", 1, 1000);
    let rows = store(&conn)
        .weekly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows[0].cogs_minor, 1200);
    assert_eq!(rows[0].gross_profit_minor, 1800);
}
// ── Weekly revenue ─────────────────────────────────────────────

#[test]
fn weekly_revenue_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .weekly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn weekly_revenue_with_sales() {
    let conn = fresh();
    seed_completed_sale(&conn, "TEA", 3, 200);
    let rows = store(&conn)
        .weekly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].total_minor, 600);
    // No costs seeded → COGS 0, profit equals revenue.
    assert_eq!(rows[0].cogs_minor, 0);
    assert_eq!(rows[0].gross_profit_minor, 600);
    assert_eq!(rows[0].gross_margin_percent, 100.0);
}

#[test]
fn weekly_revenue_gross_profit_from_product_costs() {
    let conn = fresh();
    seed_completed_sale(&conn, "STEAK", 2, 2500);
    conn.execute(
        "UPDATE products SET cost_minor = 800 WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();
    let rows = store(&conn)
        .weekly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows[0].total_minor, 5000);
    assert_eq!(rows[0].cogs_minor, 1600);
    assert_eq!(rows[0].gross_profit_minor, 3400);
}

// ── Monthly revenue ────────────────────────────────────────────

#[test]
fn monthly_revenue_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .monthly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn monthly_revenue_with_sales() {
    let conn = fresh();
    seed_completed_sale(&conn, "JUICE", 1, 500);
    let rows = store(&conn)
        .monthly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].total_minor, 500);
    // No costs seeded → COGS 0, profit equals revenue.
    assert_eq!(rows[0].cogs_minor, 0);
    assert_eq!(rows[0].gross_profit_minor, 500);
    assert_eq!(rows[0].gross_margin_percent, 100.0);
}

#[test]
fn monthly_revenue_gross_profit_from_product_costs() {
    let conn = fresh();
    seed_completed_sale(&conn, "STEAK", 2, 2500);
    conn.execute(
        "UPDATE products SET cost_minor = 800 WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();
    let rows = store(&conn)
        .monthly_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows[0].total_minor, 5000);
    assert_eq!(rows[0].cogs_minor, 1600);
    assert_eq!(rows[0].gross_profit_minor, 3400);
}

// ── Top products ───────────────────────────────────────────────

#[test]
fn top_products_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn top_products_with_sales() {
    let conn = fresh();
    seed_completed_sale(&conn, "COFFEE", 2, 350);
    seed_completed_sale(&conn, "BAGEL", 1, 450);
    let rows = store(&conn)
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert!(!rows.is_empty());
    // BAGEL has higher unit price but lower qty → check ordering
    assert_eq!(rows.len(), 2);
}

#[test]
fn top_products_ranks_by_gross_profit_when_requested() {
    let conn = fresh();
    let s = store(&conn);
    // A: high revenue, thin margin. B: lower revenue, fat margin.
    s.create_product_with_attributes(
        "A",
        "Thin Margin",
        price(1000),
        None,
        None,
        100,
        None,
        &CreateProductAttributes {
            cost_minor: 900,
            ..CreateProductAttributes::default()
        },
    )
    .unwrap();
    s.create_product_with_attributes(
        "B",
        "Fat Margin",
        price(500),
        None,
        None,
        100,
        None,
        &CreateProductAttributes {
            cost_minor: 100,
            ..CreateProductAttributes::default()
        },
    )
    .unwrap();
    for sku in ["A", "B"] {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(
            Sku::new(sku),
            10,
            price(if sku == "A" { 1000 } else { 500 }),
        ))
        .unwrap();
        let mut sale = Sale::from_cart(&cart).unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        sale.created_at.clone_from(&now);
        sale.updated_at = now;
        s.create_sale(&sale).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Completed)
            .unwrap();
    }

    let by_revenue = s
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(by_revenue[0].sku, "A");
    assert_eq!(by_revenue[0].gross_profit_minor, 1000);

    let by_profit = s
        .top_products("2000-01-01", "2099-12-31", 10, "profit")
        .unwrap();
    // Revenue A=10000 > B=5000, but profit B=4000 > A=1000.
    assert_eq!(by_profit[0].sku, "B");
    assert_eq!(by_profit[0].gross_profit_minor, 4000);
    assert_eq!(by_profit[1].sku, "A");

    // Unknown keys fall back to revenue ranking.
    let by_unknown = s
        .top_products("2000-01-01", "2099-12-31", 10, "quantity")
        .unwrap();
    assert_eq!(by_unknown[0].sku, "A");
}

#[test]
fn top_products_respects_limit() {
    let conn = fresh();
    seed_completed_sale(&conn, "A", 1, 100);
    seed_completed_sale(&conn, "B", 1, 200);
    seed_completed_sale(&conn, "C", 1, 300);
    let rows = store(&conn)
        .top_products("2000-01-01", "2099-12-31", 2, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 2);
    // Highest revenue first
    assert_eq!(rows[0].sku, "C");
    assert_eq!(rows[1].sku, "B");
}

#[test]
fn top_products_with_costs_and_snapshot_fallback() {
    let conn = fresh();
    let s = store(&conn);
    // Product with a cost — the sale-line snapshot freezes it at checkout.
    s.create_product_with_attributes(
        "COFFEE",
        "Coffee",
        price(350),
        None,
        None,
        100,
        None,
        &CreateProductAttributes {
            cost_minor: 150,
            ..CreateProductAttributes::default()
        },
    )
    .unwrap();
    // Product with no cost — snapshot stays NULL, falls back to current cost.
    s.create_product("TEA", "Tea", price(200), None, None, 100, None)
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("TEA"), 3, price(200)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    // Editing HPP after the sale must NOT restate the frozen snapshot.
    s.update_product_attributes(
        "COFFEE",
        &UpdateProductAttributes {
            cost_minor: Some(999),
            ..UpdateProductAttributes::default()
        },
    )
    .unwrap();

    let rows = s
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    let coffee = rows.iter().find(|r| r.sku == "COFFEE").unwrap();
    // COGS = snapshot 150 × 2 = 300 (not 999 × 2); profit = 700 − 300.
    assert_eq!(coffee.total_minor, 700);
    assert_eq!(coffee.cogs_minor, 300);
    assert_eq!(coffee.gross_profit_minor, 400);
    assert!((coffee.gross_margin_percent - 57.14).abs() < 0.01);
    let tea = rows.iter().find(|r| r.sku == "TEA").unwrap();
    // No cost recorded anywhere → COGS 0, profit = revenue, margin 100%.
    assert_eq!(tea.total_minor, 600);
    assert_eq!(tea.cogs_minor, 0);
    assert_eq!(tea.gross_profit_minor, 600);
    assert!((tea.gross_margin_percent - 100.0).abs() < f64::EPSILON);
}

// ── Hourly heatmap ─────────────────────────────────────────────

#[test]
fn hourly_heatmap_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .hourly_heatmap("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn hourly_heatmap_with_sales() {
    let conn = fresh();
    seed_completed_sale(&conn, "SNACK", 1, 300);
    let rows = store(&conn)
        .hourly_heatmap("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].sale_count, 1);
}

// ── Low stock alerts ───────────────────────────────────────────

#[allow(deprecated)]
#[test]
fn low_stock_alerts_empty() {
    let conn = fresh();
    let rows = store(&conn).low_stock_alerts(0).unwrap();
    assert!(rows.is_empty());
}

#[allow(deprecated)]
#[test]
fn low_stock_alerts_finds_low_stock() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("LOW", "Low Stock Item", money, None, None, 2, None)
        .unwrap();
    s.create_product("OK", "OK Stock Item", money, None, None, 100, None)
        .unwrap();
    let rows = s.low_stock_alerts(5).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sku, "LOW");
    assert_eq!(rows[0].current_qty, 2);
    assert_eq!(rows[0].threshold, 5);
}

#[allow(deprecated)]
#[test]
fn low_stock_alerts_no_inventory_row() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    // Create a product without inventory record — qty defaults to 0.
    s.create_product("NO-INV", "No Inventory", money, None, None, 0, None)
        .unwrap();
    let rows = s.low_stock_alerts(0).unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].current_qty, 0);
}

// ── Category breakdown ─────────────────────────────────────────

#[test]
fn category_breakdown_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .category_breakdown("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn category_breakdown_with_sales() {
    let conn = fresh();
    let s = store(&conn);
    s.create_category("cat-1", "Beverages", "#fff", "").unwrap();

    let money = Money {
        minor_units: 350,
        currency: usd(),
    };
    s.create_product("COFFEE", "Coffee", money, Some("cat-1"), None, 100, None)
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.category_breakdown("2000-01-01", "2099-12-31").unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].category_name, "Beverages");
    assert_eq!(rows[0].total_minor, 700);
    assert!((rows[0].percentage - 100.0).abs() < f64::EPSILON);
}

#[test]
fn category_breakdown_no_category() {
    let conn = fresh();
    let s = store(&conn);

    let money = Money {
        minor_units: 200,
        currency: usd(),
    };
    s.create_product("GENERIC", "Generic Item", money, None, None, 100, None)
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("GENERIC"), 1, price(200)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.category_breakdown("2000-01-01", "2099-12-31").unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].category_name, "Uncategorised");
    assert_eq!(rows[0].category_id, None);
}

// ── Low stock alerts at location ───────────────────────────────

#[test]
fn low_stock_alerts_at_location_empty() {
    let conn = fresh();
    let s = store(&conn);
    let rows = s
        .low_stock_alerts_at_location(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, 0)
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn low_stock_alerts_at_location_finds_low_stock() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("LOW", "Low Stock Item", money, None, None, 2, None)
        .unwrap();
    s.create_product("OK", "OK Stock Item", money, None, None, 100, None)
        .unwrap();
    let rows = s
        .low_stock_alerts_at_location(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, 5)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sku, "LOW");
    assert_eq!(rows[0].current_qty, 2);
    assert_eq!(rows[0].threshold, 5);
}

#[test]
fn low_stock_alerts_at_location_respects_custom_threshold() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let prod = s
        .create_product("CUSTOM", "Custom Threshold", money, None, None, 5, None)
        .unwrap();
    // Set a custom threshold of 10.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, 10, 1, ?4, ?4)",
        rusqlite::params![
            uuid::Uuid::now_v7().to_string(),
            prod.id,
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            now
        ],
    )
    .unwrap();

    // Default threshold is 3, but custom threshold (10) overrides it.
    let rows = s
        .low_stock_alerts_at_location(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, 3)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sku, "CUSTOM");
    assert_eq!(rows[0].current_qty, 5);
    assert_eq!(
        rows[0].threshold, 10,
        "custom threshold should override default"
    );
}

#[test]
fn low_stock_alerts_at_location_does_not_fall_back_to_the_default_over_a_custom_threshold() {
    // The documented contract is that a configured threshold REPLACES the
    // default. With a custom threshold of 4 and 5 units on hand the product is
    // not low, yet the default branch (`qty <= default`) still fires and
    // returns a row whose own fields contradict the filter — `current_qty: 5`
    // against `threshold: 4` — raising a false low-stock alert.
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let prod = s
        .create_product("CALM", "Calm Stock Item", money, None, None, 5, None)
        .unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled, created_at, updated_at)
         VALUES (?1, ?2, NULL, 4, 1, ?3, ?3)",
        rusqlite::params![uuid::Uuid::now_v7().to_string(), prod.id, now],
    )
    .unwrap();

    let rows = s
        .low_stock_alerts_at_location(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, 10)
        .unwrap();
    assert!(
        rows.is_empty(),
        "custom threshold 4 with 5 on hand is not low stock, got {rows:?}"
    );

    // The default must still apply where no threshold is configured.
    s.create_product("PLAIN", "Plain Stock Item", money, None, None, 5, None)
        .unwrap();
    let rows = s
        .low_stock_alerts_at_location(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, 10)
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "the default still governs unconfigured products"
    );
    assert_eq!(rows[0].sku, "PLAIN");
    assert_eq!(rows[0].current_qty, 5);
    assert_eq!(rows[0].threshold, 10);
}

// ── Active stock alerts ────────────────────────────────────────

#[test]
fn active_stock_alerts_empty() {
    let conn = fresh();
    let s = store(&conn);
    let rows = s
        .active_stock_alerts(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID)
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn active_stock_alerts_returns_active_only() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let prod = s
        .create_product("ALERT", "Alert Product", money, None, None, 2, None)
        .unwrap();
    let loc_id = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Create a threshold.
    let tid = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, 5, 1, ?4, ?4)",
        rusqlite::params![tid, prod.id, loc_id, now],
    )
    .unwrap();

    // Create an active alert.
    conn.execute(
        "INSERT INTO stock_alert_events (id, threshold_id, product_id, location_id, current_qty, threshold, status, triggered_at)
         VALUES (?1, ?2, ?3, ?4, 2, 5, 'active', ?5)",
        rusqlite::params![uuid::Uuid::now_v7().to_string(), tid, prod.id, loc_id, now],
    )
    .unwrap();

    let rows = s.active_stock_alerts(loc_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "active");
    assert_eq!(rows[0].current_qty, 2);
    assert_eq!(rows[0].threshold, 5);
    assert_eq!(rows[0].product_sku, "ALERT");
    assert_eq!(rows[0].product_name, "Alert Product");
}

#[test]
fn active_stock_alerts_excludes_resolved() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let prod = s
        .create_product("RESOLVED", "Resolved Product", money, None, None, 2, None)
        .unwrap();
    let loc_id = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let tid = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, 5, 1, ?4, ?4)",
        rusqlite::params![tid, prod.id, loc_id, now],
    )
    .unwrap();

    // Create a resolved alert.
    conn.execute(
        "INSERT INTO stock_alert_events (id, threshold_id, product_id, location_id, current_qty, threshold, status, triggered_at, resolved_at)
         VALUES (?1, ?2, ?3, ?4, 2, 5, 'resolved', ?5, ?6)",
        rusqlite::params![
            uuid::Uuid::now_v7().to_string(),
            tid,
            prod.id,
            loc_id,
            now,
            now
        ],
    )
    .unwrap();

    let rows = s.active_stock_alerts(loc_id).unwrap();
    assert!(rows.is_empty(), "resolved alerts should be excluded");
}

#[test]
fn active_stock_alerts_includes_acknowledged() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let prod = s
        .create_product("ACK", "Acknowledged Product", money, None, None, 2, None)
        .unwrap();
    let loc_id = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Create a user for the acknowledged_by FK reference.
    insert_user(&conn, "user-1");

    let tid = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, 5, 1, ?4, ?4)",
        rusqlite::params![tid, prod.id, loc_id, now],
    )
    .unwrap();

    // Create an acknowledged alert.
    conn.execute(
        "INSERT INTO stock_alert_events (id, threshold_id, product_id, location_id, current_qty, threshold, status, triggered_at, acknowledged_at, acknowledged_by)
         VALUES (?1, ?2, ?3, ?4, 2, 5, 'acknowledged', ?5, ?5, 'user-1')",
        rusqlite::params![uuid::Uuid::now_v7().to_string(), tid, prod.id, loc_id, now],
    )
    .unwrap();

    let rows = s.active_stock_alerts(loc_id).unwrap();
    assert_eq!(rows.len(), 1, "acknowledged alerts should be included");
    assert_eq!(rows[0].status, "acknowledged");
    assert_eq!(
        rows[0].acknowledged_by.as_deref(),
        Some("user-1"),
        "acknowledged_by should be populated"
    );
}

// ── Extended edge cases ───────────────────────────────────────

#[test]
fn daily_revenue_ignores_sales_outside_range() {
    let conn = fresh();
    // Create a sale with the seeded timestamp (today).
    seed_completed_sale(&conn, "TODAY", 1, 500);
    // Query a date range that doesn't include today.
    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2000-01-31")
        .unwrap();
    assert!(
        rows.is_empty(),
        "sales outside the date range should be excluded"
    );
}

#[test]
fn weekly_revenue_multiple_weeks() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("W1", "Week 1", money, None, None, 100, None)
        .unwrap();
    s.create_product("W2", "Week 2", money, None, None, 100, None)
        .unwrap();

    // Create a sale with an old date (simulate week 1).
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("W1"), 1, price(100)))
        .unwrap();
    let mut sale1 = Sale::from_cart(&cart).unwrap();
    sale1.created_at = "2026-01-05T12:00:00.000Z".to_string();
    sale1.updated_at = "2026-01-05T12:00:00.000Z".to_string();
    s.create_sale(&sale1).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Completed)
        .unwrap();

    // Create a sale with a later date (simulate week 2).
    let mut cart2 = Cart::new(usd());
    cart2
        .add_line(CartLine::new(Sku::new("W2"), 1, price(100)))
        .unwrap();
    let mut sale2 = Sale::from_cart(&cart2).unwrap();
    sale2.created_at = "2026-01-12T12:00:00.000Z".to_string();
    sale2.updated_at = "2026-01-12T12:00:00.000Z".to_string();
    s.create_sale(&sale2).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.weekly_revenue("2026-01-01", "2026-01-31").unwrap();
    assert_eq!(rows.len(), 2, "should have two weekly rows");
    // Both rows should have 100 each.
    assert_eq!(rows[0].total_minor, 100);
    assert_eq!(rows[1].total_minor, 100);
}

#[test]
fn monthly_revenue_multiple_months() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("M1", "Month 1", money, None, None, 100, None)
        .unwrap();
    s.create_product("M2", "Month 2", money, None, None, 100, None)
        .unwrap();

    // January sale.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("M1"), 1, price(100)))
        .unwrap();
    let mut sale1 = Sale::from_cart(&cart).unwrap();
    sale1.created_at = "2026-01-15T12:00:00.000Z".to_string();
    sale1.updated_at = "2026-01-15T12:00:00.000Z".to_string();
    s.create_sale(&sale1).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Completed)
        .unwrap();

    // February sale.
    let mut cart2 = Cart::new(usd());
    cart2
        .add_line(CartLine::new(Sku::new("M2"), 1, price(100)))
        .unwrap();
    let mut sale2 = Sale::from_cart(&cart2).unwrap();
    sale2.created_at = "2026-02-10T12:00:00.000Z".to_string();
    sale2.updated_at = "2026-02-10T12:00:00.000Z".to_string();
    s.create_sale(&sale2).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.monthly_revenue("2026-01-01", "2026-02-28").unwrap();
    assert_eq!(rows.len(), 2, "should have two monthly rows");
    assert_eq!(rows[0].month, "2026-01");
    assert_eq!(rows[0].total_minor, 100);
    assert_eq!(rows[1].month, "2026-02");
    assert_eq!(rows[1].total_minor, 100);
}

#[test]
fn top_products_keeps_deleted_product_sales_under_their_sku() {
    // REP-05: the INNER JOIN to products silently DROPPED sales of
    // deleted products from top_products, so the report's totals no
    // longer reconciled with actual revenue (money vanished from the
    // report without a trace). Deleted products now surface under
    // their stored sku.
    let conn = fresh();
    let s = store(&conn);
    seed_completed_sale(&conn, "DELETED", 2, 500);

    // Delete the product (simulate what happens when a product is removed).
    conn.execute("DELETE FROM products WHERE sku = 'DELETED'", [])
        .unwrap();

    let rows = s
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 1, "the sale must still be reported");
    assert_eq!(rows[0].sku, "DELETED");
    assert_eq!(
        rows[0].name, "DELETED",
        "name falls back to the stored sku when the product row is gone"
    );
    assert_eq!(rows[0].total_minor, 1000);
}

#[test]
fn category_breakdown_keeps_deleted_product_in_its_snapshot_category() {
    // REP-05: sales of deleted products vanished from the category
    // breakdown entirely (INNER JOIN products), inflating every
    // remaining category's percentage — the pie claimed 100% of
    // revenue while a quarter of it was missing. With the identity
    // snapshot, a deleted product's revenue not only stays visible,
    // it keeps the CATEGORY the product actually had at sale time.
    let conn = fresh();
    let s = store(&conn);
    s.create_category("cat-keep", "Drinks", "#00f", "").unwrap();
    s.create_product(
        "GONE",
        "Gone",
        price(1000),
        Some("cat-keep"),
        None,
        100,
        None,
    )
    .unwrap();
    s.create_product(
        "HERE",
        "Here",
        price(3000),
        Some("cat-keep"),
        None,
        100,
        None,
    )
    .unwrap();
    for sku in ["GONE", "HERE"] {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(
            Sku::new(sku),
            1,
            price(if sku == "GONE" { 1000 } else { 3000 }),
        ))
        .unwrap();
        let mut sale = Sale::from_cart(&cart).unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        sale.created_at.clone_from(&now);
        sale.updated_at = now;
        s.create_sale(&sale).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Completed)
            .unwrap();
    }
    conn.execute("DELETE FROM products WHERE sku = 'GONE'", [])
        .unwrap();

    let rows = s.category_breakdown("2000-01-01", "2099-12-31").unwrap();
    let total: i64 = rows.iter().map(|r| r.total_minor).sum();
    assert_eq!(total, 4000, "no revenue may vanish from the breakdown");
    assert_eq!(
        rows.len(),
        1,
        "the snapshot keeps the deleted product in Drinks, not Uncategorised"
    );
    let drinks = rows.iter().find(|r| r.category_name == "Drinks").unwrap();
    assert_eq!(drinks.total_minor, 4000);
    assert!(
        (drinks.percentage - 100.0).abs() < 0.01,
        "all revenue is Drinks, got {}",
        drinks.percentage
    );
}

#[test]
fn category_breakdown_legacy_deleted_product_falls_back_to_uncategorised() {
    // Legacy rows (NULL snapshot) of deleted products still land in the
    // Uncategorised bucket — the join fallback has nothing to resolve.
    let conn = fresh();
    let s = store(&conn);
    s.create_category("cat-keep", "Drinks", "#00f", "").unwrap();
    s.create_product(
        "GONE",
        "Gone",
        price(1000),
        Some("cat-keep"),
        None,
        100,
        None,
    )
    .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("GONE"), 1, price(1000)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
    conn.execute(
        "UPDATE sale_lines SET category_id = NULL, product_id = NULL, product_name = NULL",
        [],
    )
    .unwrap();
    conn.execute("DELETE FROM products WHERE sku = 'GONE'", [])
        .unwrap();

    let rows = s.category_breakdown("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].category_name, "Uncategorised");
    assert_eq!(rows[0].total_minor, 1000);
}

#[test]
fn hourly_heatmap_multiple_hours() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("H1", "Hour 1", money, None, None, 100, None)
        .unwrap();
    s.create_product("H2", "Hour 2", money, None, None, 100, None)
        .unwrap();

    // Morning sale.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("H1"), 1, price(100)))
        .unwrap();
    let mut sale1 = Sale::from_cart(&cart).unwrap();
    sale1.created_at = "2026-06-01T08:30:00.000Z".to_string();
    sale1.updated_at = "2026-06-01T08:30:00.000Z".to_string();
    s.create_sale(&sale1).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Completed)
        .unwrap();

    // Afternoon sale.
    let mut cart2 = Cart::new(usd());
    cart2
        .add_line(CartLine::new(Sku::new("H2"), 1, price(100)))
        .unwrap();
    let mut sale2 = Sale::from_cart(&cart2).unwrap();
    sale2.created_at = "2026-06-01T14:00:00.000Z".to_string();
    sale2.updated_at = "2026-06-01T14:00:00.000Z".to_string();
    s.create_sale(&sale2).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.hourly_heatmap("2026-06-01", "2026-06-01").unwrap();
    assert_eq!(rows.len(), 2, "should have two hourly entries");
    // Use hour comparison instead of position-dependent assert
    let hours: Vec<i64> = rows.iter().map(|r| r.hour).collect();
    assert!(hours.contains(&8), "should include hour 8");
    assert!(hours.contains(&14), "should include hour 14");
}

#[test]
fn category_breakdown_percentage_multiple_categories() {
    let conn = fresh();
    let s = store(&conn);

    s.create_category("cat-drinks", "Drinks", "#00f", "")
        .unwrap();
    s.create_category("cat-food", "Food", "#f00", "").unwrap();

    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("COLA", "Cola", money, Some("cat-drinks"), None, 100, None)
        .unwrap();
    s.create_product("BURGER", "Burger", money, Some("cat-food"), None, 100, None)
        .unwrap();

    // Drinks: 2 colas × 100 = 200
    let mut cart1 = Cart::new(usd());
    cart1
        .add_line(CartLine::new(Sku::new("COLA"), 2, price(100)))
        .unwrap();
    let mut sale1 = Sale::from_cart(&cart1).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale1.created_at.clone_from(&now);
    sale1.updated_at.clone_from(&now);
    s.create_sale(&sale1).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale1.id, SaleStatus::Completed)
        .unwrap();

    // Food: 1 burger × 100 = 100; grand_total = 300
    let mut cart2 = Cart::new(usd());
    cart2
        .add_line(CartLine::new(Sku::new("BURGER"), 1, price(100)))
        .unwrap();
    let mut sale2 = Sale::from_cart(&cart2).unwrap();
    sale2.created_at.clone_from(&now);
    sale2.updated_at.clone_from(&now);
    s.create_sale(&sale2).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale2.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.category_breakdown("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 2);
    // Drinks should be first (higher total_minor = 200), Food second (100).
    assert_eq!(rows[0].category_name, "Drinks");
    assert_eq!(rows[0].total_minor, 200);
    // Drinks: 200/300 = 66.666...%
    assert!((rows[0].percentage - 200.0 / 3.0).abs() < 0.01);
    assert_eq!(rows[1].category_name, "Food");
    assert_eq!(rows[1].total_minor, 100);
    // Food: 100/300 = 33.333...%
    assert!((rows[1].percentage - 100.0 / 3.0).abs() < 0.01);
    // Percentages should sum to ~100.
    let total_pct: f64 = rows.iter().map(|r| r.percentage).sum();
    assert!(
        (total_pct - 100.0).abs() < 0.01,
        "percentages should sum to 100"
    );
}

// ── Weekly revenue boundary / invariant tests ──────────────────

/// Non-completed sales (Draft, Active, Voided) MUST NOT appear
/// in `weekly_revenue`. Same `status='completed'` filter as the
/// daily / monthly variants — pins contract parity across.
#[test]
fn weekly_revenue_excludes_non_completed() {
    let conn = fresh();
    let s = store(&conn);
    let sku = "SKU1";
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product(sku, sku, money, None, None, 100, None)
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), 1, price(100)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.created_at = "2026-07-20T12:00:00.000Z".into();
    sale.updated_at.clone_from(&sale.created_at);
    s.create_sale(&sale).unwrap();
    // Status stays at Draft — never advanced to Active/Completed.

    let rows = s.weekly_revenue("2026-07-01", "2026-07-31").unwrap();
    assert!(
        rows.is_empty(),
        "weekly_revenue must only include completed sales"
    );
}

/// A range narrower than a full calendar week produces exactly
/// 1 row containing the bucket. Pins that single-day queries
/// return a single weekly bucket (Sunday-based).
#[test]
fn weekly_revenue_partial_week_range() {
    let conn = fresh();
    seed_completed_sale(&conn, "SKU", 1, 100);
    // Override the seeded created_at to a known Monday.
    conn.execute(
        "UPDATE sales SET created_at = '2026-07-20T10:00:00.000Z'",
        [],
    )
    .unwrap();

    let rows = store(&conn)
        .weekly_revenue("2026-07-20", "2026-07-20")
        .unwrap();
    assert_eq!(rows.len(), 1);
    // 2026-07-20 is a Monday → Monday-first week starts the same day.
    assert_eq!(rows[0].week_start, "2026-07-20");
    assert_eq!(rows[0].total_minor, 100);
    assert_eq!(rows[0].sale_count, 1);
}

/// Leap days are bucketed to their Monday-first week by SQLite's
/// `'-6 days', 'weekday 1'` modifier. Pins: Feb 29, 2024 (Thursday)
/// falls into the week that starts Monday 2024-02-26.
#[test]
fn weekly_revenue_leap_day_falls_in_week() {
    let conn = fresh();
    seed_completed_sale(&conn, "SKU", 1, 100);
    conn.execute(
        "UPDATE sales SET created_at = '2024-02-29T10:00:00.000Z'",
        [],
    )
    .unwrap();

    let rows = store(&conn)
        .weekly_revenue("2024-02-29", "2024-02-29")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].week_start, "2024-02-26",
        "Feb 29 2024 (Thursday) -> Monday 2024-02-26"
    );
    assert_eq!(rows[0].total_minor, 100);
}

/// Week start must be Monday-first, matching the UI's `weekStartKey`
/// (tables/basket/heatmap), `rangeForGranularity('weekly')` and the
/// dev mock. Pins the two boundaries: a sale on Sunday 2026-08-16
/// belongs to the week that started Mon 2026-08-10, and a sale on a
/// Monday is its own week start.
#[test]
fn weekly_revenue_monday_first_week_start() {
    let conn = fresh();
    seed_completed_sale(&conn, "SKU", 1, 100);
    let s = store(&conn);

    // Sunday 2026-08-16 → week starting Monday 2026-08-10 (NOT the
    // preceding Sunday 2026-08-09, and not the following Sunday).
    conn.execute(
        "UPDATE sales SET created_at = '2026-08-16T10:00:00.000Z'",
        [],
    )
    .unwrap();
    let rows = s.weekly_revenue("2026-08-16", "2026-08-16").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].week_start, "2026-08-10");
    assert_eq!(rows[0].total_minor, 100);

    // A Monday sale starts its own week.
    conn.execute(
        "UPDATE sales SET created_at = '2026-08-10T10:00:00.000Z'",
        [],
    )
    .unwrap();
    let rows = s.weekly_revenue("2026-08-10", "2026-08-10").unwrap();
    assert_eq!(rows[0].week_start, "2026-08-10");
}

/// Currency zero-boundary: a sale with `total_minor = 0` MUST
/// still increment `sale_count` and contribute 0 to `total_minor`.
#[test]
fn weekly_revenue_zero_revenue_sale() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 0,
        currency: usd(),
    };
    s.create_product("ZERO", "Zero Item", money, None, None, 100, None)
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("ZERO"), 1, price(0)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.weekly_revenue("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sale_count, 1, "zero-revenue sale still counted");
    assert_eq!(rows[0].total_minor, 0);
}

/// Multi-currency week: two sales in different currencies within
/// the same calendar week produce TWO rows (GROUP BY week, currency).
#[test]
fn weekly_revenue_multiple_currencies_separate_rows() {
    let conn = fresh();
    let s = store(&conn);
    let gbp = "GBP".parse().unwrap();

    // USD sale.
    let usd_money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("USD_A", "USD Item", usd_money, None, None, 100, None)
        .unwrap();
    let mut cart_usd = Cart::new(usd());
    cart_usd
        .add_line(CartLine::new(Sku::new("USD_A"), 1, price(100)))
        .unwrap();
    let mut sale_usd = Sale::from_cart(&cart_usd).unwrap();
    sale_usd.created_at = "2026-07-20T10:00:00.000Z".into();
    sale_usd.updated_at = "2026-07-20T10:00:00.000Z".into();
    s.create_sale(&sale_usd).unwrap();
    s.update_sale_status(&sale_usd.id, SaleStatus::Active)
        .unwrap();
    s.update_sale_status(&sale_usd.id, SaleStatus::Completed)
        .unwrap();

    // GBP sale (separate currency). Construct GBP Money manually
    // since the `price()` helper returns USD.
    let gbp_money = Money {
        minor_units: 200,
        currency: gbp,
    };
    s.create_product("GBP_A", "GBP Item", gbp_money, None, None, 100, None)
        .unwrap();
    let mut cart_gbp = Cart::new(gbp);
    cart_gbp
        .add_line(CartLine::new(Sku::new("GBP_A"), 1, gbp_money))
        .unwrap();
    let mut sale_gbp = Sale::from_cart(&cart_gbp).unwrap();
    sale_gbp.created_at = "2026-07-22T10:00:00.000Z".into();
    sale_gbp.updated_at = "2026-07-22T10:00:00.000Z".into();
    s.create_sale(&sale_gbp).unwrap();
    s.update_sale_status(&sale_gbp.id, SaleStatus::Active)
        .unwrap();
    s.update_sale_status(&sale_gbp.id, SaleStatus::Completed)
        .unwrap();

    let rows = s.weekly_revenue("2026-07-01", "2026-07-31").unwrap();
    // Both sales are in the same week (Mon 2026-07-20 -> Sun 2026-07-26).
    assert_eq!(
        rows.len(),
        2,
        "two currencies in same week should produce 2 rows"
    );
    let currencies: Vec<String> = rows.iter().map(|r| r.currency.clone()).collect();
    assert!(currencies.contains(&"USD".to_string()));
    assert!(currencies.contains(&"GBP".to_string()));
    assert!(rows.iter().all(|r| r.week_start == "2026-07-20"));
}

// ── Payment method breakdown ───────────────────────────────────

#[test]
fn payment_method_breakdown_groups_by_method() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('p1', 1000, 'USD', 1, 'completed', 'cash', '2026-07-10T09:00:00Z'),
            ('p2', 2000, 'USD', 1, 'completed', 'card', '2026-07-11T09:00:00Z'),
            ('p3', 500,  'USD', 1, 'completed', 'cash', '2026-07-12T09:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    let cash = rows.iter().find(|r| r.payment_method == "cash").unwrap();
    let card = rows.iter().find(|r| r.payment_method == "card").unwrap();
    assert_eq!(cash.total_minor, 1500);
    assert_eq!(cash.sale_count, 2);
    assert_eq!(card.total_minor, 2000);
    assert_eq!(card.sale_count, 1);
    // Highest revenue first
    assert_eq!(rows[0].payment_method, "card");
}

/// ADR-73 D2: the header of a split sale is the `split` MARKER, not a tender,
/// so the payment-mix breakdown must decompose that bucket per rail from the
/// `payments` legs instead of reporting one opaque `split` segment. The rows
/// still sum to revenue and a split sale counts once in EACH rail it used.
#[test]
fn payment_method_breakdown_decomposes_the_split_bucket_per_rail() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('sp1', 1000, 'USD', 1, 'completed', 'split', '2026-07-10T09:00:00Z'),
            ('sp2', 500,  'USD', 1, 'completed', 'cash',  '2026-07-11T09:00:00Z'),
            ('sp3', 300,  'USD', 1, 'completed', 'card',  '2026-07-12T09:00:00Z');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
            ('sp1-cash', 'sp1', 'cash', 600, 'USD', '2026-07-10T09:00:00Z'),
            ('sp1-card', 'sp1', 'card', 400, 'USD', '2026-07-10T09:00:00Z'),
            ('sp2-cash', 'sp2', 'cash', 500, 'USD', '2026-07-11T09:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    assert!(
        rows.iter().all(|r| r.payment_method != "split"),
        "the marker is not a payment-mix segment: {rows:?}"
    );
    let cash = rows.iter().find(|r| r.payment_method == "cash").unwrap();
    assert_eq!(cash.total_minor, 1100, "600 split leg + 500 cash sale");
    assert_eq!(cash.sale_count, 2);
    let card = rows.iter().find(|r| r.payment_method == "card").unwrap();
    assert_eq!(card.total_minor, 700, "400 split leg + 300 card sale");
    assert_eq!(card.sale_count, 2);
    assert_eq!(
        rows.iter().map(|r| r.total_minor).sum::<i64>(),
        1800,
        "decomposed rows still sum to completed revenue"
    );
}

/// Cash change is not revenue: a split whose cash leg over-tenders the bill
/// (the one overage `validate_payment_splits_cover_total` allows) must report
/// the cash share NET of the change handed back, or the payment mix sums to
/// more than the revenue it claims to split. A legacy tablet split (raw rail
/// on the header, several legs in `payments`) decomposes the same way, and a
/// `split` header with no legs keeps its bucket so its revenue never vanishes.
#[test]
fn payment_method_breakdown_nets_cash_change_and_keeps_undecomposable_split() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('chg', 1000, 'USD', 1, 'completed', 'split', '2026-07-10T09:00:00Z'),
            ('leg', 1000, 'USD', 1, 'completed', 'cash',  '2026-07-11T09:00:00Z'),
            ('orphan', 700, 'USD', 1, 'completed', 'split', '2026-07-12T09:00:00Z');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
            ('chg-cash', 'chg', 'cash', 700, 'USD', '2026-07-10T09:00:00Z'),
            ('chg-card', 'chg', 'card', 400, 'USD', '2026-07-10T09:00:00Z'),
            ('leg-cash', 'leg', 'cash', 400, 'USD', '2026-07-11T09:00:00Z'),
            ('leg-qris', 'leg', 'qris', 600, 'USD', '2026-07-11T09:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    let by = |m: &str| rows.iter().find(|r| r.payment_method == m).unwrap();
    assert_eq!(
        by("cash").total_minor,
        1000,
        "600 net of change + 400 legacy leg"
    );
    assert_eq!(by("card").total_minor, 400);
    assert_eq!(
        by("qris").total_minor,
        600,
        "legacy multi-leg sale decomposes too"
    );
    assert_eq!(
        by("split").total_minor,
        700,
        "no legs: bucket kept, revenue kept"
    );
    assert_eq!(rows.iter().map(|r| r.total_minor).sum::<i64>(), 2700);
}

#[test]
fn payment_method_breakdown_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .payment_method_breakdown("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

/// THE GAP THIS REPORT CLOSES, stated as a test.
///
/// `payment_method_breakdown` reads `sales`, so a day whose only takings were
/// receivable repayments reports NOTHING -- the money arrived, the drawer holds it, and
/// the report is silent. That is precisely what decision Q1 was written to prevent, and
/// it is why the two reports are separate rather than one UNION: this sale day and that
/// collection day are different days and different questions.
#[test]
fn the_tender_breakdown_does_not_see_receivable_repayments() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) \
         VALUES ('c1', 'c1', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor,
                                 currency, paid_minor, status, created_at, updated_at) VALUES
            ('r1', 'default', 'c1', 'pos', 'INV-1', 100000, 'IDR', 100000, 'paid',
             '2026-06-01T09:00:00Z', '2026-06-01T09:00:00Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at) VALUES
            ('p1', 'default', 'r1', 100000, 'IDR', 'cash', '2026-07-10T10:00:00Z');",
    )
    .unwrap();
    // No sale rows at all in July.
    let breakdown = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    assert!(
        breakdown.is_empty(),
        "the card-drawer report is silent on a day whose only takings were repayments"
    );
    // ...and the collections report is the one that answers it.
    let collected = store(&conn)
        .piutang_collections("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].total_minor, 100000);
}
// ── Piutang collections (decision Q1, the collection-day line) ──

#[test]
fn piutang_collections_split_by_the_tender_money_arrived_in() {
    let conn = fresh();
    // The receivable FKs to `customers`; without this row SQLite refuses the insert
    // with a bare "FOREIGN KEY constraint failed" that names nothing.
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) \
         VALUES ('c1', 'c1', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor,
                                 currency, paid_minor, status, created_at, updated_at) VALUES
            ('r1', 'default', 'c1', 'pos', 'INV-1', 100000, 'IDR', 40000, 'partial',
             '2026-07-01T09:00:00Z', '2026-07-01T09:00:00Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at) VALUES
            ('p1', 'default', 'r1', 30000, 'IDR', 'cash',         '2026-07-10T10:00:00Z'),
            ('p2', 'default', 'r1', 10000, 'IDR', 'bank_transfer','2026-07-11T10:00:00Z'),
            ('p3', 'default', 'r1',  5000, 'IDR', 'cash',         '2026-07-11T15:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .piutang_collections("2026-07-01", "2026-07-31")
        .unwrap();
    let cash = rows.iter().find(|r| r.payment_method == "cash").unwrap();
    assert_eq!(cash.total_minor, 35000, "two cash repayments sum");
    assert_eq!(cash.payment_count, 2);
    let bank = rows
        .iter()
        .find(|r| r.payment_method == "bank_transfer")
        .unwrap();
    assert_eq!(bank.total_minor, 10000);
    // Highest revenue first inside a currency, same ordering as the tender split.
    assert_eq!(rows[0].payment_method, "cash");
}

#[test]
fn piutang_collections_excludes_payments_outside_the_range() {
    let conn = fresh();
    // The receivable FKs to `customers`; without this row SQLite refuses the insert
    // with a bare "FOREIGN KEY constraint failed" that names nothing.
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) \
         VALUES ('c1', 'c1', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor,
                                 currency, paid_minor, status, created_at, updated_at) VALUES
            ('r1', 'default', 'c1', 'pos', 'INV-1', 100000, 'IDR', 40000, 'partial',
             '2026-06-01T09:00:00Z', '2026-06-01T09:00:00Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at) VALUES
            ('p1', 'default', 'r1', 30000, 'IDR', 'cash', '2026-06-10T10:00:00Z'),
            ('p2', 'default', 'r1', 10000, 'IDR', 'cash', '2026-07-10T10:00:00Z');",
    )
    .unwrap();
    // June's take must not appear in July: money belongs to the day it arrived.
    let july = store(&conn)
        .piutang_collections("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(july.len(), 1);
    assert_eq!(july[0].total_minor, 10000);
    let june = store(&conn)
        .piutang_collections("2026-06-01", "2026-06-30")
        .unwrap();
    assert_eq!(june[0].total_minor, 30000);
}

#[test]
fn piutang_collections_separates_currencies() {
    let conn = fresh();
    // The receivable FKs to `customers`; without this row SQLite refuses the insert
    // with a bare "FOREIGN KEY constraint failed" that names nothing.
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) \
         VALUES ('c1', 'c1', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor,
                                 currency, paid_minor, status, created_at, updated_at) VALUES
            ('r1', 'default', 'c1', 'pos', 'INV-1', 100000, 'IDR', 0, 'open',
             '2026-07-01T09:00:00Z', '2026-07-01T09:00:00Z'),
            ('r2', 'default', 'c1', 'pos', 'INV-2', 100000, 'USD', 0, 'open',
             '2026-07-01T09:00:00Z', '2026-07-01T09:00:00Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at) VALUES
            ('p1', 'default', 'r1', 30000, 'IDR', 'cash', '2026-07-10T10:00:00Z'),
            ('p2', 'default', 'r2',  7000, 'USD', 'cash', '2026-07-10T10:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .piutang_collections("2026-07-01", "2026-07-31")
        .unwrap();
    // REP-06: one row per tender AND currency -- never a mixed sum.
    assert_eq!(rows.len(), 2);
    let idr = rows.iter().find(|r| r.currency == "IDR").unwrap();
    let usd = rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(idr.total_minor, 30000);
    assert_eq!(usd.total_minor, 7000);
}

#[test]
fn piutang_collections_empty_when_nothing_was_collected() {
    let conn = fresh();
    let rows = store(&conn)
        .piutang_collections("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn piutang_collections_refuses_a_malformed_date_bound() {
    let conn = fresh();
    let err = store(&conn)
        .piutang_collections("2026-7-1", "2026-07-31")
        .expect_err("REP-03 date bounds are strict YYYY-MM-DD");
    match err {
        crate::error::CoreError::Validation { field, .. } => assert_eq!(field, "start_date"),
        other => panic!("expected a date-bound refusal, got {other:?}"),
    }
}
// ── Voided sales summary ───────────────────────────────────────

#[test]
fn voided_sales_summary_counts_and_totals() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('v1', 1000, 'USD', 1, 'voided',    '2026-07-10T09:00:00Z'),
            ('v2', 2500, 'USD', 1, 'voided',    '2026-07-11T09:00:00Z'),
            ('c1', 900,  'USD', 1, 'completed', '2026-07-12T09:00:00Z');",
    )
    .unwrap();
    // REP-06: per-currency rows (single currency → one row).
    let rows = store(&conn)
        .voided_sales_summary("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].void_count, 2);
    assert_eq!(rows[0].void_total_minor, 3500);
}

#[test]
fn voided_sales_summary_empty() {
    let conn = fresh();
    let rows = store(&conn)
        .voided_sales_summary("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(rows.is_empty());
}

// ── Voided items ───────────────────────────────────────────────

#[test]
fn voided_items_ranks_products_by_qty() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("A", "Alpha", money, None, None, 100, None)
        .unwrap();
    s.create_product("B", "Beta", money, None, None, 100, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("A"), 3, price(100)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("B"), 1, price(100)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Voided).unwrap();

    let rows = s.voided_items("2000-01-01", "2099-12-31", 5).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "Alpha");
    assert_eq!(rows[0].qty, 3);
    assert_eq!(rows[1].name, "Beta");
}
#[test]
fn voided_items_keeps_snapshot_name_after_rename() {
    // REP-05 residue: like top_products and category_breakdown, this reader
    // must prefer the sale-line snapshot over the mutable products row.
    // Before the fix it joined products only, so renaming a product
    // retroactively relabelled every past void report.
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("VN-1", "Caffe Latte", money, None, None, 100, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("VN-1"), 2, price(100)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Voided).unwrap();
    conn.execute(
        "UPDATE products SET name = 'Caffe Mocha' WHERE sku = 'VN-1'",
        [],
    )
    .unwrap();

    let rows = s.voided_items("2000-01-01", "2099-12-31", 5).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].name, "Caffe Latte",
        "the void report must keep the name the product had at sale time"
    );
    assert_eq!(rows[0].qty, 2);
}

#[test]
fn voided_items_splits_rows_when_sku_is_reused() {
    // A deleted product whose sku is handed to a new product must not have
    // its old voids relabelled as the new product. top_products already
    // splits these eras; the void report must too.
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let void_sale = |sku: &str, name: &str, qty: i64, unit: i64| {
        s.create_product(sku, name, money, None, None, 100, None)
            .unwrap();
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit)))
            .unwrap();
        let mut sale = Sale::from_cart(&cart).unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        sale.created_at.clone_from(&now);
        sale.updated_at = now;
        s.create_sale(&sale).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Voided).unwrap();
    };
    void_sale("REUSE-V", "Old Widget", 1, 400);
    conn.execute("DELETE FROM products WHERE sku = 'REUSE-V'", [])
        .unwrap();
    void_sale("REUSE-V", "New Widget", 3, 600);

    let rows = s.voided_items("2000-01-01", "2099-12-31", 5).unwrap();
    assert_eq!(rows.len(), 2, "each sale era keeps its own snapshot label");
    let old = rows.iter().find(|r| r.name == "Old Widget").unwrap();
    let new = rows.iter().find(|r| r.name == "New Widget").unwrap();
    assert_eq!(old.qty, 1);
    assert_eq!(new.qty, 3);
}

// ── Average basket size ────────────────────────────────────────

#[test]
fn avg_basket_size_computes_mean_line_count() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('b1', 1000, 'USD', 2, 'completed', '2026-07-10T09:00:00Z'),
            ('b2', 2000, 'USD', 4, 'completed', '2026-07-11T09:00:00Z'),
            ('b3', 500,  'USD', 1, 'voided',    '2026-07-12T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .avg_basket_size("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(row.sale_count, 2);
    assert!((row.avg_line_count - 3.0).abs() < 1e-9);
}

#[test]
fn avg_basket_size_empty() {
    let conn = fresh();
    let row = store(&conn)
        .avg_basket_size("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(row.sale_count, 0);
    assert_eq!(row.avg_line_count, 0.0);
}

// ── Customer split ─────────────────────────────────────────────

#[test]
fn customer_split_new_vs_returning() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES
            ('cust-returning', 'Returning', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('cust-new',       'New',       '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at) VALUES
            ('old1', 100, 'USD', 1, 'completed', 'cust-returning', '2026-06-01T09:00:00Z'),
            ('r1',   200, 'USD', 1, 'completed', 'cust-returning', '2026-07-10T09:00:00Z'),
            ('n1',   300, 'USD', 1, 'completed', 'cust-new',       '2026-07-11T09:00:00Z'),
            ('n2',   400, 'USD', 1, 'completed', 'cust-new',       '2026-07-12T09:00:00Z'),
            ('anon', 500, 'USD', 1, 'completed', NULL,             '2026-07-13T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .customer_split("2026-07-01", "2026-07-31")
        .unwrap();
    // cust-new has no sale before the range -> new; cust-returning does -> returning.
    assert_eq!(row.new_count, 1);
    assert_eq!(row.returning_count, 1);
}

#[test]
fn customer_split_empty() {
    let conn = fresh();
    let row = store(&conn)
        .customer_split("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(row.new_count, 0);
    assert_eq!(row.returning_count, 0);
}

// ── Discounts summary ──────────────────────────────────────────

#[test]
fn discounts_summary_counts_and_lists_codes() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, discount_percent, discount_label, created_at) VALUES
            ('d1', 1000, 'USD', 1, 'completed', 10, 'WELCOME10', '2026-07-10T09:00:00Z'),
            ('d2', 2000, 'USD', 1, 'completed', 15, 'WELCOME10', '2026-07-11T09:00:00Z'),
            ('d3', 500,  'USD', 1, 'completed', 5,  'PROMO8.8',  '2026-07-12T09:00:00Z'),
            ('d4', 300,  'USD', 1, 'completed', 0,  NULL,        '2026-07-13T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .discounts_summary("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(row.sale_count, 4);
    assert_eq!(row.discounted_sale_count, 3);
    assert!((row.share_percent - 75.0).abs() < 1e-9);
    assert_eq!(row.codes.len(), 2);
    assert_eq!(row.codes[0].label, "WELCOME10");
    assert_eq!(row.codes[0].redeemed_count, 2);
}

#[test]
fn discounts_summary_treats_null_and_empty_labels_as_one_bucket() {
    // `discount_label` is a nullable TEXT column, and an unlabelled discount
    // can be stored either way (NULL from a cart with no label, '' from an
    // empty one). Both DISPLAY as `discount`, so both must GROUP as
    // `discount`: grouping the raw column splits the same code into two rows
    // with an identical label and spends two of the five slots on it.
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, discount_percent, discount_label, created_at) VALUES
            ('n1', 1000, 'USD', 1, 'completed', 10, NULL,        '2026-07-10T09:00:00Z'),
            ('e1', 1000, 'USD', 1, 'completed', 10, '',          '2026-07-11T09:00:00Z'),
            ('w1', 500,  'USD', 1, 'completed', 20, 'WELCOME10', '2026-07-12T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .discounts_summary("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(row.codes.len(), 2, "codes: {:?}", row.codes);
    assert_eq!(row.codes[0].label, "discount");
    assert_eq!(row.codes[0].redeemed_count, 2);
    assert_eq!(row.codes[1].label, "WELCOME10");
    assert_eq!(row.codes[1].redeemed_count, 1);
}

// ── Inventory turnover + trend ─────────────────────────────────

#[test]
fn inventory_turnover_uses_stock_summary_and_range() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("A", "Alpha", money, None, None, 10, None)
        .unwrap();
    s.create_product("B", "Beta", money, None, None, 20, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("A"), 3, price(100)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    let row = s
        .inventory_turnover(
            "2000-01-01",
            "2099-12-31",
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        )
        .unwrap();
    assert_eq!(row.units_sold, 3);
    assert_eq!(row.sku_count, 2);
    assert_eq!(row.range_days, 36525); // 2000-01-01 ..= 2099-12-31 (25 leap years)
    // stock_on_hand reflects the seeded inventory rows for the two products.
    assert_eq!(row.stock_on_hand, 30);
}

/// The analytics Inventory card is store-wide: its units-sold numerator
/// counts every sale line in the store, so the denominator has to count every
/// location's stock too. An empty `location_id` means "every location".
#[test]
fn inventory_turnover_sums_every_location_when_none_is_named() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    let product = s
        .create_product("A", "Alpha", money, None, None, 10, None)
        .unwrap();
    let branch = s.create_inventory_location("Branch", "store", "").unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 12)",
        params![product.id, branch],
    )
    .unwrap();

    let store_wide = s
        .inventory_turnover("2000-01-01", "2099-12-31", "")
        .unwrap();
    assert_eq!(
        store_wide.stock_on_hand, 22,
        "a store-wide turnover must count every location, not none of them"
    );

    let at_default = s
        .inventory_turnover(
            "2000-01-01",
            "2099-12-31",
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        )
        .unwrap();
    assert_eq!(
        at_default.stock_on_hand, 10,
        "naming a location still reports that location only"
    );
}
#[test]
fn inventory_trend_returns_daily_units() {
    let conn = fresh();
    let s = store(&conn);
    let money = Money {
        minor_units: 100,
        currency: usd(),
    };
    s.create_product("A", "Alpha", money, None, None, 100, None)
        .unwrap();
    // Two completed sales for product A on the same day (7 units total).
    for qty in [2, 5] {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new("A"), qty, price(100)))
            .unwrap();
        let mut sale = Sale::from_cart(&cart).unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        sale.created_at.clone_from(&now);
        sale.updated_at = now;
        s.create_sale(&sale).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
        s.update_sale_status(&sale.id, SaleStatus::Completed)
            .unwrap();
    }
    let rows = s.inventory_trend("2000-01-01", "2099-12-31").unwrap();
    // Both sales share the same day -> one row with 7 units.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].units_sold, 7);
}

// ── Table turnover ────────────────────────────────────────────

#[test]
fn table_turnover_counts_completed_table_orders() {
    let conn = fresh();
    let s = store(&conn);
    let t1 = seed_completed_sale(&conn, "STEAK", 1, 12000);
    let t2 = seed_completed_sale(&conn, "PASTA", 2, 9000);
    let takeaway = seed_completed_sale(&conn, "SANDWICH", 1, 5000);
    // Two table-service orders with a table number, one takeaway without.
    for sale_id in [&t1, &t2] {
        s.create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "x".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: Some("T5".into()),
            priority: false,
        })
        .unwrap();
    }
    s.create_kds_order(CreateKdsOrderInput {
        sale_id: takeaway.clone(),
        store_id: None,
        items_summary: "x".into(),
        item_count: 1,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap();

    let rows = s.table_turnover("2000-01-01", "2099-12-31").unwrap();
    // Both table orders share today's date -> one row counting 2 turns;
    // the takeaway order is excluded.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].table_orders, 2);
}

#[test]
fn table_turnover_counts_one_turn_per_table_not_per_kitchen_ticket() {
    // `kds_orders` is UNIQUE on (sale_id, kitchen_zone) because a sale whose
    // items span two zones FANS OUT into one ticket per zone. Those tickets
    // are still one party at one table, so a per-ticket COUNT double-counts
    // the table turn.
    let conn = fresh();
    let s = store(&conn);
    let sale_id = seed_completed_sale(&conn, "PLATTER", 1, 24000);
    for zone in ["grill", "bar"] {
        s.create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "x".into(),
            item_count: 1,
            kitchen_zone: Some(zone.into()),
            notes: String::default(),
            table_number: Some("T5".into()),
            priority: false,
        })
        .unwrap();
    }

    let rows = s.table_turnover("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].table_orders, 1,
        "one sale at one table is one turn, however many kitchen zones it fanned out to"
    );
}

#[test]
fn hourly_table_activity_groups_completed_table_orders_by_hour() {
    let conn = fresh();
    let s = store(&conn);
    let t1 = seed_completed_sale(&conn, "STEAK", 1, 12000);
    let t2 = seed_completed_sale(&conn, "PASTA", 2, 9000);
    let t3 = seed_completed_sale(&conn, "SANDWICH", 1, 5000);
    // Two table-service orders at distinct hours, one takeaway without a
    // table number that must be excluded.
    for (sale_id, at) in [
        (&t1, "2026-01-01T08:30:00.000Z"),
        (&t2, "2026-01-01T12:45:00.000Z"),
    ] {
        s.create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "x".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: Some("T5".into()),
            priority: false,
        })
        .unwrap();
        // Pin the completion hour so the grouping is deterministic.
        conn.execute(
            "UPDATE sales SET created_at = ?1 WHERE id = ?2",
            params![at, sale_id],
        )
        .unwrap();
    }
    s.create_kds_order(CreateKdsOrderInput {
        sale_id: t3.clone(),
        store_id: None,
        items_summary: "x".into(),
        item_count: 1,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap();

    let rows = s.hourly_table_activity("2000-01-01", "2099-12-31").unwrap();
    // Two table orders at hours 8 and 12 -> two rows; the takeaway is
    // excluded entirely.
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].hour, 8);
    assert_eq!(rows[0].table_orders, 1);
    assert_eq!(rows[1].hour, 12);
    assert_eq!(rows[1].table_orders, 1);
}

#[test]
fn hourly_table_activity_counts_one_turn_per_table_not_per_kitchen_ticket() {
    // Same fan-out as `table_turnover`: the occupancy curve must count the
    // party once, not once per kitchen zone it routed to.
    let conn = fresh();
    let s = store(&conn);
    let sale_id = seed_completed_sale(&conn, "PLATTER", 1, 24000);
    conn.execute(
        "UPDATE sales SET created_at = ?1 WHERE id = ?2",
        params!["2026-01-01T19:15:00.000Z", sale_id],
    )
    .unwrap();
    for zone in ["grill", "bar"] {
        s.create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "x".into(),
            item_count: 1,
            kitchen_zone: Some(zone.into()),
            notes: String::default(),
            table_number: Some("T5".into()),
            priority: false,
        })
        .unwrap();
    }

    let rows = s.hourly_table_activity("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].hour, 19);
    assert_eq!(rows[0].table_orders, 1);
}

#[test]
fn basket_size_trend_groups_daily_averages() {
    let conn = fresh();
    let s = store(&conn);
    let t1 = seed_completed_sale(&conn, "STEAK", 1, 12000);
    let t2 = seed_completed_sale(&conn, "PASTA", 1, 9000);
    // A two-line sale so the average can exceed 1.
    s.create_product("SIDE", "SIDE", price(4000), None, None, 100, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(12000)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("SIDE"), 1, price(4000)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.created_at = "2026-01-02T12:00:00.000Z".into();
    sale.updated_at.clone_from(&sale.created_at);
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
    let t3 = sale.id;
    // Pin the first two single-line sales to the day before.
    for (id, at) in [
        (&t1, "2026-01-01T08:00:00.000Z"),
        (&t2, "2026-01-01T10:00:00.000Z"),
    ] {
        conn.execute(
            "UPDATE sales SET created_at = ?1 WHERE id = ?2",
            params![at, id],
        )
        .unwrap();
    }

    let rows = s.basket_size_trend("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].date, "2026-01-01");
    assert_eq!(rows[0].sale_count, 2);
    assert_eq!(rows[0].avg_line_count, 1.0);
    assert_eq!(rows[1].date, "2026-01-02");
    assert_eq!(rows[1].sale_count, 1);
    assert_eq!(rows[1].avg_line_count, 2.0);
    let _ = t3;
}

// ── REP-04: refund netting on revenue reports ──────────────────
//
// Refunds never change the sale row (status stays 'completed'), so the
// revenue queries counted refunded sales at full value and the refund
// ledger was invisible in every report. These tests pin the netting:
// gross revenue unchanged, `refund_minor` attributed to the REFUND's
// own day/week/month (accounting convention), `net_revenue_minor`
// derived, per currency — and refund-only periods must still produce
// a row (a day with only refunds must not silently drop the refund).

fn seed_completed_sale_at(conn: &Connection, id: &str, total: i64, currency: &str, date: &str) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at)
         VALUES (?1, ?2, ?3, 1, 'completed', ?4)",
        params![id, total, currency, format!("{date}T09:00:00Z")],
    )
    .unwrap();
}

fn seed_refund_at(
    conn: &Connection,
    id: &str,
    sale_id: &str,
    total: i64,
    currency: &str,
    date: &str,
) {
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at)
         VALUES (?1, ?2, ?3, ?4, 'user-1', ?5)",
        params![id, sale_id, total, currency, format!("{date}T12:00:00Z")],
    )
    .unwrap();
}

#[test]
fn daily_revenue_nets_refunds_on_refund_day() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "rn-1", 1000, "USD", "2026-07-10");
    seed_refund_at(&conn, "rf-1", "rn-1", 300, "USD", "2026-07-10");
    let rows = store(&conn)
        .daily_revenue("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_minor, 1000, "gross revenue unchanged");
    assert_eq!(rows[0].refund_minor, 300);
    assert_eq!(rows[0].net_revenue_minor, 700);
}

#[test]
fn daily_revenue_attributes_refund_to_refund_day_not_sale_day() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "rn-2", 1000, "USD", "2026-07-10");
    seed_refund_at(&conn, "rf-2", "rn-2", 400, "USD", "2026-07-15");
    let rows = store(&conn)
        .daily_revenue("2026-07-01", "2026-07-31")
        .unwrap();
    // Two rows: the sale day (gross, no refund) and the refund day
    // (zero revenue, refund, NEGATIVE net — the refund is visible).
    assert_eq!(rows.len(), 2, "refund-only day must produce a row");
    let sale_day = rows.iter().find(|r| r.date == "2026-07-10").unwrap();
    assert_eq!(sale_day.total_minor, 1000);
    assert_eq!(sale_day.refund_minor, 0);
    assert_eq!(sale_day.net_revenue_minor, 1000);
    let refund_day = rows.iter().find(|r| r.date == "2026-07-15").unwrap();
    assert_eq!(refund_day.total_minor, 0);
    assert_eq!(refund_day.sale_count, 0);
    assert_eq!(refund_day.refund_minor, 400);
    assert_eq!(refund_day.net_revenue_minor, -400);
}

#[test]
fn daily_revenue_refund_netting_is_per_currency() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "rn-usd", 1000, "USD", "2026-07-10");
    seed_completed_sale_at(&conn, "rn-idr", 165000, "IDR", "2026-07-10");
    seed_refund_at(&conn, "rf-usd", "rn-usd", 500, "USD", "2026-07-10");
    let rows = store(&conn)
        .daily_revenue("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 2);
    let usd_row = rows.iter().find(|r| r.currency == "USD").unwrap();
    let idr_row = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(usd_row.refund_minor, 500);
    assert_eq!(usd_row.net_revenue_minor, 500);
    assert_eq!(
        idr_row.refund_minor, 0,
        "USD refund must not net IDR revenue"
    );
    assert_eq!(idr_row.net_revenue_minor, 165000);
}

#[test]
fn weekly_revenue_nets_refunds() {
    let conn = fresh();
    // Friday sale + Sunday refund: same Monday-first week (07-06..07-12).
    seed_completed_sale_at(&conn, "rw-1", 2000, "USD", "2026-07-10");
    seed_refund_at(&conn, "rf-w1", "rw-1", 600, "USD", "2026-07-12");
    let rows = store(&conn)
        .weekly_revenue("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_minor, 2000);
    assert_eq!(rows[0].refund_minor, 600);
    assert_eq!(rows[0].net_revenue_minor, 1400);
}

#[test]
fn monthly_revenue_nets_refunds() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "rm-1", 5000, "USD", "2026-07-10");
    seed_refund_at(&conn, "rf-m1", "rm-1", 1200, "USD", "2026-07-28");
    let rows = store(&conn)
        .monthly_revenue("2026-01-01", "2026-12-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_minor, 5000);
    assert_eq!(rows[0].refund_minor, 1200);
    assert_eq!(rows[0].net_revenue_minor, 3800);
}

// ── REP-06: per-currency report aggregation ────────────────────
//
// top_products, hourly_heatmap, category_breakdown,
// payment_method_breakdown and voided_sales_summary summed minor
// units across currencies into one number (the REP-02 class bug
// below the revenue trends). Each must aggregate per currency.

// REP-06 helper: 8 params is the natural shape for seeding a sale + its
// single line; restructuring into a params struct would obscure the 11
// call sites more than the extra argument does.
#[allow(clippy::too_many_arguments)]
fn seed_sale_with_line(
    conn: &Connection,
    sale_id: &str,
    sku: &str,
    currency: &str,
    line_minor: i64,
    method: &str,
    status: &str,
    date: &str,
) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at)
         VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6)",
        params![sale_id, line_minor, currency, status, method, format!("{date}T10:00:00Z")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES (?1, ?2, ?3, 1, ?4, ?4, ?5, 0)",
        params![format!("sl-{sale_id}"), sale_id, sku, line_minor, currency],
    )
    .unwrap();
}

#[test]
fn top_products_separates_currencies() {
    let conn = fresh();
    let s = store(&conn);
    s.create_product("LATTE", "Latte", price(350), None, None, 100, None)
        .unwrap();
    seed_sale_with_line(
        &conn,
        "tp-usd",
        "LATTE",
        "USD",
        700,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "tp-idr",
        "LATTE",
        "IDR",
        115500,
        "cash",
        "completed",
        "2026-07-10",
    );
    let rows = s
        .top_products("2026-07-01", "2026-07-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 2, "one row per (product, currency)");
    let usd_row = rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(usd_row.total_minor, 700);
    assert_eq!(usd_row.total_qty, 1);
    let idr_row = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(idr_row.total_minor, 115500);
}

#[test]
fn hourly_heatmap_separates_currencies() {
    let conn = fresh();
    seed_sale_with_line(
        &conn,
        "hm-usd",
        "COFFEE",
        "USD",
        1000,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "hm-idr",
        "COFFEE",
        "IDR",
        165000,
        "cash",
        "completed",
        "2026-07-10",
    );
    let rows = store(&conn)
        .hourly_heatmap("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.hour, 10);
    }
    let usd_row = rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(usd_row.total_minor, 1000);
    let idr_row = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(idr_row.total_minor, 165000);
}

#[test]
fn category_breakdown_percentages_are_per_currency() {
    let conn = fresh();
    let s = store(&conn);
    s.create_category("cat-1", "Beverages", "#fff", "").unwrap();
    s.create_category("cat-2", "Bakery", "#eee", "").unwrap();
    s.create_product("P1", "One", price(100), Some("cat-1"), None, 100, None)
        .unwrap();
    s.create_product("P2", "Two", price(100), Some("cat-2"), None, 100, None)
        .unwrap();
    s.create_product("P3", "Three", price(100), Some("cat-1"), None, 100, None)
        .unwrap();
    seed_sale_with_line(
        &conn,
        "cb-1",
        "P1",
        "USD",
        1000,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "cb-2",
        "P2",
        "USD",
        300,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "cb-3",
        "P3",
        "IDR",
        165000,
        "cash",
        "completed",
        "2026-07-10",
    );
    let rows = s.category_breakdown("2026-07-01", "2026-07-31").unwrap();
    assert_eq!(rows.len(), 3, "one row per (category, currency)");
    let usd_rows: Vec<_> = rows.iter().filter(|r| r.currency == "USD").collect();
    let idr_rows: Vec<_> = rows.iter().filter(|r| r.currency == "IDR").collect();
    assert_eq!(usd_rows.len(), 2);
    assert_eq!(idr_rows.len(), 1);
    // Percentages normalize WITHIN the currency, never across.
    let usd_pct_sum: f64 = usd_rows.iter().map(|r| r.percentage).sum();
    assert!(
        (usd_pct_sum - 100.0).abs() < 0.001,
        "USD percentages must sum to 100, got {usd_pct_sum}"
    );
    let bev_usd = usd_rows
        .iter()
        .find(|r| r.category_id == Some("cat-1".into()))
        .unwrap_or(&usd_rows[0]);
    let _ = bev_usd;
    assert!((idr_rows[0].percentage - 100.0).abs() < f64::EPSILON);
}

#[test]
fn payment_method_breakdown_separates_currencies() {
    let conn = fresh();
    seed_sale_with_line(
        &conn,
        "pm-1",
        "COFFEE",
        "USD",
        1000,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "pm-2",
        "COFFEE",
        "IDR",
        165000,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "pm-3",
        "COFFEE",
        "IDR",
        50000,
        "qris",
        "completed",
        "2026-07-10",
    );
    let rows = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 3, "cash appears once per currency");
    let cash_usd = rows
        .iter()
        .find(|r| r.payment_method == "cash" && r.currency == "USD")
        .unwrap();
    assert_eq!(cash_usd.total_minor, 1000);
    let cash_idr = rows
        .iter()
        .find(|r| r.payment_method == "cash" && r.currency == "IDR")
        .unwrap();
    assert_eq!(cash_idr.total_minor, 165000);
}

#[test]
fn voided_sales_summary_groups_by_currency() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('v-usd-1', 1000,   'USD', 1, 'voided', '2026-07-10T09:00:00Z'),
            ('v-usd-2', 500,    'USD', 1, 'voided', '2026-07-11T09:00:00Z'),
            ('v-idr-1', 165000, 'IDR', 1, 'voided', '2026-07-11T09:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .voided_sales_summary("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 2);
    let usd_row = rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(usd_row.void_count, 2);
    assert_eq!(usd_row.void_total_minor, 1500);
    let idr_row = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(idr_row.void_count, 1);
    assert_eq!(idr_row.void_total_minor, 165000);
}

// ── REP-05 (rewrite half): sale-line product snapshots ─────────────
//
// sale_lines now stores product_id / product_name / category_id at
// sale creation. Reports read the snapshot first and fall back to the
// mutable products join for legacy rows, so renaming a product,
// moving it between categories, or reusing a deleted product's sku
// can no longer relabel historical revenue.

/// Seed a product with a real name + optional category and one
/// completed sale; returns the sale id.
fn seed_named_sale(
    conn: &Connection,
    sku: &str,
    name: &str,
    category: Option<&str>,
    qty: i64,
    unit: i64,
) -> String {
    let s = store(conn);
    let money = Money {
        minor_units: unit,
        currency: usd(),
    };
    s.create_product(sku, name, money, category, None, 100, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
    sale.id
}

#[test]
fn create_sale_snapshots_product_identity_on_lines() {
    let conn = fresh();
    store(&conn)
        .create_category("cat-drinks", "Drinks", "#00f", "")
        .unwrap();
    seed_named_sale(&conn, "SNAP-1", "Caffe Latte", Some("cat-drinks"), 1, 500);
    let (pid, pname, cid): (Option<String>, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT product_id, product_name, category_id FROM sale_lines WHERE sku = 'SNAP-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    let product_id: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SNAP-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(pid.as_deref(), Some(product_id.as_str()));
    assert_eq!(pname.as_deref(), Some("Caffe Latte"));
    assert_eq!(cid.as_deref(), Some("cat-drinks"));
}

#[test]
fn top_products_keeps_snapshot_name_after_rename() {
    let conn = fresh();
    let s = store(&conn);
    seed_named_sale(&conn, "RN-1", "Caffe Latte", None, 2, 500);
    conn.execute(
        "UPDATE products SET name = 'Caffè Mocha' WHERE sku = 'RN-1'",
        [],
    )
    .unwrap();
    let rows = s
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].name, "Caffe Latte",
        "historical revenue must keep the name the product had at sale time"
    );
    assert_eq!(rows[0].total_minor, 1000);
}

#[test]
fn category_breakdown_keeps_snapshot_category_after_move() {
    let conn = fresh();
    let s = store(&conn);
    s.create_category("cat-drinks", "Drinks", "#00f", "")
        .unwrap();
    s.create_category("cat-food", "Food", "#f00", "").unwrap();
    seed_named_sale(&conn, "MV-1", "Latte", Some("cat-drinks"), 1, 500);
    // Move the product to another category AFTER the sale.
    conn.execute(
        "UPDATE products SET category_id = 'cat-food' WHERE sku = 'MV-1'",
        [],
    )
    .unwrap();
    let rows = s.category_breakdown("2000-01-01", "2099-12-31").unwrap();
    assert_eq!(rows.len(), 1, "the sale must not move to Food");
    assert_eq!(rows[0].category_id.as_deref(), Some("cat-drinks"));
    assert_eq!(rows[0].category_name, "Drinks");
    assert_eq!(rows[0].total_minor, 500);
}

#[test]
fn top_products_splits_rows_when_sku_is_reused() {
    let conn = fresh();
    let s = store(&conn);
    seed_named_sale(&conn, "REUSE", "Old Widget", None, 1, 400);
    conn.execute("DELETE FROM products WHERE sku = 'REUSE'", [])
        .unwrap();
    seed_named_sale(&conn, "REUSE", "New Widget", None, 1, 600);
    let rows = s
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 2, "each sale era keeps its own snapshot label");
    let old = rows.iter().find(|r| r.name == "Old Widget").unwrap();
    let new = rows.iter().find(|r| r.name == "New Widget").unwrap();
    assert_eq!(old.total_minor, 400);
    assert_eq!(new.total_minor, 600);
}

#[test]
fn reports_fall_back_to_join_for_legacy_null_snapshots() {
    // Rows written before the snapshot migration have NULL snapshots;
    // reports must keep working via the products join (best-effort
    // labelling, identical to pre-fix behavior).
    let conn = fresh();
    let s = store(&conn);
    seed_named_sale(&conn, "LEG-1", "Legacy Name", None, 1, 700);
    conn.execute(
        "UPDATE sale_lines SET product_id = NULL, product_name = NULL, category_id = NULL WHERE sku = 'LEG-1'",
        [],
    )
    .unwrap();
    let rows = s
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Legacy Name");
    assert_eq!(rows[0].total_minor, 700);
}

// ── REP-03: store-timezone bucketing ───────────────────────────────
//
// Contract: locations.timezone holds a FIXED UTC OFFSET string
// ('+HH:MM' / '-HH:MM' / 'UTC'). IANA names are NOT interpreted (no
// tzdata dependency in core) — anything unparseable falls back to UTC
// so a misconfigured store never silently shifts money into wrong
// buckets without an obvious audit trail. All report date bucketing
// uses DATE(created_at, <offset>) and the UI submits store-local
// boundary dates.

fn set_primary_store_tz(conn: &Connection, tz: &str) {
    conn.execute(
        "INSERT INTO locations (id, name, timezone, is_primary)
         VALUES ('store-tz', 'TZ Store', ?1, 1)
         ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone",
        params![tz],
    )
    .unwrap();
}

fn seed_sale_at_full(conn: &Connection, id: &str, total: i64, currency: &str, at: &str) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at)
         VALUES (?1, ?2, ?3, 1, 'completed', ?4)",
        params![id, total, currency, at],
    )
    .unwrap();
}

#[test]
fn daily_revenue_buckets_by_store_timezone() {
    let conn = fresh();
    let s = store(&conn);
    set_primary_store_tz(&conn, "+01:00");
    // 23:30Z is 00:30 next day in UTC+1 — the sale belongs to 07-11.
    seed_sale_at_full(&conn, "tz-d1", 5000, "USD", "2026-07-10T23:30:00.000Z");
    let rows = s.daily_revenue("2026-07-11", "2026-07-11").unwrap();
    assert_eq!(
        rows.len(),
        1,
        "a UTC+1 store's day must include the 23:30Z sale"
    );
    assert!(
        rows[0].date.starts_with("2026-07-11"),
        "got {}",
        rows[0].date
    );
    assert_eq!(rows[0].total_minor, 5000);
}

#[test]
fn hourly_heatmap_shifts_hours_with_store_timezone() {
    let conn = fresh();
    let s = store(&conn);
    set_primary_store_tz(&conn, "+02:00");
    // Monday 22:30Z → Tuesday 00:30 local. %w: 0=Sun → Tuesday = 2.
    seed_sale_at_full(&conn, "tz-h1", 1000, "USD", "2026-07-06T22:30:00.000Z");
    let rows = s.hourly_heatmap("2026-07-06", "2026-07-07").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].day_of_week, 2, "store-local day must be Tuesday");
    assert_eq!(rows[0].hour, 0, "store-local hour must be 00");
}

#[test]
fn weekly_revenue_week_key_shifts_across_store_timezone() {
    let conn = fresh();
    let s = store(&conn);
    set_primary_store_tz(&conn, "-05:00");
    // Monday 01:00Z → Sunday 20:00 local → the PREVIOUS Monday-first week.
    seed_sale_at_full(&conn, "tz-w1", 3000, "USD", "2026-07-06T01:00:00.000Z");
    let rows = s.weekly_revenue("2026-06-29", "2026-07-05").unwrap();
    assert_eq!(
        rows.len(),
        1,
        "the sale lands in the week starting 2026-06-29 for UTC-5"
    );
    assert!(rows[0].week_start.starts_with("2026-06-29"));
    assert_eq!(rows[0].total_minor, 3000);
}

#[test]
fn refunds_net_in_store_timezone() {
    let conn = fresh();
    let s = store(&conn);
    set_primary_store_tz(&conn, "+03:00");
    seed_sale_at_full(&conn, "tz-r1", 9000, "USD", "2026-07-01T08:00:00.000Z");
    // 22:00Z is 01:00 next day at UTC+3 → the refund belongs to 07-11.
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at)
         VALUES ('tz-rf1', 'tz-r1', 500, 'USD', 'user-1', '2026-07-10T22:00:00.000Z')",
        [],
    )
    .unwrap();
    let rows = s.daily_revenue("2026-07-11", "2026-07-11").unwrap();
    assert_eq!(rows.len(), 1, "refund-only store-local day must appear");
    assert_eq!(rows[0].refund_minor, 500);
    assert_eq!(rows[0].total_minor, 0);
    assert_eq!(rows[0].net_revenue_minor, -500);
}

#[test]
fn report_rejects_malformed_date_bounds() {
    let conn = fresh();
    let s = store(&conn);
    for bad in [
        "2026-7-01",
        "2026-07-1",
        "20260701",
        "2026-13-01",
        "2026-07-32",
        "",
    ] {
        let err = s
            .daily_revenue(bad, "2026-07-31")
            .expect_err(&format!("{bad:?} must be rejected"));
        assert!(
            matches!(err, crate::CoreError::Validation { .. }),
            "expected Validation for {bad:?}, got {err:?}"
        );
    }
    // Valid bounds still accepted.
    s.daily_revenue("2026-07-01", "2026-07-31").unwrap();
}

#[test]
fn iana_timezone_names_resolve_to_the_store_local_day() {
    // REVERSES the pre-C6 contract (was:
    // `iana_timezone_names_fall_back_to_utc`). That assertion — "unparseable
    // timezone must not shift buckets" — is *why this bug survived*: it pinned
    // the read path to a behaviour no real store can reach. The only writers of
    // `locations.timezone` store an IANA name (the setup wizard hardcodes
    // `Asia/Jakarta`; the bridge accepts only the three Indonesian zones plus
    // `UTC`), so the value the write path produces was the value this path
    // rejected, and every WIB store's revenue bucketed in UTC. An explicit
    // `+07:00` was already honoured — see `daily_revenue_buckets_by_store_timezone`
    // — so the fix is that the name resolves to that same offset.
    //
    // Asia/Jakarta is UTC+7: 2026-07-10T23:30:00Z is 2026-07-11T06:30 WIB and
    // belongs to the 11th, not the UTC 10th.
    let conn = fresh();
    let s = store(&conn);
    set_primary_store_tz(&conn, "Asia/Jakarta");
    seed_sale_at_full(&conn, "tz-i1", 5000, "USD", "2026-07-10T23:30:00.000Z");
    let rows = s.daily_revenue("2026-07-11", "2026-07-11").unwrap();
    assert_eq!(
        rows.len(),
        1,
        "an IANA store zone must bucket on its own local day, not UTC"
    );
    assert_eq!(rows[0].total_minor, 5000);
    // And the UTC day it used to be filed under no longer carries it.
    let utc_rows = s.daily_revenue("2026-07-10", "2026-07-10").unwrap();
    assert_eq!(
        utc_rows.iter().map(|r| r.total_minor).sum::<i64>(),
        0,
        "the 23:30Z sale must no longer be bucketed on the UTC day"
    );
}

#[test]
fn no_store_profile_defaults_to_utc() {
    let conn = fresh();
    let s = store(&conn);
    seed_sale_at_full(&conn, "tz-n1", 5000, "USD", "2026-07-10T23:30:00.000Z");
    let rows = s.daily_revenue("2026-07-10", "2026-07-10").unwrap();
    assert_eq!(rows.len(), 1);
}

/// `REPORT-PRODUCT-JOIN-CROSSES-TENANTS-01` (core arm): `products` is unique on
/// `(tenant_id, sku)`, so a SKU can exist twice in one file. The report joined on
/// the SKU alone, matching both rows and multiplying every SUM.
#[test]
fn top_products_does_not_multiply_a_line_whose_sku_exists_in_two_tenants() {
    let conn = fresh();
    seed_completed_sale(&conn, "DUP-T", 2, 350);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('t2-dupt', 'DUP-T', 'other tenant', 350, 'USD', 't2', 900)",
        [],
    )
    .unwrap();

    let rows = store(&conn)
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 1, "one product, one row");
    assert_eq!(
        rows[0].total_qty, 2,
        "the sold units must not be counted once per tenant sharing the SKU"
    );
    assert_eq!(rows[0].total_minor, 700);
}

/// TOP-PRODUCTS-IGNORES-REFUNDS-01: `top_products` sums sale lines as sold, with no
/// refund netting — the shift report (REP-08) and menu engineering both subtract
/// returned units, so the "best seller" ranking disagreed with the money shown one
/// screen over. A refunded unit is not a unit sold, and its goods value is not revenue.
#[test]
fn top_products_nets_refunded_units() {
    let conn = fresh();
    let sale_id = seed_completed_sale(&conn, "NAT", 3, 1000);
    refund_units(&conn, &sale_id, "NAT", 1, 1000);

    let rows = store(&conn)
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_qty, 2, "one of the three units was returned");
    assert_eq!(
        rows[0].total_minor, 2000,
        "the returned unit's 1000 is not revenue"
    );
}

/// REPORT-PRODUCT-JOIN-CROSSES-TENANTS-01 (core residual): the COGS join matched
/// `products` by bare SKU, and the per-tenant unique rebuild
/// (`20260831_per_tenant_unique_rebuild.sql`) deliberately allows two tenants to
/// own the same SKU. In a local database that holds more than one tenant — demo
/// workspaces inside the main DB, an imported or synchronised store — the LEFT
/// JOIN then matched EVERY tenant's row and the COGS sum multiplied: the same
/// cost counted once per tenant, understating the day's profit.
#[test]
fn daily_revenue_counts_cost_from_the_sales_own_tenant_product() {
    let conn = fresh();
    seed_completed_sale(&conn, "TEA", 1, 500);
    conn.execute("UPDATE products SET cost_minor = 100 WHERE sku = 'TEA'", [])
        .unwrap();
    // A second tenant with the same SKU at a different cost: the per-tenant
    // unique index allows (tenant_id, sku) duplicates, so one database can hold
    // both rows — which is exactly what the bare-SKU join multiplied.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor,
                               created_at, updated_at)
         SELECT 'p-other-tenant', sku, name, price_minor, currency, 'tenant-b', 900,
                created_at, updated_at
         FROM products WHERE sku = 'TEA'",
        [],
    )
    .unwrap();

    let rows = store(&conn)
        .daily_revenue("2000-01-01", "2099-12-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].cogs_minor, 100,
        "COGS must come from the sale's OWN tenant product; matching every tenant's \
         row by SKU sums 100 + 900 and overstates cost"
    );
}

#[test]
fn money_bounds_category_breakdown_overflow_refused_not_wrapped() {
    // Two categories each totalling i64::MAX: the per-currency grand total
    // used for percentages must refuse, not wrap.
    let conn = fresh();
    let s = store(&conn);
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour) VALUES ('cat-a', 'A', '#fff'), ('cat-b', 'B', '#000');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sale-cat', 0, 'USD', 2, 'completed', '2026-07-01T00:00:00.000Z', '2026-07-01T00:00:00.000Z');",
    )
    .unwrap();
    for (pos, (id, cat)) in [("sl-a", "cat-a"), ("sl-b", "cat-b")].iter().enumerate() {
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, category_id)
             VALUES (?1, 'sale-cat', 'X', 1, ?2, ?2, 'USD', ?3, ?4)",
            rusqlite::params![id, i64::MAX, i64::try_from(pos).unwrap() + 1, cat],
        )
        .unwrap();
    }
    assert!(s.category_breakdown("2000-01-01", "2099-12-31").is_err());
}

/// Mutation pin (margin guard `net > 0`): a day whose refunds exactly
/// cancel its completed revenue has net 0, so the margin denominator is
/// zero. The report must show a 0.0% margin there — dividing by the zero
/// net would yield NaN (0/0) on the printed sheet. A second currency with
/// unrefunded revenue and a voided sale in the first currency pin that
/// only the zero-net row is zeroed.
#[test]
fn daily_revenue_zero_net_margin_is_zero_not_nan() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "zn-usd", 2000, "USD", "2026-07-10");
    seed_refund_at(&conn, "zn-rf", "zn-usd", 2000, "USD", "2026-07-10");
    seed_completed_sale_at(&conn, "zn-idr", 5000, "IDR", "2026-07-10");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at)
         VALUES ('zn-void', 9999, 'USD', 1, 'voided', '2026-07-10T10:00:00Z')",
        [],
    )
    .unwrap();
    let rows = store(&conn)
        .daily_revenue("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 2);
    let usd_row = rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(usd_row.total_minor, 2000, "voided sale is not revenue");
    assert_eq!(usd_row.sale_count, 1);
    assert_eq!(usd_row.refund_minor, 2000);
    assert_eq!(usd_row.net_revenue_minor, 0);
    assert_eq!(usd_row.gross_profit_minor, 0);
    assert_eq!(
        usd_row.gross_margin_percent, 0.0,
        "zero net revenue has a zero margin, never NaN"
    );
    let idr_row = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(idr_row.net_revenue_minor, 5000);
    assert_eq!(idr_row.gross_margin_percent, 100.0);
}

/// Mutation pin (tender remainder `total - leg_total`): when a split
/// sale's recorded legs fall SHORT of its total, the shortfall lands in a
/// remainder row under the header so the breakdown still sums to
/// completed revenue. No earlier fixture had leg_total < total_minor, so
/// flipping the remainder's sign survived the whole reports suite.
#[test]
fn payment_method_breakdown_shortfall_remainder_sums_to_revenue() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('short', 1000, 'USD', 1, 'completed', 'split', '2026-07-10T09:00:00Z'),
            ('plain', 500,  'USD', 1, 'completed', 'cash',  '2026-07-11T09:00:00Z'),
            ('gone',  7777, 'USD', 1, 'voided',    'split', '2026-07-12T09:00:00Z');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
            ('short-cash', 'short', 'cash', 300, 'USD', '2026-07-10T09:00:00Z'),
            ('short-card', 'short', 'card', 300, 'USD', '2026-07-10T09:00:00Z'),
            ('plain-cash', 'plain', 'cash', 500, 'USD', '2026-07-11T09:00:00Z'),
            ('gone-cash',  'gone',  'cash', 7777, 'USD', '2026-07-12T09:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    let by = |m: &str| rows.iter().find(|r| r.payment_method == m).unwrap();
    assert_eq!(by("cash").total_minor, 800, "300 split leg + 500 cash sale");
    assert_eq!(by("cash").sale_count, 2);
    assert_eq!(by("card").total_minor, 300);
    assert_eq!(by("card").sale_count, 1);
    assert_eq!(
        by("split").total_minor,
        400,
        "1000 total - 600 recorded legs is the remainder, not their sum"
    );
    assert_eq!(by("split").sale_count, 1);
    assert_eq!(
        rows.iter().map(|r| r.total_minor).sum::<i64>(),
        1500,
        "rows sum to completed revenue; the voided sale contributes nothing"
    );
}

/// Mutation pin (customer-split prior-sale bound `< start`): a customer
/// whose FIRST completed sale falls exactly on the range start is new —
/// that sale is inside the range, not before it. Counting it as a prior
/// sale (`<= start`) would file every range-opening first visit as
/// returning. A voided pre-range sale is not a prior visit either.
#[test]
fn customer_split_first_sale_on_range_start_is_new() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES
            ('cust-edge',  'Edge',  '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('cust-prior', 'Prior', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('cust-void',  'Void',  '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at) VALUES
            ('edge-1',  100, 'USD', 1, 'completed', 'cust-edge',  '2026-07-01T09:00:00Z'),
            ('edge-2',  100, 'USD', 1, 'completed', 'cust-edge',  '2026-07-05T09:00:00Z'),
            ('prior-0', 100, 'USD', 1, 'completed', 'cust-prior', '2026-06-30T09:00:00Z'),
            ('prior-1', 100, 'USD', 1, 'completed', 'cust-prior', '2026-07-02T09:00:00Z'),
            ('void-0',  100, 'USD', 1, 'voided',    'cust-void',  '2026-06-15T09:00:00Z'),
            ('void-1',  100, 'USD', 1, 'completed', 'cust-void',  '2026-07-03T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .customer_split("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(
        row.new_count, 2,
        "first sale on the range start, and first completed sale after a void, are both new"
    );
    assert_eq!(
        row.returning_count, 1,
        "only the customer with a completed sale before the range returns"
    );
}

/// Mutation pins (weekly ORDER BY / FULL OUTER / refund-join currency /
/// COUNT(*)): weeks ascend, a refund-only week still produces a row, a USD
/// refund never nets the IDR row of the same week, and two sales in one
/// week count as two. Each clause survived the prior suite alone: the
/// multi-week fixture had equal totals and no week_start assertion, and
/// every refund fixture shared its bucket with a same-currency sale.
#[test]
fn weekly_revenue_refund_only_week_per_currency_order_and_count() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "wm-w1", 1000, "USD", "2026-07-06");
    seed_completed_sale_at(&conn, "wm-w2", 2000, "USD", "2026-07-07");
    seed_completed_sale_at(&conn, "wm-w3", 5000, "IDR", "2026-07-07");
    seed_completed_sale_at(&conn, "wm-w4", 700, "USD", "2026-07-13");
    seed_refund_at(&conn, "wm-wrf", "wm-w1", 300, "USD", "2026-07-08");
    seed_refund_at(&conn, "wm-wrf2", "wm-w1", 400, "USD", "2026-07-21");
    let rows = store(&conn)
        .weekly_revenue("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 4, "refund-only week must produce a row");
    assert_eq!(rows[0].week_start, "2026-07-06", "weeks ascend");
    assert_eq!(rows[3].week_start, "2026-07-20");
    let usd = rows
        .iter()
        .find(|r| r.week_start == "2026-07-06" && r.currency == "USD")
        .unwrap();
    assert_eq!((usd.total_minor, usd.sale_count), (3000, 2));
    assert_eq!((usd.refund_minor, usd.net_revenue_minor), (300, 2700));
    let idr = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!((idr.refund_minor, idr.net_revenue_minor), (0, 5000));
    let refund_only = &rows[3];
    assert_eq!(
        (
            refund_only.total_minor,
            refund_only.sale_count,
            refund_only.refund_minor,
            refund_only.net_revenue_minor
        ),
        (0, 0, 400, -400)
    );
}

/// Mutation pins (monthly FULL OUTER / refund-join currency / status /
/// COUNT(*)): the monthly twins of the weekly clauses above, plus a
/// voided sale that must not become a month of revenue.
#[test]
fn monthly_revenue_refund_only_month_per_currency_status_and_count() {
    let conn = fresh();
    seed_completed_sale_at(&conn, "wm-m1", 1000, "USD", "2026-01-05");
    seed_completed_sale_at(&conn, "wm-m2", 2000, "USD", "2026-01-20");
    seed_completed_sale_at(&conn, "wm-m3", 5000, "IDR", "2026-01-20");
    seed_refund_at(&conn, "wm-mrf", "wm-m1", 300, "USD", "2026-01-21");
    seed_refund_at(&conn, "wm-mrf2", "wm-m1", 400, "USD", "2026-02-10");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at)
         VALUES ('wm-void', 9999, 'USD', 1, 'voided', '2026-03-05T09:00:00Z')",
        [],
    )
    .unwrap();
    let rows = store(&conn)
        .monthly_revenue("2026-01-01", "2026-03-31")
        .unwrap();
    assert_eq!(
        rows.len(),
        3,
        "refund-only month rows; voided month does not"
    );
    assert_eq!(rows[2].month, "2026-02");
    let usd = rows
        .iter()
        .find(|r| r.month == "2026-01" && r.currency == "USD")
        .unwrap();
    assert_eq!((usd.total_minor, usd.sale_count), (3000, 2));
    assert_eq!((usd.refund_minor, usd.net_revenue_minor), (300, 2700));
    let idr = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!((idr.refund_minor, idr.net_revenue_minor), (0, 5000));
    assert_eq!(
        (
            rows[2].total_minor,
            rows[2].sale_count,
            rows[2].net_revenue_minor
        ),
        (0, 0, -400)
    );
}

/// Mutation pins (weekly+monthly COGS currency, monthly refunded-cost):
/// COGS is summed per currency — dropping the currency correlation counts
/// both currencies' cost in each row — and a refunded unit's cost leaves
/// monthly COGS exactly as it leaves daily/weekly COGS.
#[test]
fn weekly_and_monthly_cogs_are_per_currency_net_of_refunded_cost() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('cg-usd', 4000, 'USD', 1, 'completed', '2026-07-10T09:00:00Z'),
            ('cg-idr', 9000, 'IDR', 1, 'completed', '2026-07-10T09:00:00Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, cost_minor) VALUES
            ('cg-sl-usd', 'cg-usd', 'CG-A', 4, 1000, 4000, 'USD', 0, 400),
            ('cg-sl-idr', 'cg-idr', 'CG-B', 3, 3000, 9000, 'IDR', 0, 1000);
         INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at)
            VALUES ('cg-rf', 'cg-usd', 1000, 'USD', 'user-1', '2026-07-11T12:00:00Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
            VALUES ('cg-rl', 'cg-rf', 'cg-sl-usd', 'CG-A', 1, 1000, 1000, 'USD');",
    )
    .unwrap();
    let s = store(&conn);
    let weekly = s.weekly_revenue("2026-07-01", "2026-07-31").unwrap();
    let monthly = s.monthly_revenue("2026-07-01", "2026-07-31").unwrap();
    for (label, usd_cogs, idr_cogs) in [
        (
            "weekly",
            weekly
                .iter()
                .find(|r| r.currency == "USD")
                .unwrap()
                .cogs_minor,
            weekly
                .iter()
                .find(|r| r.currency == "IDR")
                .unwrap()
                .cogs_minor,
        ),
        (
            "monthly",
            monthly
                .iter()
                .find(|r| r.currency == "USD")
                .unwrap()
                .cogs_minor,
            monthly
                .iter()
                .find(|r| r.currency == "IDR")
                .unwrap()
                .cogs_minor,
        ),
    ] {
        assert_eq!(usd_cogs, 1200, "{label}: 3 unrefunded USD units at 400");
        assert_eq!(idr_cogs, 3000, "{label}: IDR cost only, no USD cost");
    }
}

/// Mutation pins (top-products sku tiebreak / limit clamp / margin guard /
/// status): equal-revenue products order by sku ascending, a zero limit
/// clamps to one row rather than none, a fully refunded product shows a
/// 0.0% margin (never NaN), and a voided sale's line is not a top product.
#[test]
fn top_products_tiebreak_limit_clamp_zero_margin_and_status() {
    let conn = fresh();
    seed_sale_with_line(
        &conn,
        "tp-b",
        "BBB",
        "USD",
        500,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "tp-a",
        "AAA",
        "USD",
        500,
        "cash",
        "completed",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "tp-v",
        "CCC",
        "USD",
        9999,
        "cash",
        "voided",
        "2026-07-10",
    );
    seed_sale_with_line(
        &conn,
        "tp-z",
        "DDD",
        "USD",
        1000,
        "cash",
        "completed",
        "2026-07-10",
    );
    conn.execute_batch(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at)
            VALUES ('tp-rf', 'tp-z', 1000, 'USD', 'user-1', '2026-07-11T12:00:00Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
            VALUES ('tp-rl', 'tp-rf', 'sl-tp-z', 'DDD', 1, 1000, 1000, 'USD');",
    )
    .unwrap();
    let s = store(&conn);
    let rows = s
        .top_products("2026-07-01", "2026-07-31", 10, "revenue")
        .unwrap();
    let skus: Vec<&str> = rows.iter().map(|r| r.sku.as_str()).collect();
    assert_eq!(skus, ["AAA", "BBB", "DDD"], "tie by sku asc; voided absent");
    let zero = &rows[2];
    assert_eq!((zero.total_qty, zero.total_minor), (0, 0));
    assert_eq!(zero.gross_margin_percent, 0.0, "zero total, zero margin");
    let clamped = s
        .top_products("2026-07-01", "2026-07-31", 0, "revenue")
        .unwrap();
    assert_eq!(clamped.len(), 1, "limit 0 clamps to 1");
    assert_eq!(clamped[0].sku, "AAA");
}

/// Mutation pins (category COUNT(DISTINCT sale) / refund netting / status /
/// percentage guard): two lines of one sale in one category are one sale,
/// category revenue is net of refunds, a voided line contributes nothing,
/// and a currency whose categories net to zero shows 0.0%, never NaN.
#[test]
fn category_breakdown_distinct_sales_refund_net_status_zero_percentage() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour) VALUES
            ('cat-x', 'X', '#fff'), ('cat-zero', 'Zero', '#000');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('cb-s1', 3000, 'USD', 2, 'completed', '2026-07-10T09:00:00Z'),
            ('cb-void', 9999, 'USD', 1, 'voided', '2026-07-10T09:00:00Z'),
            ('cb-idr', 1000, 'IDR', 1, 'completed', '2026-07-10T09:00:00Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, category_id) VALUES
            ('cb-l1', 'cb-s1', 'CB-A', 1, 1000, 1000, 'USD', 0, 'cat-x'),
            ('cb-l2', 'cb-s1', 'CB-B', 1, 2000, 2000, 'USD', 1, 'cat-x'),
            ('cb-lv', 'cb-void', 'CB-V', 1, 9999, 9999, 'USD', 0, 'cat-x'),
            ('cb-lz', 'cb-idr', 'CB-Z', 1, 1000, 1000, 'IDR', 0, 'cat-zero');
         INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at) VALUES
            ('cb-rf', 'cb-s1', 500, 'USD', 'user-1', '2026-07-11T12:00:00Z'),
            ('cb-rfz', 'cb-idr', 1000, 'IDR', 'user-1', '2026-07-11T12:00:00Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) VALUES
            ('cb-rl', 'cb-rf', 'cb-l1', 'CB-A', 1, 500, 500, 'USD'),
            ('cb-rlz', 'cb-rfz', 'cb-lz', 'CB-Z', 1, 1000, 1000, 'IDR');",
    )
    .unwrap();
    let rows = store(&conn)
        .category_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 2);
    let x = rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(
        x.total_minor, 2500,
        "3000 gross - 500 refund; voided absent"
    );
    assert_eq!(x.sale_count, 1, "two lines, one sale");
    assert_eq!(x.percentage, 100.0);
    let zero = rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(zero.total_minor, 0);
    assert_eq!(zero.percentage, 0.0, "zero grand total, zero percentage");
}

/// Mutation pin (inventory-trend refund netting): a returned unit went
/// back on the shelf, so the trend counts units that stayed sold; a
/// voided sale's units were never sold at all.
#[test]
fn inventory_trend_nets_refunded_units_and_excludes_voided() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('it-s1', 5000, 'USD', 1, 'completed', '2026-07-10T09:00:00Z'),
            ('it-void', 9900, 'USD', 1, 'voided', '2026-07-10T09:00:00Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('it-l1', 'it-s1', 'IT-A', 5, 1000, 5000, 'USD', 0),
            ('it-lv', 'it-void', 'IT-V', 99, 100, 9900, 'USD', 0);
         INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at)
            VALUES ('it-rf', 'it-s1', 2000, 'USD', 'user-1', '2026-07-11T12:00:00Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
            VALUES ('it-rl', 'it-rf', 'it-l1', 'IT-A', 2, 1000, 2000, 'USD');",
    )
    .unwrap();
    let rows = store(&conn)
        .inventory_trend("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].date, "2026-07-10");
    assert_eq!(rows[0].units_sold, 3, "5 sold - 2 returned; voided absent");
}

// ── Mutation pins: sales_summary + inventory_turnover (2026-12-29) ──
//
// Manual mutation round over `reports/sales_summary.rs` and
// `inventory_turnover`: 19 mutants, 3 killed by the prior suite
// (heatmap currency grouping, cash-change MIN, remainder `<`), 16
// survived — every status predicate, both range endpoints, tender
// header normalization, the voided-items limit clamp, the discounts
// top-5 limit, and the table empty-string guard could be deleted
// without a test noticing. The tests below kill those survivors and
// pin the turnover refund netting its trend twin already had.

/// Mutation pins (heatmap/voided-summary/basket status + endpoints):
/// a voided sale on the range END day is not demand, not a basket, and
/// is exactly the void the summary counts; sales on both endpoints are
/// inside, the day after the end is not.
#[test]
fn sales_summary_status_and_range_endpoints() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('ss-start', 1000, 'USD', 2, 'completed', '2026-07-01T09:00:00Z'),
            ('ss-end',   2000, 'USD', 4, 'completed', '2026-07-31T09:00:00Z'),
            ('ss-void',  9999, 'USD', 9, 'voided',    '2026-07-31T09:00:00Z'),
            ('ss-after', 5000, 'USD', 7, 'completed', '2026-08-01T09:00:00Z');",
    )
    .unwrap();
    let s = store(&conn);

    let heat = s.hourly_heatmap("2026-07-01", "2026-07-31").unwrap();
    assert_eq!(heat.len(), 2, "start and end days, one cell each: {heat:?}");
    assert_eq!(
        heat.iter().map(|r| r.total_minor).sum::<i64>(),
        3000,
        "voided 9999 and next-day 5000 are not demand"
    );
    assert!(heat.iter().all(|r| r.sale_count == 1));

    let voids = s.voided_sales_summary("2026-07-01", "2026-07-31").unwrap();
    assert_eq!(voids.len(), 1);
    assert_eq!(
        (voids[0].void_count, voids[0].void_total_minor),
        (1, 9999),
        "the void on the end day itself counts"
    );

    let trend = s.basket_size_trend("2026-07-01", "2026-07-31").unwrap();
    assert_eq!(trend.len(), 2);
    assert_eq!(
        (trend[0].date.as_str(), trend[0].avg_line_count),
        ("2026-07-01", 2.0)
    );
    assert_eq!(
        (
            trend[1].date.as_str(),
            trend[1].sale_count,
            trend[1].avg_line_count
        ),
        ("2026-07-31", 1, 4.0),
        "the voided 9-line sale is not a basket"
    );
}

/// Mutation pins (tender header normalization): legacy headers arrive
/// padded and cased (`' CASH '`), blank, or NULL. All cash spellings are
/// one bucket; blank and NULL are `other`, never an empty segment.
#[test]
fn payment_method_breakdown_normalizes_legacy_headers() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('pm-1', 1000, 'USD', 1, 'completed', ' CASH ', '2026-07-10T09:00:00Z'),
            ('pm-2',  500, 'USD', 1, 'completed', 'cash',   '2026-07-10T10:00:00Z'),
            ('pm-3',  300, 'USD', 1, 'completed', '',       '2026-07-10T11:00:00Z'),
            ('pm-4',  200, 'USD', 1, 'completed', NULL,     '2026-07-10T12:00:00Z'),
            ('pm-5',  400, 'USD', 1, 'completed', ' Card',  '2026-07-10T13:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .payment_method_breakdown("2026-07-01", "2026-07-31")
        .unwrap();
    let by = |m: &str| rows.iter().find(|r| r.payment_method == m).unwrap();
    assert_eq!(rows.len(), 3, "no padded/cased/empty segments: {rows:?}");
    assert_eq!((by("cash").total_minor, by("cash").sale_count), (1500, 2));
    assert_eq!((by("other").total_minor, by("other").sale_count), (500, 2));
    assert_eq!((by("card").total_minor, by("card").sale_count), (400, 1));
}

/// Mutation pin (piutang endpoints): repayments on the first and last
/// day of the range are collected in it; the neighbouring days are not.
#[test]
fn piutang_collections_include_both_range_endpoints() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) \
         VALUES ('c1', 'c1', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor,
                                 currency, paid_minor, status, created_at, updated_at) VALUES
            ('r1', 'default', 'c1', 'pos', 'INV-1', 100000, 'IDR', 40000, 'partial',
             '2026-06-01T09:00:00Z', '2026-06-01T09:00:00Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at) VALUES
            ('p-before', 'default', 'r1', 888, 'IDR', 'cash', '2026-06-30T10:00:00Z'),
            ('p-first',  'default', 'r1', 100, 'IDR', 'cash', '2026-07-01T10:00:00Z'),
            ('p-last',   'default', 'r1', 200, 'IDR', 'cash', '2026-07-31T10:00:00Z'),
            ('p-after',  'default', 'r1', 999, 'IDR', 'cash', '2026-08-01T10:00:00Z');",
    )
    .unwrap();
    let rows = store(&conn)
        .piutang_collections("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].total_minor, rows[0].payment_count),
        (300, 2),
        "first + last day only"
    );
}

/// Mutation pins (voided-items status + limit clamp): a completed
/// sale's lines are not voided items however large, and a zero limit
/// clamps to the single most-voided line instead of returning none.
#[test]
fn voided_items_excludes_completed_and_clamps_zero_limit() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('vi-void', 300,  'USD', 2, 'voided',    '2026-07-10T09:00:00Z'),
            ('vi-done', 9900, 'USD', 1, 'completed', '2026-07-10T10:00:00Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, product_name) VALUES
            ('vi-l1', 'vi-void', 'VA', 2, 100, 200, 'USD', 0, 'Voided Alpha'),
            ('vi-l2', 'vi-void', 'VB', 1, 100, 100, 'USD', 1, 'Voided Beta'),
            ('vi-l3', 'vi-done', 'CA', 99, 100, 9900, 'USD', 0, 'Completed Alpha');",
    )
    .unwrap();
    let s = store(&conn);
    let rows = s.voided_items("2026-07-01", "2026-07-31", 5).unwrap();
    assert_eq!(rows.len(), 2, "completed lines are not voids: {rows:?}");
    assert_eq!((rows[0].name.as_str(), rows[0].qty), ("Voided Alpha", 2));
    let clamped = s.voided_items("2026-07-01", "2026-07-31", 0).unwrap();
    assert_eq!(clamped.len(), 1, "limit 0 clamps to 1");
    assert_eq!(clamped[0].name, "Voided Alpha");
}

/// Mutation pin (customer-split range status): a customer whose only
/// in-range sale was voided never visited; a first completed sale on
/// the range end day is new.
#[test]
fn customer_split_ignores_voided_only_customers() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES
            ('cust-voidonly', 'VoidOnly', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('cust-end',      'End',      '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('cust-back',     'Back',     '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at) VALUES
            ('cs-v1', 100, 'USD', 1, 'voided',    'cust-voidonly', '2026-07-10T09:00:00Z'),
            ('cs-e1', 100, 'USD', 1, 'completed', 'cust-end',      '2026-07-31T09:00:00Z'),
            ('cs-b0', 100, 'USD', 1, 'completed', 'cust-back',     '2026-06-15T09:00:00Z'),
            ('cs-b1', 100, 'USD', 1, 'completed', 'cust-back',     '2026-07-10T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .customer_split("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(
        (row.new_count, row.returning_count),
        (1, 1),
        "voided-only is neither new nor returning; end-day first sale is new"
    );
}

/// Mutation pins (discounts status + top-5 limit): voided discounted
/// sales count in neither the share nor the code list however often
/// their code was voided, and only the five most-redeemed codes list.
#[test]
fn discounts_summary_excludes_voided_and_lists_top_five() {
    let conn = fresh();
    // CODE6 redeemed 6 times down to CODE1 once: 21 discounted sales.
    for n in 1..=6_i64 {
        for i in 0..n {
            conn.execute(
                "INSERT INTO sales (id, total_minor, currency, line_count, status, discount_percent, discount_label, created_at)
                 VALUES (?1, 1000, 'USD', 1, 'completed', 10, ?2, '2026-07-10T09:00:00Z')",
                params![format!("ds-{n}-{i}"), format!("CODE{n}")],
            )
            .unwrap();
        }
    }
    for i in 0..7 {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, discount_percent, discount_label, created_at)
             VALUES (?1, 1000, 'USD', 1, 'voided', 10, 'VOIDCODE', '2026-07-10T09:00:00Z')",
            params![format!("ds-void-{i}")],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, discount_percent, discount_label, created_at)
         VALUES ('ds-plain', 1000, 'USD', 1, 'completed', 0, NULL, '2026-07-10T09:00:00Z')",
        [],
    )
    .unwrap();
    let row = store(&conn)
        .discounts_summary("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(
        (row.sale_count, row.discounted_sale_count),
        (22, 21),
        "voided sales are not sales"
    );
    let labels: Vec<&str> = row.codes.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        ["CODE6", "CODE5", "CODE4", "CODE3", "CODE2"],
        "top five by redemption; the voided code never lists"
    );
    assert_eq!(row.codes[0].redeemed_count, 6);
}

/// Mutation pins (table source status + empty table number): a voided
/// table order and a blank table number are not table turns; the turn
/// on the range end day is.
#[test]
fn table_reports_exclude_voided_and_blank_table_numbers() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('tb-end',   1000, 'USD', 1, 'completed', '2026-07-31T09:00:00Z'),
            ('tb-void',  1000, 'USD', 1, 'voided',    '2026-07-31T09:00:00Z'),
            ('tb-blank', 1000, 'USD', 1, 'completed', '2026-07-31T09:00:00Z'),
            ('tb-none',  1000, 'USD', 1, 'completed', '2026-07-31T09:00:00Z');
         INSERT INTO kds_orders (id, sale_id, status, table_number) VALUES
            ('tb-k1', 'tb-end',   'pending', 'T1'),
            ('tb-k2', 'tb-void',  'pending', 'T2'),
            ('tb-k3', 'tb-blank', 'pending', ''),
            ('tb-k4', 'tb-none',  'pending', NULL);",
    )
    .unwrap();
    let s = store(&conn);
    let days = s.table_turnover("2026-07-01", "2026-07-31").unwrap();
    assert_eq!(days.len(), 1);
    assert_eq!(
        (days[0].date.as_str(), days[0].table_orders),
        ("2026-07-31", 1),
        "only the completed end-day table order turns"
    );
    let hours = s.hourly_table_activity("2026-07-01", "2026-07-31").unwrap();
    assert_eq!(hours.len(), 1);
    assert_eq!((hours[0].hour, hours[0].table_orders), (9, 1));
}

/// Mutation pins + twin fix (turnover status, endpoints, refund
/// netting): `inventory_trend` already nets refunded units — a
/// returned unit went back on the shelf — but `inventory_turnover`
/// counted them gross, overstating the turnover ratio the Inventory
/// card divides by stock that includes the return. Voided and
/// out-of-range units never sold; both endpoints did.
#[test]
fn inventory_turnover_nets_refunds_and_excludes_voided() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('to-first', 1000, 'USD', 1, 'completed', '2026-07-01T09:00:00Z'),
            ('to-last',  5000, 'USD', 1, 'completed', '2026-07-31T09:00:00Z'),
            ('to-void',  9900, 'USD', 1, 'voided',    '2026-07-15T09:00:00Z'),
            ('to-after', 7000, 'USD', 1, 'completed', '2026-08-01T09:00:00Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('to-l1', 'to-first', 'TO-A', 1, 1000, 1000, 'USD', 0),
            ('to-l2', 'to-last',  'TO-A', 5, 1000, 5000, 'USD', 0),
            ('to-lv', 'to-void',  'TO-A', 99, 100, 9900, 'USD', 0),
            ('to-l3', 'to-after', 'TO-A', 7, 1000, 7000, 'USD', 0);
         INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at)
            VALUES ('to-rf', 'to-last', 2000, 'USD', 'user-1', '2026-08-02T12:00:00Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
            VALUES ('to-rl', 'to-rf', 'to-l2', 'TO-A', 2, 1000, 2000, 'USD');",
    )
    .unwrap();
    let row = store(&conn)
        .inventory_turnover("2026-07-01", "2026-07-31", "")
        .unwrap();
    assert_eq!(
        row.units_sold, 4,
        "1 + 5 sold on the endpoints, minus 2 returned; voided/next-day absent"
    );
    assert_eq!(row.range_days, 31);
}

/// Conservation (partial bucket): a range that cuts a week/month bucket
/// must count COGS and refunded cost for the SAME in-range rows whose
/// revenue/refunds it counts, so weekly/monthly COGS equals the daily
/// sum over that range. Sales/refunds elsewhere in the bucket but
/// outside the range contribute neither revenue nor cost.
#[test]
fn weekly_and_monthly_partial_bucket_cogs_match_daily_sum() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at) VALUES
            ('pb-before', 20000, 'USD', 1, 'completed', '2026-07-20T09:00:00Z'),
            ('pb-in',      1000, 'USD', 1, 'completed', '2026-07-22T09:00:00Z'),
            ('pb-after',   9000, 'USD', 1, 'completed', '2026-07-25T09:00:00Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, cost_minor) VALUES
            ('pb-lb', 'pb-before', 'PB-A', 2, 10000, 20000, 'USD', 0, 4000),
            ('pb-li', 'pb-in',     'PB-A', 2,   500,  1000, 'USD', 0,  300),
            ('pb-la', 'pb-after',  'PB-A', 1,  9000,  9000, 'USD', 0, 5000);
         INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at) VALUES
            ('pb-rfb', 'pb-before', 10000, 'USD', 'user-1', '2026-07-20T12:00:00Z'),
            ('pb-rfi', 'pb-in',       500, 'USD', 'user-1', '2026-07-23T12:00:00Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) VALUES
            ('pb-rlb', 'pb-rfb', 'pb-lb', 'PB-A', 1, 10000, 10000, 'USD'),
            ('pb-rli', 'pb-rfi', 'pb-li', 'PB-A', 1,   500,   500, 'USD');",
    )
    .unwrap();
    let s = store(&conn);
    // Wed 22 .. Fri 24 cuts both the Mon-first week of Jul 20 and July.
    let daily = s.daily_revenue("2026-07-22", "2026-07-24").unwrap();
    let daily_cogs: i64 = daily.iter().map(|r| r.cogs_minor).sum();
    assert_eq!(daily_cogs, 300, "daily: 2x300 sold cost - 1x300 refunded");
    let weekly = s.weekly_revenue("2026-07-22", "2026-07-24").unwrap();
    assert_eq!(weekly.len(), 1);
    assert_eq!(
        (
            weekly[0].total_minor,
            weekly[0].refund_minor,
            weekly[0].cogs_minor,
            weekly[0].gross_profit_minor
        ),
        (1000, 500, 300, 200),
        "weekly partial bucket must not import Mon/Sat cost or refunded cost"
    );
    let monthly = s.monthly_revenue("2026-07-22", "2026-07-24").unwrap();
    assert_eq!(monthly.len(), 1);
    assert_eq!(
        (
            monthly[0].total_minor,
            monthly[0].refund_minor,
            monthly[0].cogs_minor,
            monthly[0].gross_profit_minor
        ),
        (1000, 500, 300, 200),
        "monthly partial bucket must not import out-of-range July cost"
    );
}

/// Blank/whitespace customer ids are walk-ins, like NULL: they must not
/// mint phantom customers in the new/returning split. Conservation:
/// new + returning partitions exactly the distinct real customers with a
/// completed in-range sale (here one new, one returning).
#[test]
fn customer_split_blank_customer_id_is_walk_in_not_phantom() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES
            ('cust-split-new', 'New', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('cust-split-ret', 'Ret', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('', 'Blank', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            ('   ', 'Spaces', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
            (char(9), 'Tab', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at) VALUES
            ('csb-ret0', 100, 'USD', 1, 'completed', 'cust-split-ret', '2026-06-15T09:00:00Z'),
            ('csb-bl0', 100, 'USD', 1, 'completed', '', '2026-06-15T09:00:00Z'),
            ('csb-new1', 100, 'USD', 1, 'completed', 'cust-split-new', '2026-07-10T09:00:00Z'),
            ('csb-ret1', 100, 'USD', 1, 'completed', 'cust-split-ret', '2026-07-10T09:00:00Z'),
            ('csb-bl1', 100, 'USD', 1, 'completed', '', '2026-07-11T09:00:00Z'),
            ('csb-sp1', 100, 'USD', 1, 'completed', '   ', '2026-07-11T09:00:00Z'),
            ('csb-tab1', 100, 'USD', 1, 'completed', char(9), '2026-07-11T09:00:00Z'),
            ('csb-null1', 100, 'USD', 1, 'completed', NULL, '2026-07-11T09:00:00Z');",
    )
    .unwrap();
    let row = store(&conn)
        .customer_split("2026-07-01", "2026-07-31")
        .unwrap();
    assert_eq!(
        (row.new_count, row.returning_count),
        (1, 1),
        "blank, whitespace, tab and NULL ids are walk-ins, not customers"
    );
    assert_eq!(
        row.new_count + row.returning_count,
        2,
        "split partitions the distinct real in-range customers exactly"
    );
}
