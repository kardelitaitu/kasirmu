use super::*;
use kasirmu_core::migrations;
use kasirmu_core::{Cart, CartLine, Currency, Money, Sale, SaleStatus, Sku};
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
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

fn seed_product(conn: &Connection, sku: &str, price_minor: i64, cost_minor: i64) -> String {
    let store = kasirmu_core::db::Store::new(conn);
    let money = Money {
        minor_units: price_minor,
        currency: usd(),
    };
    store
        .create_product(sku, sku, money, None, None, 100, None)
        .unwrap();

    // Set cost_minor after creation.
    conn.execute(
        "UPDATE products SET cost_minor = ?1 WHERE sku = ?2",
        params![cost_minor, sku],
    )
    .unwrap();

    // Return product id.
    conn.query_row(
        "SELECT id FROM products WHERE sku = ?1",
        params![sku],
        |row| row.get(0),
    )
    .unwrap()
}

fn complete_sale(conn: &Connection, sku: &str, qty: i64, unit_minor: i64) -> String {
    let store = kasirmu_core::db::Store::new(conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit_minor)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at.clone_from(&now);
    sale.updated_at = now;
    store.create_sale(&sale).unwrap();
    store
        .update_sale_status(&sale.id, SaleStatus::Active)
        .unwrap();
    store
        .update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
    sale.id
}

// ── Query tests ──────────────────────────────────────────────

#[test]
fn menu_engineering_empty_range() {
    let conn = fresh();
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert!(result.rows.is_empty());
    assert_eq!(result.median_volume, 0);
    assert_eq!(result.median_margin, 0);
    assert_eq!(result.median_margin_range(), (0, 0));
}

#[test]
fn menu_engineering_single_product() {
    let conn = fresh();
    seed_product(&conn, "STEAK", 2500, 800);
    complete_sale(&conn, "STEAK", 2, 2500);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();

    assert_eq!(result.rows.len(), 1);
    let row = &result.rows[0];
    assert_eq!(row.sku, "STEAK");
    assert_eq!(row.total_volume, 2);
    assert_eq!(row.unit_cost_minor, 800);
    assert_eq!(row.margin_per_unit, 1700);
    assert_eq!(row.total_margin_minor, 3400);
    assert_eq!(row.total_revenue_minor, 5000);

    // Median should match the single product.
    assert_eq!(result.median_volume, 2);
    assert_eq!(result.median_margin, 3400);
    assert_eq!(result.median_margin_range(), (3400, 3400));
}

#[test]
fn menu_engineering_multiple_products() {
    let conn = fresh();
    seed_product(&conn, "STEAK", 2500, 800);
    seed_product(&conn, "SALAD", 1200, 400);
    seed_product(&conn, "SODA", 300, 100);
    complete_sale(&conn, "STEAK", 2, 2500);
    complete_sale(&conn, "SALAD", 3, 1200);
    complete_sale(&conn, "SODA", 5, 300);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();

    assert_eq!(result.rows.len(), 3);

    // STEAK: volume=2, margin=(2500-800)*2=3400, revenue=5000
    // SALAD: volume=3, margin=(1200-400)*3=2400, revenue=3600
    // SODA:  volume=5, margin=(300-100)*5=1000, revenue=1500

    let steak = result.rows.iter().find(|r| r.sku == "STEAK").unwrap();
    assert_eq!(steak.total_margin_minor, 3400);

    let salad = result.rows.iter().find(|r| r.sku == "SALAD").unwrap();
    assert_eq!(salad.total_margin_minor, 2400);

    let soda = result.rows.iter().find(|r| r.sku == "SODA").unwrap();
    assert_eq!(soda.total_margin_minor, 1000);
}

#[test]
fn menu_engineering_zero_cost() {
    let conn = fresh();
    seed_product(&conn, "FREE", 500, 0); // cost = 0
    complete_sale(&conn, "FREE", 1, 500);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();

    let row = &result.rows[0];
    assert_eq!(row.unit_cost_minor, 0);
    assert_eq!(row.margin_per_unit, 500);
    assert_eq!(row.total_margin_minor, 500);
}

// ── Quadrant classification ──────────────────────────────────

#[test]
fn classify_star() {
    assert_eq!(
        classify_quadrant(100, 5000, 50, MarginMedian::point(2500)),
        MenuQuadrant::Star
    );
}

#[test]
fn classify_plowhorse() {
    assert_eq!(
        classify_quadrant(100, 1000, 50, MarginMedian::point(2500)),
        MenuQuadrant::Plowhorse
    );
}

#[test]
fn classify_puzzle() {
    assert_eq!(
        classify_quadrant(10, 5000, 50, MarginMedian::point(2500)),
        MenuQuadrant::Puzzle
    );
}

#[test]
fn classify_dog() {
    assert_eq!(
        classify_quadrant(10, 1000, 50, MarginMedian::point(2500)),
        MenuQuadrant::Dog
    );
}

#[test]
fn classify_boundary_equal_median() {
    assert_eq!(
        classify_quadrant(50, 2500, 50, MarginMedian::point(2500)),
        MenuQuadrant::Star
    );
}

#[test]
fn classify_zero_values() {
    assert_eq!(
        classify_quadrant(0, 0, 0, MarginMedian::point(0)),
        MenuQuadrant::Star
    );
}

// ── Recommendations ──────────────────────────────────────────

#[test]
fn star_recommendation() {
    let rec = quadrant_recommendation(MenuQuadrant::Star);
    assert!(rec.contains("Promote Star"));
}

#[test]
fn plowhorse_recommendation() {
    let rec = quadrant_recommendation(MenuQuadrant::Plowhorse);
    assert!(rec.contains("Increase Price"));
}

#[test]
fn puzzle_recommendation() {
    let rec = quadrant_recommendation(MenuQuadrant::Puzzle);
    assert!(rec.contains("Reposition Puzzle"));
}

#[test]
fn dog_recommendation() {
    let rec = quadrant_recommendation(MenuQuadrant::Dog);
    assert!(rec.contains("Remove Dog"));
}

// ── Median calculation ───────────────────────────────────────

#[test]
fn median_empty() {
    let items: Vec<i64> = vec![];
    let result = median_of(&items, |&x| x);
    assert_eq!(result, MarginMedian::point(0));
    assert_eq!(result.lower_upper(), (0, 0));
    assert_eq!(result.high_water_mark(), 0);
}

/// (a) Odd-length set: the median is a single middle element, and the
/// published threshold is that same element — no rounding anywhere.
#[test]
fn median_odd_count_is_the_exact_middle_element() {
    let items = vec![30, 10, 20]; // deliberately unsorted
    let result = median_of(&items, |&x| x);
    assert_eq!(result, MarginMedian::point(20));
    assert_eq!(result.lower_upper(), (20, 20));
    assert_eq!(result.high_water_mark(), 20);
}

/// (b) Even-length set: the exact median is 25, an INTEGER even though it is
/// not an element, so the published threshold is 25 itself and no rounding
/// happens. The half unit is exercised by the odd-sum test below.
#[test]
fn median_even_count_with_integer_mean_is_exact() {
    let items = vec![40, 10, 30, 20];
    let result = median_of(&items, |&x| x);
    assert_eq!(result.lower_upper(), (20, 30));
    assert_eq!(result.high_water_mark(), 25);
}

/// (b, odd sum) Even-length set whose mean is NOT an integer: `{4, 5}` has
/// median 4.5, so the published threshold is its ceil, 5.
#[test]
fn median_even_count_with_odd_sum_publishes_the_ceil() {
    let result = median_of(&[4_i64, 5], |&x| x);
    assert_eq!(result.lower_upper(), (4, 5));
    assert_eq!(result.high_water_mark(), 5);
}

#[test]
fn median_single_element() {
    let items = vec![42];
    let result = median_of(&items, |&x| x);
    assert_eq!(result, MarginMedian::point(42));
}

// ── Serde ────────────────────────────────────────────────────

#[test]
fn menu_quadrant_serde_roundtrip() {
    for q in &[
        MenuQuadrant::Star,
        MenuQuadrant::Plowhorse,
        MenuQuadrant::Puzzle,
        MenuQuadrant::Dog,
    ] {
        let json = serde_json::to_string(q).unwrap();
        let back: MenuQuadrant = serde_json::from_str(&json).unwrap();
        assert_eq!(*q, back);
    }
}

#[test]
fn menu_engineering_row_serde_roundtrip() {
    let row = MenuEngineeringRow {
        product_id: "p-1".into(),
        sku: "COFFEE".into(),
        name: "Coffee".into(),
        total_volume: 100,
        unit_price_minor: 350,
        unit_cost_minor: 100,
        margin_per_unit: 250,
        total_margin_minor: 25000,
        total_revenue_minor: 35000,
        currency: "USD".into(),
    };
    let json = serde_json::to_string(&row).unwrap();
    let back: MenuEngineeringRow = serde_json::from_str(&json).unwrap();
    assert_eq!(back.sku, "COFFEE");
    assert_eq!(back.total_margin_minor, 25000);
}

// ── Boundary / invariant tests for menu_engineering ──────────────

/// When `cost > price`, `margin_per_unit` MUST be negative and
/// `total_margin_minor` MUST accumulate as a negative sum. Pins
/// the loss-leader menu item contract so P&L dashboards reflect
/// negative margin correctly.
#[test]
fn menu_engineering_negative_margin() {
    let conn = fresh();
    seed_product(&conn, "LOSS", 500, 800); // price=500, cost=800
    complete_sale(&conn, "LOSS", 3, 500);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].margin_per_unit, -300);
    assert_eq!(result.rows[0].total_margin_minor, -900);
    assert_eq!(result.rows[0].total_revenue_minor, 1500);
}

/// Quadrant classification is a relative comparison against the
/// median; when `median_margin < 0`, products performing at or
/// above this negative median are STILL classified as "high
/// margin". Pins the contract that classify uses ≥ (not >) so
/// equal-to-median counts as high.
#[test]
fn classify_quadrant_with_negative_median_margin() {
    // High volume (100 >= 50), High margin (0 >= -500) -> Star.
    assert_eq!(
        classify_quadrant(100, 0, 50, MarginMedian::point(-500)),
        MenuQuadrant::Star
    );
    // High volume, equal-to-negative-median (0 >= -500) -> Star.
    assert_eq!(
        classify_quadrant(100, -500, 50, MarginMedian::point(-500)),
        MenuQuadrant::Star
    );
    // Low volume (10 < 50), equal-to-negative-median margin → Puzzle.
    assert_eq!(
        classify_quadrant(10, -500, 50, MarginMedian::point(-500)),
        MenuQuadrant::Puzzle
    );
    // Low volume, below negative median → Dog.
    assert_eq!(
        classify_quadrant(10, -600, 50, MarginMedian::point(-500)),
        MenuQuadrant::Dog
    );
}

/// The same SKU sold at multiple disparate unit prices MUST
/// aggregate into a SINGLE reporting row. Pins the merge logic
/// in `merge_same_product_rows` so a price-promotion period
/// (e.g., happy hour at 60% off) shows up as one row.
#[test]
fn menu_engineering_merge_same_product_different_prices() {
    let conn = fresh();
    seed_product(&conn, "VAR", 500, 200); // price=500, cost=200
    complete_sale(&conn, "VAR", 1, 500); // 1 @ 500
    complete_sale(&conn, "VAR", 1, 600); // 1 @ 600

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].total_volume, 2);
    assert_eq!(result.rows[0].total_revenue_minor, 1100);
    // margin = (500-200)*1 + (600-200)*1 = 700.
    assert_eq!(result.rows[0].total_margin_minor, 700);
}

/// Same price, different cost snapshots: the merged row's unit cost must
/// come from the highest-revenue (price, cost) point (REP-B), not from an
/// arbitrary line in the SQL group. One unit sold at cost 900, then the
/// product cost drops to 0 and fifty units sell at the same price, so the
/// representative unit margin is the full 1000 — reporting 100 would tell
/// the owner this product barely profits while its total margin says
/// otherwise. Totals must conserve: margin = revenue - sum(cost x qty).
#[test]
fn menu_engineering_unit_cost_comes_from_highest_revenue_cost_point() {
    let conn = fresh();
    seed_product(&conn, "COSTSHIFT", 1000, 900);
    complete_sale(&conn, "COSTSHIFT", 1, 1000);
    conn.execute(
        "UPDATE products SET cost_minor = 0 WHERE sku = 'COSTSHIFT'",
        [],
    )
    .unwrap();
    complete_sale(&conn, "COSTSHIFT", 50, 1000);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    let row = &result.rows[0];
    assert_eq!(row.total_volume, 51);
    assert_eq!(row.total_revenue_minor, 51_000);
    assert_eq!(row.total_margin_minor, 51_000 - 900);
    assert_eq!(
        row.unit_cost_minor, 0,
        "unit cost must be the highest-revenue cost point, not an arbitrary grouped line"
    );
    assert_eq!(row.margin_per_unit, 1000);
}

/// A sale line with `unit_price = 0` (currency zero-boundary) MUST
/// contribute 0 to revenue. Pins the contract so 100%-discount
/// promotions and gift card zero-balance sales don't inflate
/// the in-app reports. (Note: `qty = 0` is rejected at the
/// foundation Cart boundary; testing it would be unreachable
/// code, so we test the equivalent real-world shape —
/// qty=1 with unit_price=0.)
#[test]
fn menu_engineering_zero_unit_price_product() {
    let conn = fresh();
    seed_product(&conn, "ZERO", 0, 0); // unit_price=0, cost=0
    complete_sale(&conn, "ZERO", 1, 0);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].total_volume, 1);
    assert_eq!(result.rows[0].total_revenue_minor, 0);
    assert_eq!(result.rows[0].total_margin_minor, 0);
}

#[test]
fn menu_engineering_keeps_snapshot_name_after_rename() {
    // REP-05 residue: the matrix must label each row with the name the
    // product had when it sold, not whatever products.name says now.
    let conn = fresh();
    seed_product(&conn, "RN-E", 500, 200);
    conn.execute(
        "UPDATE products SET name = 'Caffe Latte' WHERE sku = 'RN-E'",
        [],
    )
    .unwrap();
    complete_sale(&conn, "RN-E", 2, 500);
    conn.execute(
        "UPDATE products SET name = 'Caffe Mocha' WHERE sku = 'RN-E'",
        [],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(
        result.rows[0].name, "Caffe Latte",
        "the menu matrix must keep the name the product had at sale time"
    );
}

#[test]
fn menu_engineering_splits_rows_when_sku_is_reused() {
    // Two products that shared a sku must keep two rows, one per sale era.
    // Before the fix the merge key was the sku, so the eras fused into a
    // single row carrying whichever name the join happened to return.
    let conn = fresh();
    seed_product(&conn, "REUSE-E", 400, 100);
    conn.execute(
        "UPDATE products SET name = 'Old Widget' WHERE sku = 'REUSE-E'",
        [],
    )
    .unwrap();
    complete_sale(&conn, "REUSE-E", 1, 400);
    conn.execute("DELETE FROM products WHERE sku = 'REUSE-E'", [])
        .unwrap();
    seed_product(&conn, "REUSE-E", 600, 100);
    conn.execute(
        "UPDATE products SET name = 'New Widget' WHERE sku = 'REUSE-E'",
        [],
    )
    .unwrap();
    complete_sale(&conn, "REUSE-E", 1, 600);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(
        result.rows.len(),
        2,
        "each sale era keeps its own snapshot row"
    );
    let old = result
        .rows
        .iter()
        .find(|r| r.name == "Old Widget")
        .expect("the deleted product era must keep its own label");
    assert_eq!(old.total_revenue_minor, 400);
    let new = result
        .rows
        .iter()
        .find(|r| r.name == "New Widget")
        .expect("the reused sku era must carry the new label");
    assert_eq!(new.total_revenue_minor, 600);
}
/// `median_of` correctly handles negative values. Pins the
/// algorithm contract for loss-leader menu engineering: medians
/// can be negative when many products lose money.
#[test]
fn median_of_handles_negatives() {
    let v_odd = vec![-10_i64, 0, 10];
    assert_eq!(median_of(&v_odd, |&x| x), MarginMedian::point(0));

    let v_even = vec![-10_i64, 0];
    assert_eq!(median_of(&v_even, |&x| x).lower_upper(), (-10, 0));
    // Exact median is -5, an integer even though the bounds straddle it.
    assert_eq!(median_of(&v_even, |&x| x).high_water_mark(), -5);

    let v_all_neg = vec![-30_i64, -20, -10];
    assert_eq!(median_of(&v_all_neg, |&x| x), MarginMedian::point(-20));
}

/// Each `MenuQuadrant` recommendation MUST contain its
/// identifying keyword so downstream grep-based audit tools
/// can filter by quadrant without parsing JSON.
#[test]
fn menu_quadrant_recommendation_strings_stable() {
    assert!(quadrant_recommendation(MenuQuadrant::Star).contains("Star"));
    assert!(quadrant_recommendation(MenuQuadrant::Plowhorse).contains("Plowhorse"));
    assert!(quadrant_recommendation(MenuQuadrant::Puzzle).contains("Puzzle"));
    assert!(quadrant_recommendation(MenuQuadrant::Dog).contains("Dog"));
}

// ── C22: currency separation ─────────────────────────────────────────
//
// C22: this report summed every line regardless of currency, so a USD
// line and an IDR line produced ONE revenue figure that is not money in
// any currency, and the screen then formatted it with the workspace's
// default currency -- actively mislabelling it. `sale_lines.currency`
// is NOT NULL, so the fix is to group by it and carry it to the row.

/// Seed a completed sale whose line carries an explicit currency.
///
/// Built with raw SQL rather than `create_sale` because a sale's cart is
/// single-currency by construction, and this test needs one product sold
/// in two currencies in the same period — the exact shape that used to be
/// summed together.
fn seed_sale_with_line(
    conn: &Connection,
    sale_id: &str,
    sku: &str,
    currency: &str,
    line_minor: i64,
) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES (?1, ?2, ?3, 1, 'completed', '2026-07-10T10:00:00.000Z', '2026-07-10T10:00:00.000Z', ?2, 0)",
        params![sale_id, line_minor, currency],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES (?1, ?2, ?3, 1, ?4, ?4, ?5, 0)",
        params![format!("sl-{sale_id}"), sale_id, sku, line_minor, currency],
    )
    .unwrap();
}

/// The defect: two currencies in one period must not be added together.
#[test]
fn menu_engineering_separates_currencies() {
    let conn = fresh();
    seed_product(&conn, "LATTE", 100, 40);
    // SAME unit price in both currencies. This is what makes the fixture
    // reproduce the defect: the old GROUP BY was (product, unit_price), so
    // differing prices would have split the rows by accident and the test
    // would pass with or without the fix -- verified by reverting the fix and
    // watching it pass. Equal prices put both currencies in one row, which is
    // exactly the shape that used to be summed.
    seed_sale_with_line(&conn, "me-usd", "LATTE", "USD", 700);
    seed_sale_with_line(&conn, "me-idr", "LATTE", "IDR", 700);

    let result = query_menu_engineering(&conn, "2026-07-01", "2026-07-31").unwrap();

    assert_eq!(
        result.rows.len(),
        2,
        "one row per (product, currency): adding USD and IDR produced a single \
         meaningless total"
    );

    let usd = result.rows.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!(usd.total_revenue_minor, 700);
    assert_eq!(usd.total_volume, 1);

    let idr = result.rows.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!(idr.total_revenue_minor, 700);
    assert_eq!(idr.total_volume, 1);

    // The bug's signature, asserted directly: nothing may carry the combined
    // total, which is money in neither currency.
    assert!(
        !result.rows.iter().any(|r| r.total_revenue_minor == 1_400),
        "1400 is the meaningless USD+IDR sum; no row may carry it"
    );
}

/// Every row must state the currency its amounts are in, because the
/// screen formats money with the workspace default otherwise.
#[test]
fn every_row_declares_its_currency() {
    let conn = fresh();
    seed_product(&conn, "LATTE", 100, 40);
    seed_sale_with_line(&conn, "me-usd2", "LATTE", "USD", 700);

    let result = query_menu_engineering(&conn, "2026-07-01", "2026-07-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].currency, "USD");
    assert!(
        !result.rows[0].currency.is_empty(),
        "an empty currency would silently reformat as the workspace default"
    );
}

/// Seed one completed sale+line stamped at an explicit instant.
///
/// The plain `seed_sale_with_line` hard-codes 2026-07-10T10:00Z, which cannot
/// express a boundary. This variant exists solely so the range test below can
/// place a sale at the last millisecond of a day and at the first of the next.
fn seed_sale_at(conn: &Connection, sale_id: &str, sku: &str, at: &str, line_minor: i64) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES (?1, ?2, 'USD', 1, 'completed', ?3, ?3, ?2, 0)",
        params![sale_id, line_minor, at],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES (?1, ?2, ?3, 1, ?4, ?4, 'USD', 0)",
        params![format!("sl-{sale_id}"), sale_id, sku, line_minor],
    )
    .unwrap();
}

/// O-M54: the date filter is a HALF-OPEN instant range, and this pins where the
/// boundary actually falls.
///
/// The predicate used to be `DATE(created_at) BETWEEN ?1 AND ?2`, which wraps the
/// column in a function and therefore cannot use an index on
/// `sales.created_at` — every report was a full scan growing with history. It
/// is now `created_at >= ?1 AND created_at < date(?2, '+1 day')`.
///
/// The rewrite is only acceptable if it selects EXACTLY the same days. The risk
/// is the upper bound: if `date(end, '+1 day')` were compared against a column
/// that also contains a date-only string, that string would sort BEFORE the
/// bound and a sale at exactly midnight would slip into the next day. This
/// fixture places a sale on each side of the boundary — the last millisecond of
/// the end day, and the first millisecond of the following day — so a bound that
/// is off by one day, or an upper bound that is inclusive of the wrong edge,
/// fails here instead of silently shifting revenue between months.
#[test]
fn menu_engineering_range_is_half_open_on_calendar_days() {
    let conn = fresh();
    seed_product(&conn, "COFFEE", 100, 40);
    // Inside the range: the LAST millisecond of the end day must be included.
    seed_sale_at(
        &conn,
        "me-last-ms",
        "COFFEE",
        "2026-07-31T23:59:59.999Z",
        500,
    );
    // Outside: the FIRST millisecond of the next day must be excluded.
    seed_sale_at(
        &conn,
        "me-next-day",
        "COFFEE",
        "2026-08-01T00:00:00.000Z",
        999,
    );
    // Outside on the other edge: the day before the start must be excluded.
    seed_sale_at(
        &conn,
        "me-prev-day",
        "COFFEE",
        "2026-06-30T23:59:59.999Z",
        111,
    );
    // Inside: the first millisecond of the start day must be included.
    seed_sale_at(
        &conn,
        "me-first-ms",
        "COFFEE",
        "2026-07-01T00:00:00.000Z",
        250,
    );

    let result = query_menu_engineering(&conn, "2026-07-01", "2026-07-31").unwrap();

    assert_eq!(
        result.rows.len(),
        1,
        "all in-range sales of one product/currency must collapse to one row"
    );
    let row = &result.rows[0];
    assert_eq!(
        row.total_volume, 2,
        "exactly the two sales inside the range may be counted; got {}",
        row.total_volume
    );
    assert_eq!(
        row.total_revenue_minor, 750,
        "500 (last ms of end day) + 250 (first ms of start day) = 750;          999 (next day) and 111 (previous day) must be excluded"
    );
}

/// O-M54, the half that actually matters: the planner must be able to SEEK.
///
/// The boundary test above proves the rewrite selects the same DAYS. It does not
/// prove it is any faster — a full scan selects the right rows too. The defect
/// was never the answer, it was the cost: `DATE(created_at)` wraps the COLUMN in
/// a function, so SQLite cannot use `idx_sales_created_at` and every report scans
/// the whole `sales` table, growing with history.
///
/// This asserts the query plan directly, the same way
/// `migrations_tests::analytics_query_uses_status_created_date_index` does for
/// the analytics path. If a future edit reintroduces `DATE(s.created_at)` in the
/// WHERE clause, this fails and names the plan — the boundary test would still
/// pass, which is exactly why both exist.
#[test]
fn menu_engineering_date_filter_can_use_an_index() {
    let mut conn = fresh();
    migrations::run(&mut conn).unwrap();
    // SEED BEFORE PLANNING. On an empty table SQLite has no statistics and
    // answers with a scan of whichever index it likes best — measured: with zero
    // rows the OLD `DATE(created_at)` predicate came back as
    // `SCAN s USING COVERING INDEX idx_sales_created_at`, which made the
    // counterfactual below pass for a reason unrelated to the rewrite. A plan is
    // only meaningful against a table big enough for the choice to matter.
    // Spread over four years so the July-2026 window is SELECTIVE (~1/48 of
    // the table): with every row inside the window a scan is genuinely the
    // cheapest plan and newer SQLite (libsqlite3-sys 0.39, rusqlite 0.41)
    // rightly chooses it, which says nothing about sargability.
    for i in 0..200 {
        let at = format!(
            "{}-{:02}-{:02}T10:00:00.000Z",
            2023 + (i / 48),
            (i % 12) + 1,
            (i % 28) + 1
        );
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES (?1, 100, 'USD', 1, 'completed', ?2, ?2, 100, 0)",
            params![format!("plan-{i}"), at],
        )
        .unwrap();
    }
    conn.execute_batch("ANALYZE").unwrap();

    // The SAME SQL the product runs, prefixed with EXPLAIN. Reading a constant
    // rather than a copy is the whole point: the earlier version of this test
    // kept its own literal and stayed GREEN when the production predicate was
    // reverted to `DATE(s.created_at) BETWEEN ?1 AND ?2`.
    let plan_of = |conn: &Connection, sql: &str, params: [&str; 2]| -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(params, |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    };
    let plan = plan_of(&conn, MENU_ENGINEERING_SQL, ["2026-07-01", "2026-07-31"]);

    // MEASURED (2026-10-22), and LESS dramatic than the debt entry claimed, so
    // these assertions state what is true rather than what the entry promised:
    //
    //   old `DATE(s.created_at) BETWEEN ?1 AND ?2`, SEEDED table:
    //     SEARCH s USING INDEX idx_sales_status_created_date
    //   new half-open range, SEEDED table:
    //     SEARCH s USING INDEX idx_sales_status_created_date
    //
    // BOTH SEEK. The reason is in `20260814_analytics_index.sql`:
    //     CREATE INDEX idx_sales_status_created_date ON sales(status, date(created_at))
    // — an EXPRESSION index built for exactly the `status = … AND
    // DATE(created_at) BETWEEN …` shape. So the "full scan that grows with
    // history" this entry describes was already fixed by that index; the
    // rewrite buys PORTABILITY, not speed.
    //
    // What the rewrite genuinely buys, and what these assertions pin: the query
    // no longer DEPENDS on an expression index existing. Drop that index and the
    // old form falls back to a scan while the new form still seeks — asserted
    // below, and mirrored in `the_old_date_predicate_depends_on_the_expression_index`.
    assert!(
        plan.contains("SEARCH"),
        "the date filter must SEEK the range, not scan the table; plan:\n{plan}"
    );
    assert!(
        !plan.contains("SCAN s"),
        "`sales` must not be scanned; plan:\n{plan}"
    );

    // FACT 3: drop the expression index and the query must STILL seek. This is
    // the real justification for the rewrite, and the only way to prove it —
    // on a schema that has only a plain `idx_sales_created_at`.
    conn.execute_batch("DROP INDEX IF EXISTS idx_sales_status_created_date")
        .unwrap();
    conn.execute_batch("ANALYZE").unwrap();
    let plan_no_expr = plan_of(&conn, MENU_ENGINEERING_SQL, ["2026-07-01", "2026-07-31"]);
    assert!(
        plan_no_expr.contains("SEARCH"),
        "without the expression index the half-open range must still seek; \
         plan:\n{plan_no_expr}"
    );
    assert!(
        plan_no_expr.contains("idx_sales_created_at"),
        "expected the plain created_at index to serve the range; plan:\n{plan_no_expr}"
    );
}

/// The counterfactual, on its own connection: the OLD `DATE(column)` predicate
/// LOSES its seek once the expression index is gone — the fragility the rewrite
/// removes. Separate test because it drops an index.
#[test]
fn the_old_date_predicate_depends_on_the_expression_index() {
    let mut conn = fresh();
    migrations::run(&mut conn).unwrap();
    conn.execute_batch("DROP INDEX IF EXISTS idx_sales_status_created_date")
        .unwrap();
    conn.execute_batch("ANALYZE").unwrap();

    let mut stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT 1 FROM sales s
              WHERE s.status = 'completed' AND DATE(s.created_at) BETWEEN ?1 AND ?2",
        )
        .unwrap();
    let old_plan = stmt
        .query_map(["2026-07-01", "2026-07-31"], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join("\n");

    assert!(
        !old_plan.contains("SEARCH"),
        "the OLD DATE(column) predicate can still seek without the expression \
         index — the rewrite would be redundant; plan:\n{old_plan}"
    );
}
/// Single-currency behaviour must be unchanged: the common case still yields
/// exactly one row per product, so this fix is not a behaviour change there.
#[test]
fn a_single_currency_period_still_yields_one_row_per_product() {
    let conn = fresh();
    seed_product(&conn, "STEAK", 2500, 800);
    seed_sale_with_line(&conn, "me-a", "STEAK", "USD", 5000);
    seed_sale_with_line(&conn, "me-b", "STEAK", "USD", 2500);

    let result = query_menu_engineering(&conn, "2026-07-01", "2026-07-31").unwrap();
    assert_eq!(result.rows.len(), 1, "same currency must still merge");
    assert_eq!(result.rows[0].currency, "USD");
    assert_eq!(result.rows[0].total_volume, 2);
    assert_eq!(result.rows[0].total_revenue_minor, 7500);
}

/// Currency identity is case/trim-insensitive everywhere else in the
/// system (`Currency::from_str` normalises to uppercase; core refund
/// lookups compare via `UPPER(TRIM(...))`), so a stored `usd` line is
/// the same money as a `USD` line. This report grouped and merged on
/// the raw string, so one currency spelled two ways split one product
/// into two rows (each judged against the medians at half its real
/// volume/margin), and a refund recorded in a third spelling matched
/// neither row, so the refunded unit still counted as sold at full
/// margin. Twin of the EOD spelling-variant fix.
#[test]
fn menu_engineering_currency_spelling_variants_are_one_currency() {
    let conn = fresh();
    seed_product(&conn, "ME-CURR", 700, 40);
    seed_sale_with_line(&conn, "me-curr-upper", "ME-CURR", "USD", 700);
    seed_sale_with_line(&conn, "me-curr-lower", "ME-CURR", " usd ", 700);
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by)
         VALUES ('rf-curr', 'me-curr-upper', 700, 'uSd', 'damaged', 'u1')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
         VALUES ('rfl-curr', 'rf-curr', 'sl-me-curr-upper', 'ME-CURR', 1, 700, 700, 'uSd')",
        [],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();

    assert_eq!(
        result.rows.len(),
        1,
        "one product in one currency spelled two ways is one row, got {:?}",
        result
            .rows
            .iter()
            .map(|r| (&r.currency, r.total_volume, r.total_revenue_minor))
            .collect::<Vec<_>>()
    );
    let row = &result.rows[0];
    assert_eq!(row.currency, "USD", "the row carries the normalised code");
    assert_eq!(
        row.total_volume, 1,
        "2 sold across spellings minus 1 refunded in a third spelling"
    );
    assert_eq!(row.total_revenue_minor, 700);
    assert_eq!(
        row.total_margin_minor, 660,
        "one net unit at 700 charged minus 40 cost"
    );
}

// ── O-L20: the published scalar and the classifier must never disagree ────
//
// The menu-engineering screen does NOT consume `classify_quadrant`; it
// re-derives the quadrant in TypeScript from the two published scalars:
//
//   MenuEngineeringScreen:
//     const volumeHigh = volume >= medianVolume;
//     const marginHigh = margin >= medianMargin;
//
// So the screen's answer is a pure function of `median_margin`, and if that
// scalar is the exact (fractional) median rounded the wrong way, Rust and the
// screen classify the same row differently. These tests spell the UI's rule
// out and hold the two implementations to the same answer.

/// The screen's rule, transcribed (`MenuEngineeringScreen`).
fn ui_classify(volume: i64, margin: i64, median_volume: i64, median_margin: i64) -> MenuQuadrant {
    let volume_high = volume >= median_volume;
    let margin_high = margin >= median_margin;
    match (volume_high, margin_high) {
        (true, true) => MenuQuadrant::Star,
        (true, false) => MenuQuadrant::Plowhorse,
        (false, true) => MenuQuadrant::Puzzle,
        (false, false) => MenuQuadrant::Dog,
    }
}

/// THE regression this entry exists for: an even-length product set whose two
/// middle margins have an ODD sum, so the exact median (4.5) is not an
/// integer. The published scalar must be the ceil (5), and both rows must
/// receive the same quadrant from this crate and from the screen's rule.
#[test]
fn even_length_odd_sum_median_agrees_with_the_screen_rule() {
    let median = median_of(&[4_i64, 5], |&x| x);
    assert_eq!(
        median.lower_upper(),
        (4, 5),
        "the exact median 4.5 is kept as its bounds"
    );

    let published = median.high_water_mark();
    assert_eq!(
        published, 5,
        "the published scalar must be the ceil of 4.5: 4 is BELOW the median, \
         so publishing 4 would let the screen paint row 4 as high"
    );

    // Row 4 is at/below the median of 4.5 -> low margin; row 5 -> high.
    assert_eq!(
        classify_quadrant(10, 4, 10, median),
        MenuQuadrant::Plowhorse,
        "margin 4 < 4.5 is low margin"
    );
    assert_eq!(
        classify_quadrant(10, 5, 10, median),
        MenuQuadrant::Star,
        "margin 5 > 4.5 is high margin"
    );

    // The cross-layer assertion: the screen, given only the published scalar,
    // must reach the same quadrant for every row.
    for row_margin in [4_i64, 5] {
        assert_eq!(
            ui_classify(10, row_margin, 10, published),
            classify_quadrant(10, row_margin, 10, median),
            "row with margin {row_margin}: the screen (margin >= median_margin) \
             and classify_quadrant disagree -- the published scalar is not the \
             threshold the classifier uses"
        );
    }
}

/// The same equivalence, swept across the interesting integer range, so a
/// future change to the published scalar or to `high_water_mark` cannot
/// reintroduce the split. Covers odd and even sums, negatives and a zero
/// straddle.
#[test]
fn published_threshold_reproduces_classify_for_every_integer_margin() {
    let pairs: [(i64, i64); 9] = [
        (4, 5),
        (4, 6),
        (0, 0),
        (-4, -5),
        (-12, -9),
        (-10, 0),
        (-1, 1),
        (0, 1),
        (-7, -6),
    ];
    for (lower, upper) in pairs {
        let mut items = vec![lower, upper];
        items.sort_unstable();
        let median = median_of(&items, |&x| x);
        let published = median.high_water_mark();
        for margin in -20_i64..=20 {
            assert_eq!(
                ui_classify(10, margin, 10, published),
                classify_quadrant(10, margin, 10, median),
                "median {{{lower}, {upper}}} published as {published}, margin {margin}: \
                 screen and classifier disagree"
            );
        }
    }
}

/// The old `f64` comparison, kept here ONLY as the oracle: this is the exact
/// expression O-L20 deleted, and the integer rule must reproduce it. A single
/// divergent input means a boundary case silently moved.
#[test]
fn integer_threshold_reproduces_the_removed_f64_comparison() {
    for lower in -12_i64..=12 {
        for upper in lower..=12 {
            let mean = (lower as f64 + upper as f64) / 2.0;
            let published = median_of(&[lower, upper], |&x| x).high_water_mark();
            for margin in -15_i64..=15 {
                let old_high = (margin as f64) >= mean;
                let new_high = margin >= published;
                assert_eq!(
                    old_high, new_high,
                    "median {{{lower}, {upper}}} (mean {mean}), margin {margin}: \
                     the f64 rule said high={old_high}, the integer threshold \
                     {published} says high={new_high}"
                );
            }
        }
    }
}

/// A fractional median that is BELOW zero must round up (toward zero), not
/// away from it: the median of `{-4, -5}` is `-4.5`, whose ceil is `-4`, and
/// margin `-4` is high while `-5` is low — the mirror of the positive case.
#[test]
fn negative_fractional_median_ceils_toward_zero() {
    let mut items = vec![-4_i64, -5];
    items.sort_unstable();
    let median = median_of(&items, |&x| x);
    assert_eq!(median.lower_upper(), (-5, -4));
    assert_eq!(median.high_water_mark(), -4);
    assert_eq!(
        classify_quadrant(10, -5, 10, median),
        MenuQuadrant::Plowhorse
    );
    assert_eq!(classify_quadrant(10, -4, 10, median), MenuQuadrant::Star);
}

/// End to end through the query: an even-length product set with an odd-sum
/// margin median publishes the ceil, and the screen's rule applied to that
/// published value classifies both products the way the crate does.
#[test]
fn query_even_length_set_publishes_a_screen_agreeing_threshold() {
    let conn = fresh();
    seed_product(&conn, "A", 100, 0); // margin/unit 100
    seed_product(&conn, "B", 105, 0); // margin/unit 105
    complete_sale(&conn, "A", 1, 100); // total_margin 100, revenue 100
    complete_sale(&conn, "B", 1, 105); // total_margin 105, revenue 105

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 2);

    let (lower, upper) = result.median_margin_range();
    assert_eq!((lower, upper), (100, 105), "exact median is 102.5");
    assert_eq!(
        result.median_margin, 103,
        "ceil(102.5) = 103; publishing 102 would misclassify the 102-margin row"
    );
    assert_eq!(result.median_volume, 1, "volume median is odd-length here");

    // Recompute the crate's own classification from the published thresholds
    // and the exact interval, then hold the screen's rule to it row by row.
    let margin_median = margin_median_of(&result.rows);
    for row in &result.rows {
        let exact = classify_quadrant(
            row.total_volume,
            row.total_margin_minor,
            result.median_volume,
            margin_median,
        );
        let via_screen_rule = ui_classify(
            row.total_volume,
            row.total_margin_minor,
            result.median_volume,
            result.median_margin,
        );
        assert_eq!(
            via_screen_rule, exact,
            "row {} classified differently by the screen and the crate",
            row.sku
        );
    }
    // Margins are 100 and 105 against a median of 102.5: the 100 row is low
    // margin (Plowhorse, volumes tie at the median so volume is high) and the
    // 105 row is high margin (Star).
    let a = result.rows.iter().find(|r| r.sku == "A").unwrap();
    assert_eq!(
        classify_quadrant(
            a.total_volume,
            a.total_margin_minor,
            result.median_volume,
            margin_median
        ),
        MenuQuadrant::Plowhorse
    );
}

/// `classify_quadrant_with_range` is the same classifier, so it must agree
/// with `classify_quadrant` for the same median — including a reversed pair.
#[test]
fn classify_with_range_matches_classify() {
    let median = median_of(&[4_i64, 5], |&x| x);
    for margin in -5_i64..=15 {
        assert_eq!(
            classify_quadrant_with_range(10, margin, 10, (4, 5)),
            classify_quadrant(10, margin, 10, median),
            "margin {margin}"
        );
        assert_eq!(
            classify_quadrant_with_range(10, margin, 10, (5, 4)),
            classify_quadrant(10, margin, 10, median),
            "reversed pair, margin {margin}"
        );
    }
}

/// `high_water_mark` must never overflow: the previous `f64` form added the
/// two middle values, which overflows `i64` for a large positive/negative
/// pair even though their mean is representable.
#[test]
fn high_water_mark_does_not_overflow_at_the_extremes() {
    let big = median_of(&[i64::MAX, i64::MAX], |&x| x);
    assert_eq!(big.high_water_mark(), i64::MAX);

    let small = median_of(&[i64::MIN, i64::MIN], |&x| x);
    assert_eq!(small.high_water_mark(), i64::MIN);

    // The pair that overflowed the old `(a + b) / 2.0`? The f64 form did not
    // overflow, but an integer `(a + b) / 2` would: this is why the sum is
    // never formed.
    // `i64::MIN` with a near-maximum partner: BOTH `lower + upper` and
    // `upper - lower` overflow here, which is why the halves are taken
    // separately. The true ceil of (MIN + MAX - 1) / 2 is -1.
    let spread = median_of(&[i64::MIN, i64::MAX - 1], |&x| x);
    assert_eq!(spread.lower_upper(), (i64::MIN, i64::MAX - 1));
    assert_eq!(spread.high_water_mark(), -1);

    // A zero mean across the widest span.
    let wide = median_of(&[i64::MIN, i64::MAX], |&x| x);
    assert_eq!(wide.high_water_mark(), 0);
}

// ── REP-03: the day is the STORE's day, not UTC ────────────────────

/// A day selected on the screen is a STORE-LOCAL day, and the sale times it
/// has to match are UTC instants. This query used to compare the two directly:
/// `created_at >= '2026-12-09' AND created_at < date('2026-12-09', '+1 day')`.
/// For a WIB store (Asia/Jakarta, +07:00 -- the zone the setup wizard writes)
/// the report therefore started seven hours LATE on the start day and ended
/// seven hours late on the end day, so up to seven hours of takings were
/// reported one calendar day off -- and disagreed with every other report
/// screen, which all bucket with `DATE(created_at, <store offset>)`.
///
/// The fixture straddles both edges of local 2026-12-09 in WIB:
///
///   2026-12-08T20:00:00Z = 2026-12-09 03:00 WIB  -- IN  (would be missed)
///   2026-12-09T16:00:00Z = 2026-12-09 23:00 WIB  -- IN
///   2026-12-09T17:30:00Z = 2026-12-10 00:30 WIB  -- OUT (would be counted)
///
/// RED before the fix: volume 1 / revenue 1000, i.e. the first sale missing and
/// the third counted -- the day shifted by seven hours in both directions.
#[test]
fn menu_engineering_buckets_the_day_in_the_stores_zone() {
    let conn = fresh();
    let updated = conn
        .execute(
            "INSERT INTO locations (id, name, timezone, is_primary)
             VALUES ('store-tz', 'TZ Store', 'Asia/Jakarta', 1)
             ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone, is_primary = 1",
            [],
        )
        .unwrap();
    assert_eq!(updated, 1, "the fixture must install a primary store zone");
    seed_product(&conn, "KOPI", 1000, 0);
    seed_sale_at(
        &conn,
        "me-wib-early",
        "KOPI",
        "2026-12-08T20:00:00.000Z",
        1000,
    );
    seed_sale_at(
        &conn,
        "me-wib-late",
        "KOPI",
        "2026-12-09T16:00:00.000Z",
        1000,
    );
    seed_sale_at(
        &conn,
        "me-wib-next-day",
        "KOPI",
        "2026-12-09T17:30:00.000Z",
        4000,
    );

    let result = query_menu_engineering(&conn, "2026-12-09", "2026-12-09").unwrap();

    assert_eq!(result.rows.len(), 1, "one product, one currency, one row");
    let row = &result.rows[0];
    assert_eq!(
        row.total_volume, 2,
        "both sales inside the WIB day must be counted, and the 00:30 WIB sale of the \
         next day must not; got {}",
        row.total_volume
    );
    assert_eq!(
        row.total_revenue_minor, 2000,
        "1000 (03:00 WIB) + 1000 (23:00 WIB); the 4000 of 00:30 WIB belongs to 2026-12-10; \
         got {}",
        row.total_revenue_minor
    );
}

/// The zone is read from the STORE, not the host: two stores that differ only in
/// `locations.timezone` must report different days for the same instants. This
/// is the half a device-local `strftime('%H')` implementation would fail.
#[test]
fn menu_engineering_day_depends_on_the_store_zone() {
    let conn = fresh();
    seed_product(&conn, "KOPI", 1000, 0);
    seed_sale_at(&conn, "me-zone", "KOPI", "2026-12-09T16:00:00.000Z", 1000);

    conn.execute(
        "INSERT INTO locations (id, name, timezone, is_primary)
         VALUES ('store-tz', 'TZ Store', 'UTC', 1)
         ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone, is_primary = 1",
        [],
    )
    .unwrap();
    let utc = query_menu_engineering(&conn, "2026-12-09", "2026-12-09").unwrap();
    assert_eq!(utc.rows[0].total_volume, 1, "16:00Z is inside the UTC day");

    conn.execute(
        "UPDATE locations SET timezone = 'Asia/Jakarta' WHERE id = 'store-tz'",
        [],
    )
    .unwrap();
    let wib = query_menu_engineering(&conn, "2026-12-09", "2026-12-09").unwrap();
    assert_eq!(
        wib.rows[0].total_volume, 1,
        "16:00Z is 23:00 WIB, still inside the same local day"
    );
    let next_wib_day = query_menu_engineering(&conn, "2026-12-10", "2026-12-10").unwrap();
    assert!(
        next_wib_day.rows.is_empty(),
        "the sale must not move to the next day: 16:00Z is 23:00 WIB on the 9th"
    );
}

/// The offset is inverted on purpose: store-local midnight is the UTC instant
/// MINUS the offset. A WEST-of-UTC store is where the inversion is visible,
/// because its day starts on the PREVIOUS UTC day — with the sign left alone,
/// the window would start five hours too late and lose the sale entirely.
#[test]
fn menu_engineering_handles_a_west_of_utc_store() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO locations (id, name, timezone, is_primary)
         VALUES ('store-tz', 'TZ Store', '-05:00', 1)
         ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone, is_primary = 1",
        [],
    )
    .unwrap();
    seed_product(&conn, "KOPI", 1000, 0);
    // 2026-12-10T02:00:00Z is 21:00 on 2026-12-09 in UTC-05:00.
    seed_sale_at(&conn, "me-est", "KOPI", "2026-12-10T02:00:00.000Z", 1000);

    let day = query_menu_engineering(&conn, "2026-12-09", "2026-12-09").unwrap();
    assert_eq!(
        day.rows.len(),
        1,
        "the 21:00 local sale belongs to 2026-12-09, whose UTC window starts at 2026-12-09T05:00Z",
    );
    assert_eq!(day.rows[0].total_volume, 1, "one sale, one unit");

    let next = query_menu_engineering(&conn, "2026-12-10", "2026-12-10").unwrap();
    assert!(
        next.rows.is_empty(),
        "2026-12-10 local starts at 2026-12-10T05:00Z, after the sale"
    );
}

/// `MARGIN-PRICED-AT-LIST-01` (menu arm): a price-overridden line stores the LIST
/// price in `unit_minor` and the OVERRIDDEN total in `line_minor`, so summing
/// `(unit − cost) × qty` credited the shop with profit it never made. The matrix's
/// margin is revenue minus cost at the price actually charged.
#[test]
fn menu_engineering_prices_an_overridden_line_at_what_was_charged() {
    let conn = fresh();
    seed_product(&conn, "OVR-E", 1000, 300);
    let sale_id = complete_sale(&conn, "OVR-E", 2, 1000);
    conn.execute(
        "UPDATE sale_lines SET line_minor = 1600 WHERE sale_id = ?1",
        rusqlite::params![sale_id],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].total_volume, 2);
    assert_eq!(result.rows[0].total_revenue_minor, 1600);
    assert_eq!(
        result.rows[0].total_margin_minor, 1000,
        "contribution margin is charged revenue (1600) minus cost (2 x 300)"
    );
}

/// `REPORT-PRODUCT-JOIN-CROSSES-TENANTS-01`: `products` is unique on
/// `(tenant_id, sku)` (`20261020_product_type_check.sql:81`), so two tenants may
/// hold the same SKU in one file. The report joined on the SKU alone, so every
/// line whose SKU existed twice matched TWO product rows and the SUMs doubled.
#[test]
fn menu_engineering_does_not_multiply_a_line_whose_sku_exists_in_two_tenants() {
    let conn = fresh();
    seed_product(&conn, "DUP-E", 1000, 300);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('t2-dup', 'DUP-E', 'DUP-E other tenant', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();
    complete_sale(&conn, "DUP-E", 1, 1000);

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1, "one product, one row");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "the line must not be counted once per tenant that shares its SKU"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
}

/// `MENU-ENGINEERING-REFUNDS-NOT-NETTED-01`: a refund never transitions its sale
/// (`db/refunds.rs:290` keeps it `completed`), and this report never read the
/// refund ledger — so refunded units and revenue still counted as sold with full
/// margin. The revenue reports surface refunds (REP-04); the product matrix must at
/// least stop counting them as sales.
#[test]
fn menu_engineering_nets_units_refunded_in_the_window() {
    let conn = fresh();
    seed_product(&conn, "REF-E", 1000, 300);
    let sale_id = complete_sale(&conn, "REF-E", 2, 1000);
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by)
         VALUES ('rf-1', ?1, 1000, 'USD', 'damaged', 'u1')",
        rusqlite::params![sale_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
         VALUES ('rfl-1', 'rf-1', ?1, 'REF-E', 1, 1000, 1000, 'USD')",
        rusqlite::params![line_id],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].total_volume, 1, "2 sold minus 1 refunded");
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(
        result.rows[0].total_margin_minor, 700,
        "margin is (2000 - 1 x 300 cost) minus the refunded (1000 - 300)"
    );
}

/// Netting introduced a new case: a product sold and then FULLY refunded inside the
/// window has nothing net sold. Leaving the zero row in would put a product with no
/// sales into the quadrant matrix (and, at a zero median, into `Star`).
#[test]
fn menu_engineering_drops_a_product_fully_refunded_in_the_window() {
    let conn = fresh();
    seed_product(&conn, "FULL-REF", 1000, 300);
    let sale_id = complete_sale(&conn, "FULL-REF", 2, 1000);
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by)
         VALUES ('rf-all', ?1, 2000, 'USD', 'returned', 'u1')",
        rusqlite::params![sale_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
         VALUES ('rfl-all', 'rf-all', ?1, 'FULL-REF', 2, 1000, 2000, 'USD')",
        rusqlite::params![line_id],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert!(
        result.rows.is_empty(),
        "nothing net sold means no row in the matrix, got {:?}",
        result
            .rows
            .iter()
            .map(|r| (&r.sku, r.total_volume))
            .collect::<Vec<_>>()
    );
}

/// MONEY-BOUNDS: poisoned stored rows (written past every ingest door)
/// can each fit `i64` per SQL group while their merged total does not.
/// The merge fold used `+=`, which wraps where overflow checks are off
/// and panics where they are on — the report must refuse instead of
/// publishing a wrapped total or crashing.
#[test]
fn menu_engineering_refuses_poisoned_rows_that_overflow_the_merge() {
    let conn = fresh();
    seed_product(&conn, "POISON-E", 500, 0);
    let first = complete_sale(&conn, "POISON-E", 1, 500);
    let second = complete_sale(&conn, "POISON-E", 1, 600);
    // Two price points => two SQL groups, each fitting i64 on its own;
    // only the Rust merge fold sums volume/revenue/margin past i64::MAX.
    for (sale_id, unit_minor) in [(&first, i64::MAX - 10), (&second, i64::MAX - 11)] {
        conn.execute(
            "UPDATE sale_lines SET qty = ?1, unit_minor = ?2, line_minor = ?2, \
             cost_minor = 0 WHERE sale_id = ?3",
            params![i64::MAX / 2 + 1, unit_minor, sale_id],
        )
        .unwrap();
    }

    let err = query_menu_engineering(&conn, "2000-01-01", "2099-12-31")
        .expect_err("merged totals past i64::MAX must refuse, not wrap");
    assert!(
        matches!(err, kasirmu_core::CoreError::Validation { .. }),
        "expected a validation refusal, got {err:?}"
    );
}

/// MONEY-BOUNDS: refund netting is the same door from the other side —
/// a poisoned negative sold total minus a poisoned positive refund
/// underflows `i64`. The `-=` folds wrapped/panicked; netting must
/// refuse with the query's existing error type.
#[test]
fn menu_engineering_refuses_poisoned_refund_that_overflows_netting() {
    let conn = fresh();
    seed_product(&conn, "REF-POISON", 1000, 300);
    let sale_id = complete_sale(&conn, "REF-POISON", 2, 1000);
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE sale_lines SET line_minor = ?1, cost_minor = 0 WHERE id = ?2",
        params![-(i64::MAX - 10), line_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by) \
         VALUES ('rf-poison', ?1, 1000, 'USD', 'damaged', 'u1')",
        rusqlite::params![sale_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) \
         VALUES ('rfl-poison', 'rf-poison', ?1, 'REF-POISON', 1, ?2, ?2, 'USD')",
        rusqlite::params![line_id, i64::MAX - 10],
    )
    .unwrap();

    let err = query_menu_engineering(&conn, "2000-01-01", "2099-12-31")
        .expect_err("refund netting past i64::MIN must refuse, not wrap");
    assert!(
        matches!(err, kasirmu_core::CoreError::Validation { .. }),
        "expected a validation refusal, got {err:?}"
    );
}

fn merge_probe_row(
    total_volume: i64,
    total_margin_minor: i64,
    total_revenue_minor: i64,
) -> MenuEngineeringRow {
    MenuEngineeringRow {
        product_id: "probe".to_string(),
        sku: "PROBE".to_string(),
        name: "Probe".to_string(),
        total_volume,
        unit_price_minor: 0,
        unit_cost_minor: 0,
        margin_per_unit: 0,
        total_margin_minor,
        total_revenue_minor,
        currency: "USD".to_string(),
    }
}

/// Each merge fold is checked on its own: reverting any one of the
/// three to `+=` must fail exactly its case here.
#[test]
fn merge_same_product_rows_refuses_each_overflowing_total() {
    let cases = [
        (
            "total_volume",
            merge_probe_row(i64::MAX, 0, 0),
            merge_probe_row(1, 0, 0),
        ),
        (
            "total_margin_minor",
            merge_probe_row(1, i64::MAX, 0),
            merge_probe_row(1, 1, 0),
        ),
        (
            "total_margin_minor",
            merge_probe_row(1, i64::MIN, 0),
            merge_probe_row(1, -1, 0),
        ),
        (
            "total_revenue_minor",
            merge_probe_row(1, 0, i64::MAX),
            merge_probe_row(1, 0, 1),
        ),
    ];
    for (expected_field, first, second) in cases {
        let err = merge_same_product_rows(vec![first, second])
            .expect_err("an overflowing merged total must refuse");
        match err {
            kasirmu_core::CoreError::Validation { field, .. } => {
                assert_eq!(field, expected_field)
            }
            other => panic!("expected a validation refusal, got {other:?}"),
        }
    }
}

/// Each refund-netting subtraction is checked on its own, against a
/// real refund row (1 unit, 1000 revenue, 300 snapshot cost).
#[test]
fn subtract_refunds_refuses_each_overflowing_total() {
    // (row volume, row revenue, row margin, expected field)
    let cases = [
        (i64::MIN, 5000, 5000, "total_volume"),
        (10, i64::MIN, 5000, "total_revenue_minor"),
        (10, 5000, i64::MIN, "total_margin_minor"),
    ];
    for (volume, revenue, margin, expected_field) in cases {
        let conn = fresh();
        let product_id = seed_product(&conn, "REF-SUB", 1000, 300);
        let sale_id = complete_sale(&conn, "REF-SUB", 2, 1000);
        let line_id: String = conn
            .query_row(
                "SELECT id FROM sale_lines WHERE sale_id = ?1",
                rusqlite::params![sale_id],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by) \
             VALUES ('rf-sub', ?1, 1000, 'USD', 'damaged', 'u1')",
            rusqlite::params![sale_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) \
             VALUES ('rfl-sub', 'rf-sub', ?1, 'REF-SUB', 1, 1000, 1000, 'USD')",
            rusqlite::params![line_id],
        )
        .unwrap();

        let mut row = merge_probe_row(volume, margin, revenue);
        row.product_id = product_id;
        row.sku = "REF-SUB".to_string();
        let mut rows = vec![row];
        let err = subtract_refunds(
            &conn,
            &mut rows,
            "2000-01-01T00:00:00.000Z",
            "2099-12-31T00:00:00.000Z",
        )
        .expect_err("an overflowing netted total must refuse");
        match err {
            kasirmu_core::CoreError::Validation { field, .. } => {
                assert_eq!(field, expected_field)
            }
            other => panic!("expected a validation refusal, got {other:?}"),
        }
    }
}

/// The refund margin delta itself (`revenue - cost`) is checked: a
/// poisoned negative cost snapshot makes it overflow before any
/// netting subtraction runs.
#[test]
fn subtract_refunds_refuses_overflowing_margin_delta() {
    let conn = fresh();
    let product_id = seed_product(&conn, "REF-DELTA", 1000, 300);
    let sale_id = complete_sale(&conn, "REF-DELTA", 1, 1000);
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE sale_lines SET cost_minor = ?1 WHERE id = ?2",
        params![-(i64::MAX - 10), line_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by) \
         VALUES ('rf-delta', ?1, 1000, 'USD', 'damaged', 'u1')",
        rusqlite::params![sale_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) \
         VALUES ('rfl-delta', 'rf-delta', ?1, 'REF-DELTA', 1, ?2, ?2, 'USD')",
        rusqlite::params![line_id, i64::MAX - 10],
    )
    .unwrap();

    let mut row = merge_probe_row(10, i64::MAX, i64::MAX);
    row.product_id = product_id;
    row.sku = "REF-DELTA".to_string();
    let mut rows = vec![row];
    let err = subtract_refunds(
        &conn,
        &mut rows,
        "2000-01-01T00:00:00.000Z",
        "2099-12-31T00:00:00.000Z",
    )
    .expect_err("an overflowing refund margin delta must refuse");
    match err {
        kasirmu_core::CoreError::Validation { field, .. } => {
            assert_eq!(field, "total_margin_minor")
        }
        other => panic!("expected a validation refusal, got {other:?}"),
    }
}

/// Rows are documented as sorted by total revenue descending, and that
/// revenue is the NET figure after refund netting: a product whose
/// refunds drop it below another product must move below it, or the
/// sheet (and any top-N read of it) ranks refunded money as sold.
#[test]
fn menu_engineering_orders_rows_by_net_revenue_after_refund_netting() {
    let conn = fresh();
    seed_product(&conn, "NET-A", 1000, 300);
    seed_product(&conn, "NET-B", 1000, 300);
    let sale_a = complete_sale(&conn, "NET-A", 10, 1000);
    complete_sale(&conn, "NET-B", 5, 1000);
    let line_a: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            params![sale_a],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by) \
         VALUES ('rf-net-order', ?1, 9000, 'USD', 'damaged', 'u1')",
        params![sale_a],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) \
         VALUES ('rfl-net-order', 'rf-net-order', ?1, 'NET-A', 9, 1000, 9000, 'USD')",
        params![line_a],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    let skus: Vec<&str> = result.rows.iter().map(|r| r.sku.as_str()).collect();
    assert_eq!(
        skus,
        ["NET-B", "NET-A"],
        "net revenue 5000 must rank above net revenue 1000: {:?}",
        result
            .rows
            .iter()
            .map(|r| (r.sku.as_str(), r.total_revenue_minor))
            .collect::<Vec<_>>()
    );
}

/// Equal-revenue rows must come out in one deterministic order (sku,
/// then product id, then currency), not in hash-map iteration order:
/// the same day queried twice must print the same sheet.
#[test]
fn merge_same_product_rows_orders_revenue_ties_deterministically() {
    let rows: Vec<MenuEngineeringRow> = [
        "TIE-H", "TIE-A", "TIE-F", "TIE-C", "TIE-G", "TIE-B", "TIE-E", "TIE-D",
    ]
    .iter()
    .map(|sku| {
        let mut row = merge_probe_row(1, 100, 1000);
        row.product_id = format!("id-{sku}");
        row.sku = (*sku).to_string();
        row
    })
    .collect();

    let merged = merge_same_product_rows(rows).unwrap();
    let skus: Vec<&str> = merged.iter().map(|r| r.sku.as_str()).collect();
    assert_eq!(
        skus,
        [
            "TIE-A", "TIE-B", "TIE-C", "TIE-D", "TIE-E", "TIE-F", "TIE-G", "TIE-H"
        ]
    );
}

/// Twin parity with `kasirmu_core::db::reports`: every core report refuses a
/// malformed date bound with `CoreError::Validation` at the door
/// (`check_date_bound`), because SQLite date functions silently NULL garbage.
/// Menu engineering skipped that gate: garbage bounds surfaced as a database
/// error from reading the NULL bound, and a non-existent calendar day such
/// as 2026-02-31 was silently normalised by SQLite to 2026-03-03, so the
/// report served a different day's money than the one asked for.
#[test]
fn menu_engineering_refuses_malformed_date_bounds_as_validation() {
    let conn = fresh();
    seed_product(&conn, "COFFEE", 100, 40);
    // The day SQLite normalises 2026-02-31 into: it must never be served
    // under the February label.
    seed_sale_at(&conn, "me-mar3", "COFFEE", "2026-03-03T12:00:00.000Z", 500);

    for (start, end, field) in [
        ("garbage", "2026-12-09", "start_date"),
        ("2026-12-09", "2026-13-01", "end_date"),
        ("2026-02-31", "2026-02-31", "start_date"),
        ("2026-02-01", "2026-02-29", "end_date"),
        ("2026-2-01", "2026-02-28", "start_date"),
    ] {
        match query_menu_engineering(&conn, start, end) {
            Err(CoreError::Validation { field: got, .. }) => {
                assert_eq!(got, field, "bound {start}..{end} must name {field}")
            }
            Err(other) => panic!("bound {start}..{end} must refuse as Validation, got {other:?}"),
            Ok(result) => panic!(
                "bound {start}..{end} must refuse, got {} rows",
                result.rows.len()
            ),
        }
    }

    // A real leap day stays legitimate.
    assert!(query_menu_engineering(&conn, "2028-02-29", "2028-02-29").is_ok());
}

#[test]
fn menu_engineering_refuses_a_reversed_date_range_as_validation() {
    let conn = fresh();
    seed_product(&conn, "COFFEE", 100, 40);
    seed_sale_at(
        &conn,
        "me-reversed",
        "COFFEE",
        "2026-12-09T12:00:00.000Z",
        500,
    );

    // The same window in order serves the sale, so an empty answer for the
    // transposed bounds would read as "nothing sold" over a day that traded.
    let in_order = query_menu_engineering(&conn, "2026-12-09", "2026-12-09").unwrap();
    assert_eq!(in_order.rows.len(), 1);

    match query_menu_engineering(&conn, "2026-12-10", "2026-12-09") {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "end_date"),
        Err(other) => panic!("reversed bounds must refuse as Validation, got {other:?}"),
        Ok(result) => panic!(
            "reversed bounds must refuse, got {} rows",
            result.rows.len()
        ),
    }
}

fn line_id_of(conn: &Connection, sale_id: &str) -> String {
    conn.query_row(
        "SELECT id FROM sale_lines WHERE sale_id = ?1",
        rusqlite::params![sale_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn seed_refund(
    conn: &Connection,
    refund_id: &str,
    sale_id: &str,
    line_id: &str,
    sku: &str,
    qty: i64,
    line_minor: i64,
) {
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by) \
         VALUES (?1, ?2, ?3, 'USD', 'returned', 'u1')",
        rusqlite::params![refund_id, sale_id, line_minor],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'USD')",
        rusqlite::params![
            format!("{refund_id}-line"),
            refund_id,
            line_id,
            sku,
            qty,
            line_minor / qty,
            line_minor
        ],
    )
    .unwrap();
}

/// Refunds are netted on the REFUND's day, sales on the SALE's day, so a
/// window can legitimately net negative: two units sold before the window
/// and refunded inside it against one unit sold inside it. The row filter
/// that drops a fully refunded (exact-zero) product also dropped this
/// negative row, so the matrix silently lost -1 unit / -1000 revenue /
/// -700 margin and the medians were taken without it. Only an all-zero
/// row has nothing to report.
#[test]
fn menu_engineering_keeps_a_product_whose_refunds_exceed_its_window_sales() {
    let conn = fresh();
    seed_product(&conn, "NEG-NET", 1000, 300);
    let prior_sale = complete_sale(&conn, "NEG-NET", 2, 1000);
    conn.execute(
        "UPDATE sales SET created_at = '2020-06-01T00:00:00.000Z' WHERE id = ?1",
        rusqlite::params![prior_sale],
    )
    .unwrap();
    complete_sale(&conn, "NEG-NET", 1, 1000);
    seed_refund(
        &conn,
        "rf-neg-net",
        &prior_sale,
        &line_id_of(&conn, &prior_sale),
        "NEG-NET",
        2,
        2000,
    );

    let result = query_menu_engineering(&conn, "2021-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1, "a negative net is still a net");
    let row = &result.rows[0];
    assert_eq!(row.total_volume, -1, "1 sold in window minus 2 refunded");
    assert_eq!(row.total_revenue_minor, -1000);
    assert_eq!(
        row.total_margin_minor, -700,
        "gross margin 700 minus refunded margin (2000 - 2 x 300)"
    );
}

/// The same filter, one dimension over: volume and revenue can net to
/// exactly zero while margin does not, when the refunded unit was sold at
/// a different cost snapshot than the unit sold in the window. Dropping
/// the row hid a real -200 margin; only volume, revenue AND margin all
/// zero means nothing net happened.
#[test]
fn menu_engineering_keeps_a_zero_volume_row_with_nonzero_net_margin() {
    let conn = fresh();
    seed_product(&conn, "ZERO-VOL", 1000, 300);
    let prior_sale = complete_sale(&conn, "ZERO-VOL", 1, 1000);
    conn.execute(
        "UPDATE sales SET created_at = '2020-06-01T00:00:00.000Z' WHERE id = ?1",
        rusqlite::params![prior_sale],
    )
    .unwrap();
    conn.execute(
        "UPDATE sale_lines SET cost_minor = 100 WHERE sale_id = ?1",
        rusqlite::params![prior_sale],
    )
    .unwrap();
    complete_sale(&conn, "ZERO-VOL", 1, 1000);
    seed_refund(
        &conn,
        "rf-zero-vol",
        &prior_sale,
        &line_id_of(&conn, &prior_sale),
        "ZERO-VOL",
        1,
        1000,
    );

    let result = query_menu_engineering(&conn, "2021-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1, "zero volume, nonzero margin");
    let row = &result.rows[0];
    assert_eq!(row.total_volume, 0);
    assert_eq!(row.total_revenue_minor, 0);
    assert_eq!(
        row.total_margin_minor, -200,
        "window margin 700 minus refunded margin (1000 - 100 snapshot cost)"
    );
}

/// Mutation pins: revenue ties break on `sku`, then `product_id`, then
/// currency — each key in turn, so equal-revenue rows for one sku
/// (reused sku, two currencies) still print in data order.
#[test]
fn sort_menu_rows_breaks_revenue_ties_on_product_then_currency() {
    let mut rows: Vec<MenuEngineeringRow> = [
        ("id-b", "SAME", "USD"),
        ("id-a", "SAME", "USD"),
        ("id-a", "SAME", "IDR"),
        ("id-a", "AAA", "USD"),
    ]
    .iter()
    .map(|(product_id, sku, currency)| {
        let mut row = merge_probe_row(1, 100, 1_000);
        row.product_id = (*product_id).to_string();
        row.sku = (*sku).to_string();
        row.currency = (*currency).to_string();
        row
    })
    .collect();
    sort_menu_rows(&mut rows);
    let order: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| (r.sku.as_str(), r.product_id.as_str(), r.currency.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![
            ("AAA", "id-a", "USD"),
            ("SAME", "id-a", "IDR"),
            ("SAME", "id-a", "USD"),
            ("SAME", "id-b", "USD"),
        ]
    );
}

/// Mutation pin: the published volume median is the ceil of the exact
/// median, the same threshold rule as margin — volumes {1, 2} publish
/// 2 (a volume of 1 is below the 1.5 median), never the floor.
#[test]
fn volume_median_of_even_set_publishes_the_ceil() {
    let rows = vec![merge_probe_row(1, 0, 0), merge_probe_row(2, 0, 0)];
    assert_eq!(volume_median_of(&rows), 2);
    let rows = vec![merge_probe_row(2, 0, 0), merge_probe_row(4, 0, 0)];
    assert_eq!(volume_median_of(&rows), 3, "exact mean stays exact");
    let rows = vec![merge_probe_row(-2, 0, 0), merge_probe_row(-1, 0, 0)];
    assert_eq!(
        volume_median_of(&rows),
        -1,
        "ceil of -1.5 is -1, toward zero"
    );
}

/// Mutation pin: refund netting matches on sku as well as product
/// and currency. One product sold under two skus keeps two rows; a
/// refund of the old sku must net that row only, not whichever row
/// for the product happens to come first.
#[test]
fn subtract_refunds_nets_only_the_refunded_sku_row() {
    let conn = fresh();
    seed_product(&conn, "OLD-SKU", 1000, 300);
    let sale_id = complete_sale(&conn, "OLD-SKU", 1, 1000);
    seed_refund(
        &conn,
        "rf-sku-match",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "OLD-SKU",
        1,
        1000,
    );
    let product_id: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'OLD-SKU'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let mut rows: Vec<MenuEngineeringRow> = ["NEW-SKU", "OLD-SKU"]
        .iter()
        .map(|sku| {
            let mut row = merge_probe_row(10, 7_000, 10_000);
            row.product_id = product_id.clone();
            row.sku = (*sku).to_string();
            row
        })
        .collect();
    subtract_refunds(
        &conn,
        &mut rows,
        "2000-01-01T00:00:00.000Z",
        "2099-01-01T00:00:00.000Z",
    )
    .unwrap();
    assert_eq!(
        (rows[0].total_volume, rows[0].total_revenue_minor),
        (10, 10_000),
        "the other sku row is untouched"
    );
    assert_eq!(
        (
            rows[1].total_volume,
            rows[1].total_revenue_minor,
            rows[1].total_margin_minor
        ),
        (9, 9_000, 6_300),
        "the refunded sku row nets volume, revenue and margin"
    );
}

/// Mutation pin: only `completed` sales are menu revenue. An active or
/// pending sale has not been paid for yet and a voided one never will
/// be; a `status != 'voided'` filter counted the first two as sold
/// units with full margin.
#[test]
fn menu_engineering_counts_only_completed_sales() {
    let conn = fresh();
    seed_product(&conn, "COFFEE", 100, 40);
    seed_sale_at(&conn, "me-done", "COFFEE", "2026-07-10T10:00:00.000Z", 500);
    for (sale_id, status, line_minor) in [
        ("me-active", "active", 9_001),
        ("me-pending", "pending", 9_002),
        ("me-voided", "voided", 9_003),
    ] {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES (?1, ?2, 'USD', 1, ?3, '2026-07-10T11:00:00.000Z', '2026-07-10T11:00:00.000Z', ?2, 0)",
            params![sale_id, line_minor, status],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES (?1, ?2, 'COFFEE', 1, ?3, ?3, 'USD', 0)",
            params![format!("sl-{sale_id}"), sale_id, line_minor],
        )
        .unwrap();
    }

    let result = query_menu_engineering(&conn, "2026-07-01", "2026-07-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(
        (
            result.rows[0].total_volume,
            result.rows[0].total_revenue_minor
        ),
        (1, 500),
        "active/pending/voided sales contribute no volume or revenue"
    );
}

/// Mutation pin: refund netting uses the same half-open window as the
/// sales aggregate — a refund at the first instant of the window nets,
/// one at the first instant after it does not. Either edge slipping
/// moves refunded money into the neighbouring period's matrix.
#[test]
fn subtract_refunds_window_is_half_open() {
    for (refund_at, expected_volume) in [
        ("2026-07-01T00:00:00.000Z", 9),
        ("2026-08-01T00:00:00.000Z", 10),
    ] {
        let conn = fresh();
        seed_product(&conn, "EDGE", 1000, 300);
        let sale_id = complete_sale(&conn, "EDGE", 1, 1000);
        seed_refund(
            &conn,
            "rf-edge",
            &sale_id,
            &line_id_of(&conn, &sale_id),
            "EDGE",
            1,
            1000,
        );
        conn.execute(
            "UPDATE refunds SET created_at = ?1 WHERE id = 'rf-edge'",
            params![refund_at],
        )
        .unwrap();
        let product_id: String = conn
            .query_row("SELECT id FROM products WHERE sku = 'EDGE'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let mut rows = vec![merge_probe_row(10, 7_000, 10_000)];
        rows[0].product_id = product_id;
        rows[0].sku = "EDGE".to_string();
        subtract_refunds(
            &conn,
            &mut rows,
            "2026-07-01T00:00:00.000Z",
            "2026-08-01T00:00:00.000Z",
        )
        .unwrap();
        assert_eq!(
            rows[0].total_volume, expected_volume,
            "refund at {refund_at} against the July window"
        );
    }
}

/// Mutation pin: refund netting matches on currency as well as
/// product and sku. The same product sold in two currencies keeps two
/// rows; a USD refund must net the USD row only, never whichever row
/// for the product happens to come first.
#[test]
fn subtract_refunds_nets_only_the_refunded_currency_row() {
    let conn = fresh();
    seed_product(&conn, "DUAL", 1000, 300);
    let sale_id = complete_sale(&conn, "DUAL", 1, 1000);
    seed_refund(
        &conn,
        "rf-currency-match",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "DUAL",
        1,
        1000,
    );
    let product_id: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'DUAL'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let mut rows: Vec<MenuEngineeringRow> = ["IDR", "USD"]
        .iter()
        .map(|currency| {
            let mut row = merge_probe_row(10, 7_000, 10_000);
            row.product_id = product_id.clone();
            row.sku = "DUAL".to_string();
            row.currency = (*currency).to_string();
            row
        })
        .collect();
    subtract_refunds(
        &conn,
        &mut rows,
        "2000-01-01T00:00:00.000Z",
        "2099-01-01T00:00:00.000Z",
    )
    .unwrap();
    assert_eq!(
        (rows[0].total_volume, rows[0].total_revenue_minor),
        (10, 10_000),
        "the IDR row is untouched by a USD refund"
    );
    assert_eq!(
        (
            rows[1].total_volume,
            rows[1].total_revenue_minor,
            rows[1].total_margin_minor
        ),
        (9, 9_000, 6_300),
        "the USD row nets volume, revenue and margin"
    );
}

/// Mutation pin: a row whose volume nets negative while revenue and
/// margin net to exactly zero is still a row. One unit sold at 100
/// (zero cost) and two refunded at 50 leaves -1 unit and no money;
/// a `total_volume > 0` retain dropped it and the medians never saw
/// the negative volume.
#[test]
fn menu_engineering_keeps_a_negative_volume_row_with_zero_net_money() {
    let conn = fresh();
    seed_product(&conn, "NEG-VOL", 100, 0);
    seed_sale_at(
        &conn,
        "me-neg-vol",
        "NEG-VOL",
        "2026-07-10T10:00:00.000Z",
        100,
    );
    seed_refund(
        &conn,
        "rf-neg-vol",
        "me-neg-vol",
        &line_id_of(&conn, "me-neg-vol"),
        "NEG-VOL",
        2,
        100,
    );
    conn.execute(
        "UPDATE refunds SET created_at = '2026-07-15T10:00:00.000Z' WHERE id = 'rf-neg-vol'",
        [],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2026-07-01", "2026-07-31").unwrap();
    assert_eq!(result.rows.len(), 1, "negative volume is still a net");
    let row = &result.rows[0];
    assert_eq!(
        (
            row.total_volume,
            row.total_revenue_minor,
            row.total_margin_minor
        ),
        (-1, 0, 0)
    );
    assert_eq!(result.median_volume, -1, "the median sees the negative row");
}

/// Mutation pin: an even-sum margin interval's threshold is its exact
/// mean, not its upper bound. Bounds (4, 6) publish 5, so a margin of
/// 5 is high; collapsing the lower bound to the upper published 6
/// and painted that row low. Odd-sum intervals cannot tell the two
/// apart, which is why this case is even-sum.
#[test]
fn classify_with_range_even_sum_threshold_is_the_exact_mean() {
    assert_eq!(
        classify_quadrant_with_range(10, 5, 10, (4, 6)),
        MenuQuadrant::Star,
        "margin 5 is at the (4, 6) median of 5"
    );
    assert_eq!(
        classify_quadrant_with_range(10, 5, 10, (6, 4)),
        MenuQuadrant::Star,
        "reversed bounds normalise to the same median"
    );
    assert_eq!(
        classify_quadrant_with_range(10, 4, 10, (4, 6)),
        MenuQuadrant::Plowhorse,
        "margin 4 is below the median of 5"
    );
}

/// Mutation pin: `from_bounds` normalises a reversed pair, so the
/// published interval always reads lower <= upper. The ceil is
/// symmetric in the two bounds, so classification alone cannot see
/// an inverted interval -- only `lower_upper` exposes it.
#[test]
fn margin_median_from_bounds_normalizes_a_reversed_pair() {
    let median = MarginMedian::from_bounds(5, 4);
    assert_eq!(median.lower_upper(), (4, 5));
    assert_eq!(median.high_water_mark(), 5, "ceil of 4.5");
    let negative = MarginMedian::from_bounds(-3, -10);
    assert_eq!(negative.lower_upper(), (-10, -3));
    assert_eq!(negative.high_water_mark(), -6, "ceil of -6.5");
    assert_eq!(MarginMedian::from_bounds(7, 7).lower_upper(), (7, 7));
}

/// Mutation pin: the merge key carries the sale-time sku, so one
/// product sold under two skus (a sku edit between eras) keeps one
/// row per era instead of fusing both eras under whichever sku the
/// merge saw first. Rows within one era still merge.
#[test]
fn merge_same_product_rows_keeps_sale_time_sku_eras_apart() {
    let mut old_era = merge_probe_row(2, 300, 2_000);
    old_era.sku = "SKU-OLD".to_string();
    let mut old_era_more = merge_probe_row(1, 100, 500);
    old_era_more.sku = "SKU-OLD".to_string();
    let mut new_era = merge_probe_row(3, 900, 4_500);
    new_era.sku = "SKU-NEW".to_string();

    let merged = merge_same_product_rows(vec![old_era, new_era, old_era_more]).unwrap();
    let rows: Vec<(&str, i64, i64, i64)> = merged
        .iter()
        .map(|r| {
            (
                r.sku.as_str(),
                r.total_volume,
                r.total_margin_minor,
                r.total_revenue_minor,
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![("SKU-NEW", 3, 900, 4_500), ("SKU-OLD", 3, 400, 2_500),],
        "same product, same currency, two sale-time skus: two rows, revenue order"
    );
}

/// A bound can be a real calendar day yet have no representable UTC
/// instant edge: `9999-12-31` in a UTC store needs the half-open end
/// `10000-01-01`, which SQLite `strftime` returns as NULL (surfacing
/// as a database error, not a refusal), and `0000-01-01` in a +07:00
/// store starts at `-001-12-31T17:00:00.000Z`, a string that sorts
/// before every stored timestamp and silently widens the window to
/// all history before the end bound. Both are caller-bound problems,
/// so both refuse as Validation naming the bound, like a malformed
/// or reversed bound. Neighbouring representable days stay legitimate.
#[test]
fn menu_engineering_refuses_bounds_with_no_representable_instant_edge() {
    let conn = fresh();
    match query_menu_engineering(&conn, "9999-12-31", "9999-12-31") {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "end_date"),
        Err(other) => panic!("9999-12-31 must refuse as Validation, got {other:?}"),
        Ok(result) => panic!(
            "9999-12-31 has no representable end edge, got {} rows",
            result.rows.len()
        ),
    }
    assert!(
        query_menu_engineering(&conn, "9999-12-30", "9999-12-30").is_ok(),
        "the day before the edge is representable and stays legitimate"
    );

    conn.execute(
        "INSERT INTO locations (id, name, timezone, is_primary)
         VALUES ('store-tz', 'TZ Store', 'Asia/Jakarta', 1)
         ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone, is_primary = 1",
        [],
    )
    .unwrap();
    match query_menu_engineering(&conn, "0000-01-01", "0000-01-01") {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "start_date"),
        Err(other) => panic!("0000-01-01 at +07:00 must refuse as Validation, got {other:?}"),
        Ok(result) => panic!(
            "0000-01-01 at +07:00 starts before year zero, got {} rows",
            result.rows.len()
        ),
    }
    assert!(
        query_menu_engineering(&conn, "0001-01-01", "0001-01-01").is_ok(),
        "the first representable local day stays legitimate"
    );
}

/// Stored garbage currency must not project as a menu row: the row's
/// revenue/margin would be denominated in a code that is not money in
/// any currency, and an empty code reformats as the workspace default
/// on screen. Twin of the margin stored-garbage refusal; spelling
/// variants of a real code stay legitimate (pinned above).
#[test]
fn menu_engineering_refuses_stored_garbage_line_currency() {
    for garbage in ["", "US1", "USDD"] {
        let conn = fresh();
        seed_product(&conn, "ME-GARBAGE", 700, 40);
        seed_sale_with_line(&conn, "me-garbage", "ME-GARBAGE", "USD", 700);
        conn.execute(
            "UPDATE sale_lines SET currency = ?1 WHERE sale_id = 'me-garbage'",
            params![garbage],
        )
        .unwrap();

        let err = query_menu_engineering(&conn, "2000-01-01", "2099-12-31")
            .expect_err("garbage line currency must not project menu money");
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "currency",
                    ..
                }
            ),
            "expected currency validation refusal for {garbage:?}, got {err:?}"
        );
    }
}

/// A refund line in a garbage currency matches no sale row, so it
/// silently never nets: the refunded unit keeps counting as sold at
/// full margin. Refuse by field name instead of overstating volume,
/// revenue and margin.
#[test]
fn menu_engineering_refuses_stored_garbage_refund_currency() {
    let conn = fresh();
    seed_product(&conn, "ME-RF-GARBAGE", 700, 40);
    seed_sale_with_line(&conn, "me-rf-garbage", "ME-RF-GARBAGE", "USD", 700);
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by)
         VALUES ('rf-garbage', 'me-rf-garbage', 700, 'USD', 'damaged', 'u1')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency)
         VALUES ('rfl-garbage', 'rf-garbage', 'sl-me-rf-garbage', 'ME-RF-GARBAGE', 1, 700, 700, 'US1')",
        [],
    )
    .unwrap();

    let err = query_menu_engineering(&conn, "2000-01-01", "2099-12-31")
        .expect_err("garbage refund currency must not silently skip netting");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "currency",
                ..
            }
        ),
        "expected currency validation refusal, got {err:?}"
    );
}

/// Mutation pin: refund netting matches on product identity as well
/// as sku and currency. A reused sku keeps two product rows (the
/// REP-05 era split); a refund of the newer product must net that
/// row only, not whichever same-sku row happens to come first --
/// dropping the product check from the match survived the suite.
#[test]
fn subtract_refunds_nets_only_the_refunded_product_row() {
    let conn = fresh();
    seed_product(&conn, "REUSED", 1000, 300);
    let sale_id = complete_sale(&conn, "REUSED", 1, 1000);
    seed_refund(
        &conn,
        "rf-product-match",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "REUSED",
        1,
        1000,
    );
    let product_id: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'REUSED'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let mut rows: Vec<MenuEngineeringRow> = ["other-era-product", product_id.as_str()]
        .iter()
        .map(|id| {
            let mut row = merge_probe_row(10, 7_000, 10_000);
            row.product_id = (*id).to_string();
            row.sku = "REUSED".to_string();
            row
        })
        .collect();
    subtract_refunds(
        &conn,
        &mut rows,
        "2000-01-01T00:00:00.000Z",
        "2099-01-01T00:00:00.000Z",
    )
    .unwrap();
    assert_eq!(
        (rows[0].total_volume, rows[0].total_revenue_minor),
        (10, 10_000),
        "the other product sharing the sku is untouched"
    );
    assert_eq!(
        (
            rows[1].total_volume,
            rows[1].total_revenue_minor,
            rows[1].total_margin_minor
        ),
        (9, 9_000, 6_300),
        "the refunded product row nets volume, revenue and margin"
    );
}

/// Twin parity with the core reports (round 159): a legacy line with no
/// snapshots must resolve its product from the SALE's tenant first, and the
/// refund aggregate must resolve the same product from the REFUND's tenant,
/// or the row carries another tenant's identity/cost and the refund never
/// nets against it.
#[test]
fn menu_engineering_legacy_line_and_refund_prefer_their_own_tenant_product() {
    let conn = fresh();
    seed_product(&conn, "LEG-TEN-E", 1000, 300);
    let sale_id = complete_sale(&conn, "LEG-TEN-E", 2, 1000);
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE sales SET tenant_id = 't2' WHERE id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute("DELETE FROM products WHERE sku = 'LEG-TEN-E'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('a-tenant', 'LEG-TEN-E', 'Alpha', 1000, 'USD', 't1', 300), \
                ('z-tenant', 'LEG-TEN-E', 'Zeta', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by, tenant_id) \
         VALUES ('rf-ten', ?1, 1000, 'USD', 'damaged', 'u1', 't2')",
        params![sale_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency) \
         VALUES ('rfl-ten', 'rf-ten', ?1, 'LEG-TEN-E', 1, 1000, 1000, 'USD')",
        params![line_id],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    let row = &result.rows[0];
    assert_eq!(row.product_id, "z-tenant", "the sale tenant's product");
    assert_eq!(row.name, "Zeta");
    assert_eq!(row.unit_cost_minor, 900, "the sale tenant's cost, not t1's");
    assert_eq!(row.total_volume, 1, "2 sold minus 1 refunded");
    assert_eq!(row.total_revenue_minor, 1000);
    assert_eq!(
        row.total_margin_minor, 100,
        "one net unit at the t2 cost: 1000 - 900"
    );
}

/// SKU identity is trimmed equality at both refund doors
/// (`create_refund` and the sync applier compare `trim()`ed SKUs and
/// store the caller's spelling verbatim), so a refund line stored as
/// ` REF-PAD ` is the same product as the sale line's `REF-PAD`.
/// Menu netting matched the raw strings, so that refund never netted:
/// the returned unit stayed counted as sold at full revenue and
/// margin, lifting the product's volume, quadrant and the medians.
/// The mirror case (padded sale-line SKU, unpadded refund) is the
/// same identity rule from the other side.
#[test]
fn menu_engineering_nets_refund_whose_sku_spelling_is_padded() {
    // Padded refund SKU against an unpadded sale line.
    let conn = fresh();
    seed_product(&conn, "REF-PAD", 1000, 300);
    let sale_id = complete_sale(&conn, "REF-PAD", 2, 1000);
    seed_refund(
        &conn,
        "rf-pad",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        " REF-PAD ",
        1,
        1000,
    );
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].sku, "REF-PAD");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "2 sold minus 1 refunded under a padded SKU spelling"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(result.rows[0].total_margin_minor, 700);

    // Padded sale-line SKU against an unpadded refund.
    let conn = fresh();
    seed_product(&conn, "SALE-PAD", 1000, 300);
    let sale_id = complete_sale(&conn, "SALE-PAD", 2, 1000);
    conn.execute(
        "UPDATE sale_lines SET sku = ' SALE-PAD ' WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    seed_refund(
        &conn,
        "rf-sale-pad",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "SALE-PAD",
        1,
        1000,
    );
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].sku, "SALE-PAD");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "2 sold under a padded SKU spelling minus 1 refunded"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(result.rows[0].total_margin_minor, 700);
}

/// SQLite `TRIM(x)` strips spaces only, but the refund doors compare
/// Rust-`trim()`ed SKUs, which also strip tabs and newlines. A refund
/// stored as `\tREF-WS\n` is therefore the same product as the sale
/// line's `REF-WS` at the door, yet space-only trimming in the report
/// left it un-netted: the returned unit stayed counted as sold at full
/// revenue and margin. The mirror case (tab/newline-padded sale-line
/// SKU, unpadded refund) is the same identity rule from the other side.
#[test]
fn menu_engineering_nets_refund_whose_sku_is_tab_newline_padded() {
    // Tab/newline-padded refund SKU against an unpadded sale line.
    let conn = fresh();
    seed_product(&conn, "REF-WS", 1000, 300);
    let sale_id = complete_sale(&conn, "REF-WS", 2, 1000);
    seed_refund(
        &conn,
        "rf-ws",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "\tREF-WS\n",
        1,
        1000,
    );
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].sku, "REF-WS");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "2 sold minus 1 refunded under a tab/newline-padded SKU spelling"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(result.rows[0].total_margin_minor, 700);

    // Tab/newline-padded sale-line SKU against an unpadded refund.
    let conn = fresh();
    seed_product(&conn, "SALE-WS", 1000, 300);
    let sale_id = complete_sale(&conn, "SALE-WS", 2, 1000);
    conn.execute(
        "UPDATE sale_lines SET sku = ?1 WHERE sale_id = ?2",
        params!["\r\nSALE-WS\t", sale_id],
    )
    .unwrap();
    seed_refund(
        &conn,
        "rf-sale-ws",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "SALE-WS",
        1,
        1000,
    );
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].sku, "SALE-WS");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "2 sold under a tab/newline-padded SKU spelling minus 1 refunded"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(result.rows[0].total_margin_minor, 700);
}

/// Currency identity is case/trim-insensitive (the EOD and margin
/// builders Rust-`trim()` the stored code before parsing), and this
/// report already accepts a space-padded spelling via SQL `TRIM`.
/// But bare SQLite `TRIM(x)` strips spaces only — the same trap the
/// SKU identity above names — so a legacy refund line stored as
/// `\tusd\n` projected as `\tUSD`, failed stored-currency validation,
/// and refused the WHOLE report instead of netting its unit. The
/// mirror case (tab/newline-padded sale-line currency) must merge
/// with the plain spelling into one row, not split or refuse.
#[test]
fn menu_engineering_nets_refund_whose_currency_is_tab_newline_padded() {
    // Tab/newline-padded refund currency against a plain sale line.
    let conn = fresh();
    seed_product(&conn, "CUR-WS", 1000, 300);
    let sale_id = complete_sale(&conn, "CUR-WS", 2, 1000);
    seed_refund(
        &conn,
        "rf-cur-ws",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "CUR-WS",
        1,
        1000,
    );
    conn.execute(
        "UPDATE refund_lines SET currency = ?1 WHERE refund_id = 'rf-cur-ws'",
        params!["\tusd\n"],
    )
    .unwrap();
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].currency, "USD");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "2 sold minus 1 refunded under a tab/newline-padded currency spelling"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(result.rows[0].total_margin_minor, 700);

    // Tab/newline-padded sale-line currency against a plain refund.
    let conn = fresh();
    seed_product(&conn, "CUR-SALE-WS", 1000, 300);
    let sale_id = complete_sale(&conn, "CUR-SALE-WS", 2, 1000);
    conn.execute(
        "UPDATE sale_lines SET currency = ?1 WHERE sale_id = ?2",
        params!["\r\nusd\t", sale_id],
    )
    .unwrap();
    seed_refund(
        &conn,
        "rf-cur-sale-ws",
        &sale_id,
        &line_id_of(&conn, &sale_id),
        "CUR-SALE-WS",
        1,
        1000,
    );
    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].currency, "USD");
    assert_eq!(
        result.rows[0].total_volume, 1,
        "2 sold under a tab/newline-padded currency spelling minus 1 refunded"
    );
    assert_eq!(result.rows[0].total_revenue_minor, 1000);
    assert_eq!(result.rows[0].total_margin_minor, 700);
}

/// MONEY-BOUNDS: the menu SQL computed `margin_per_unit` and
/// `total_margin_minor` as SQLite integer subtractions. SQLite turns an
/// overflowing integer subtraction into a REAL, so reading it back as
/// `i64` failed the whole report as a database error instead of the
/// Validation refusal naming the overflowing field that the merge and
/// refund-netting folds (and the margin report's exact-margin fix)
/// already produce. A margin that leaves `i64` must refuse by field
/// name, whichever subtraction leaves it.
#[test]
fn menu_engineering_refuses_unit_and_total_margin_overflow_by_field() {
    for (sku, unit_minor, line_minor, cost_minor, field) in [
        // Unit margin MAX - (-1) leaves i64; the total margin
        // 0 - (-1) fits, isolating the per-unit subtraction.
        ("ME-UNIT-OVF", i64::MAX, 0, -1, "margin_per_unit"),
        // Per-unit margin 0 - (-1) fits; the total margin
        // MAX - (-1) leaves i64.
        ("ME-TOTAL-OVF", 0, i64::MAX, -1, "total_margin_minor"),
    ] {
        let conn = fresh();
        seed_product(&conn, sku, 500, 0);
        let sale_id = complete_sale(&conn, sku, 1, 500);
        conn.execute(
            "UPDATE sale_lines SET unit_minor = ?1, line_minor = ?2, \
             cost_minor = ?3 WHERE sale_id = ?4",
            params![unit_minor, line_minor, cost_minor, sale_id],
        )
        .unwrap();

        let err = query_menu_engineering(&conn, "2000-01-01", "2099-12-31")
            .expect_err("a margin past i64 must refuse, not wrap or read as REAL");
        assert!(
            matches!(err, CoreError::Validation { field: got, .. } if got == field),
            "expected {field} validation refusal for {sku}, got {err:?}"
        );
    }
}

/// Twin of the margin padded-product-SKU case: a legacy sale line (no
/// product/cost snapshot) whose product row carries the padded stored
/// SKU must resolve that product in BOTH aggregates. Trimming only the
/// line/refund side missed the product, so the sales row booked cost 0
/// under the bare SKU identity and the refund — resolving the same
/// way — could not net against a product-identified row either.
#[test]
fn menu_engineering_resolves_product_with_padded_stored_sku_and_nets_refund() {
    let conn = fresh();
    let product_id = seed_product(&conn, "MENU-PAD", 1000, 300);
    let sale_id = complete_sale(&conn, "MENU-PAD", 2, 1000);
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    seed_refund(
        &conn,
        "rf-menu-pad",
        &sale_id,
        &line_id,
        "MENU-PAD",
        1,
        1000,
    );
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        rusqlite::params![sale_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET sku = ?1 WHERE id = ?2",
        rusqlite::params!["\tMENU-PAD\n", product_id],
    )
    .unwrap();

    let result = query_menu_engineering(&conn, "2000-01-01", "2099-12-31").unwrap();
    assert_eq!(result.rows.len(), 1);
    let row = &result.rows[0];
    assert_eq!(row.product_id, product_id, "the padded product's identity");
    assert_eq!(row.sku, "MENU-PAD");
    assert_eq!(row.unit_cost_minor, 300, "not cost 0");
    assert_eq!(row.total_volume, 1, "2 sold minus 1 refunded");
    assert_eq!(row.total_revenue_minor, 1000);
    assert_eq!(row.total_margin_minor, 700);
}
