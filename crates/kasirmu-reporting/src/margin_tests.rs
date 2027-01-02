use super::*;
use kasirmu_core::migrations;
use kasirmu_core::{Cart, CartLine, Currency, Money, Sale, SaleStatus, Sku};
use rusqlite::{Connection, params};

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn seed_product(conn: &Connection, sku: &str, price_minor: i64, cost_minor: i64) {
    let store = kasirmu_core::db::Store::new(conn);
    store
        .create_product(
            sku,
            sku,
            Money {
                minor_units: price_minor,
                currency: usd(),
            },
            None,
            None,
            100,
            None,
        )
        .unwrap();
    conn.execute(
        "UPDATE products SET cost_minor = ?1 WHERE sku = ?2",
        params![cost_minor, sku],
    )
    .unwrap();
}

fn complete_sale(conn: &Connection, lines: &[(&str, i64, i64)]) -> String {
    let store = kasirmu_core::db::Store::new(conn);
    let mut cart = Cart::new(usd());
    for (sku, qty, unit_minor) in lines {
        cart.add_line(CartLine::new(
            Sku::new(*sku),
            *qty,
            Money {
                minor_units: *unit_minor,
                currency: usd(),
            },
        ))
        .unwrap();
    }
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at = now.clone();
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

// ── margin_percent ────────────────────────────────────────────

#[test]
fn margin_percent_positive() {
    assert!((margin_percent(1700, 2500) - 68.0).abs() < 1e-9);
}

#[test]
fn margin_percent_negative_for_loss_leader() {
    assert!((margin_percent(-900, 1500) - (-60.0)).abs() < 1e-9);
}

#[test]
fn margin_percent_zero_total_is_zero() {
    assert_eq!(margin_percent(0, 0), 0.0);
    // Even a negative margin on a zero-total line (fully discounted)
    // reports 0% — no division by zero, no ±∞.
    assert_eq!(margin_percent(-5, 0), 0.0);
}

#[test]
fn margin_percent_negative_total_is_zero_not_sign_flipped() {
    // A line whose stored total is negative (price override / discount
    // past zero; `sale_lines.line_minor` carries no CHECK) with a
    // positive cost has a margin more negative than the total.
    // Dividing the two negatives reported +150% for a loss line, and
    // the sales-history screen colours only negative percents as
    // losses, so the line read as profitable. The revenue/shift
    // twins guard with `> 0`; a non-positive total has no meaningful
    // margin percentage and reports 0, like the zero-total case.
    assert_eq!(margin_percent(-1500, -1000), 0.0);
    assert_eq!(margin_percent(500, -1000), 0.0);
}

#[test]
fn margin_percent_sign_and_finiteness_invariant_over_grid() {
    // Property sweep (deterministic grid, incl. i64 extremes): the
    // percent is always finite, a non-positive total reports exactly
    // 0, and a negative margin never reports a positive percent.
    let margins = [i64::MIN, -1500, -1, 0, 1, 1700, i64::MAX];
    let totals = [i64::MIN, -1000, -1, 0, 1, 2500, i64::MAX];
    for margin in margins {
        for total in totals {
            let pct = margin_percent(margin, total);
            assert!(pct.is_finite(), "margin={margin} total={total} pct={pct}");
            if total <= 0 {
                assert_eq!(pct, 0.0, "margin={margin} total={total}");
            }
            if margin < 0 {
                assert!(pct <= 0.0, "margin={margin} total={total} pct={pct}");
            }
            if margin > 0 && total > 0 {
                assert!(pct > 0.0, "margin={margin} total={total} pct={pct}");
            }
        }
    }
}

// ── query_sale_lines_with_margin ──────────────────────────────

#[test]
fn margin_query_empty_sale() {
    let conn = fresh();
    let rows = query_sale_lines_with_margin(&conn, "no-such-sale").unwrap();
    assert!(rows.is_empty());
}

#[test]
fn margin_query_enriches_lines_with_cost() {
    let conn = fresh();
    seed_product(&conn, "STEAK", 2500, 800);
    seed_product(&conn, "SODA", 300, 100);
    let sale_id = complete_sale(&conn, &[("STEAK", 2, 2500), ("SODA", 3, 300)]);

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 2);

    let steak = &rows[0];
    assert_eq!(steak.sku, "STEAK");
    assert_eq!(steak.name, "STEAK");
    assert_eq!(steak.qty, 2);
    assert_eq!(steak.unit_price_minor, 2500);
    assert_eq!(steak.line_total_minor, 5000);
    assert_eq!(steak.unit_cost_minor, 800);
    assert_eq!(steak.margin_minor, 3400);
    assert!((steak.margin_percent - 68.0).abs() < 1e-9);

    let soda = &rows[1];
    assert_eq!(soda.line_total_minor, 900);
    assert_eq!(soda.margin_minor, 600);
    assert!((soda.margin_percent - 66.6666666667).abs() < 1e-6);
}

#[test]
fn margin_query_negative_when_cost_above_price() {
    let conn = fresh();
    seed_product(&conn, "LOSS", 500, 800);
    let sale_id = complete_sale(&conn, &[("LOSS", 3, 500)]);

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows[0].margin_minor, -900);
    assert!((rows[0].margin_percent - (-60.0)).abs() < 1e-9);
}

#[test]
fn margin_snapshot_is_frozen_after_cost_edit() {
    // Core HPP invariant: the per-line snapshot (written at checkout)
    // must survive a later cost edit — historical margins never change.
    let conn = fresh();
    seed_product(&conn, "STEAK", 2500, 800);
    let sale_id = complete_sale(&conn, &[("STEAK", 2, 2500)]);
    conn.execute(
        "UPDATE products SET cost_minor = 1500 WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(
        rows[0].unit_cost_minor, 800,
        "snapshot must not follow the edited HPP"
    );
    assert_eq!(rows[0].margin_minor, (2500 - 800) * 2);
}

#[test]
fn margin_falls_back_to_current_cost_when_snapshot_missing() {
    // Legacy / unset-cost sales have no snapshot: the report follows the
    // product's current cost (the documented fallback).
    let conn = fresh();
    seed_product(&conn, "NEW", 500, 0); // cost unset at sale time
    let sale_id = complete_sale(&conn, &[("NEW", 1, 500)]);
    conn.execute("UPDATE products SET cost_minor = 300 WHERE sku = 'NEW'", [])
        .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(
        rows[0].unit_cost_minor, 300,
        "unset-snapshot rows follow the current product cost"
    );
    assert_eq!(rows[0].margin_minor, 200);
}

#[test]
fn margin_query_zero_cost_falls_back() {
    let conn = fresh();
    // Product with no cost set: cost_minor stays NULL → 0.
    seed_product(&conn, "FREE", 500, 0);
    let sale_id = complete_sale(&conn, &[("FREE", 1, 500)]);

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows[0].unit_cost_minor, 0);
    assert_eq!(rows[0].margin_minor, 500);
    assert_eq!(rows[0].margin_percent, 100.0);
}

// ── Serde ─────────────────────────────────────────────────────

#[test]
fn margin_name_keeps_snapshot_after_rename() {
    // Same REP-05 contract the other reports already honour: the display
    // name is the one the product carried at sale time, not the current
    // products row. Before the fix the query joined products only.
    let conn = fresh();
    seed_product(&conn, "RN-M", 500, 200);
    conn.execute(
        "UPDATE products SET name = 'Caffe Latte' WHERE sku = 'RN-M'",
        [],
    )
    .unwrap();
    let sale_id = complete_sale(&conn, &[("RN-M", 1, 500)]);
    conn.execute(
        "UPDATE products SET name = 'Caffe Mocha' WHERE sku = 'RN-M'",
        [],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(
        rows[0].name, "Caffe Latte",
        "the margin report must keep the name the product had at sale time"
    );
    // The money half is already snapshot-based and must stay that way.
    assert_eq!(rows[0].unit_cost_minor, 200);
    assert_eq!(rows[0].margin_minor, 300);
}
#[test]
fn sale_line_margin_serde_roundtrip() {
    let row = SaleLineMargin {
        sale_line_id: "sl-1".into(),
        sku: "COFFEE".into(),
        name: "Coffee".into(),
        qty: 2,
        unit_price_minor: 350,
        line_total_minor: 700,
        unit_cost_minor: 100,
        margin_minor: 500,
        currency: "USD".into(),
        margin_percent: 71.42857,
    };
    let json = serde_json::to_string(&row).unwrap();
    let back: SaleLineMargin = serde_json::from_str(&json).unwrap();
    assert_eq!(back.sku, "COFFEE");
    assert_eq!(back.margin_minor, 500);
    assert_eq!(back.currency, "USD");
    assert!((back.margin_percent - 71.42857).abs() < 1e-9);
}

/// `MARGIN-PRICED-AT-LIST-01`: `unit_minor` is the LIST price; a manager-approved
/// override writes the OVERRIDDEN total into `line_minor`
/// (`foundation/src/cart.rs:154-166`, persisted by `db/sales.rs:309-310`). Margin
/// priced from `unit_minor` therefore shows the profit the shop never made, and
/// `margin_percent` divides that inflated margin by the REDUCED line total — a
/// 20% discount reads as a margin ABOVE 100% of revenue.
#[test]
fn margin_query_prices_an_overridden_line_at_what_was_charged() {
    let conn = fresh();
    seed_product(&conn, "MUG", 1000, 300);
    let sale_id = complete_sale(&conn, &[("MUG", 1, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET line_minor = 800 WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows[0].line_total_minor, 800);
    assert_eq!(
        rows[0].margin_minor, 500,
        "margin is what was charged (800) minus cost (300)"
    );
    assert!(
        rows[0].margin_percent <= 100.0,
        "a discounted line cannot earn more than its revenue, got {}",
        rows[0].margin_percent
    );
}

/// `REPORT-PRODUCT-JOIN-CROSSES-TENANTS-01` (leadger arm): two tenants sharing a
/// SKU made the sku-only join return one row per tenant, duplicating a single
/// sale line.
#[test]
fn margin_query_does_not_duplicate_a_line_whose_sku_exists_in_two_tenants() {
    let conn = fresh();
    seed_product(&conn, "DUP-M", 1000, 300);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('t2-dupm', 'DUP-M', 'other tenant', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();
    let sale_id = complete_sale(&conn, &[("DUP-M", 1, 1000)]);

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1, "one sale line, one row");
    assert_eq!(rows[0].margin_minor, 700);
}

/// MARGIN-HISTORY-PINNED: the module doc promises that editing a product's cost
/// later never restates historical margins. The snapshot written at checkout
/// (`db/sales.rs:263-272`) is what makes that true; this pins it so a future
/// "simplify the COALESCE" edit cannot quietly re-price old sales.
#[test]
fn editing_a_product_cost_does_not_restate_a_sold_line() {
    let conn = fresh();
    seed_product(&conn, "PIN-M", 1000, 300);
    let sale_id = complete_sale(&conn, &[("PIN-M", 1, 1000)]);
    conn.execute(
        "UPDATE products SET cost_minor = 900 WHERE sku = 'PIN-M'",
        [],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows[0].unit_cost_minor, 300, "the sale-time cost is kept");
    assert_eq!(rows[0].margin_minor, 700);
}

/// The same promise for a DELETED product: the snapshot survives the row, so the
/// left join finding nothing must not turn the margin into a 100% profit.
#[test]
fn deleting_a_product_does_not_erase_a_sold_lines_margin() {
    let conn = fresh();
    seed_product(&conn, "DEL-M", 1000, 300);
    let sale_id = complete_sale(&conn, &[("DEL-M", 1, 1000)]);
    conn.execute("DELETE FROM products WHERE sku = 'DEL-M'", [])
        .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].unit_cost_minor, 300);
    assert_eq!(rows[0].margin_minor, 700);
}

/// Mutation pin: the sale filter must isolate one sale from another, and
/// the row identity fields must come from their own columns (a name that
/// differs from the SKU, and the persisted sale-line id).
#[test]
fn margin_query_isolates_one_sale_and_reports_line_identity() {
    let conn = fresh();
    seed_product(&conn, "ISO-A", 1000, 300);
    conn.execute(
        "UPDATE products SET name = 'Alpha Widget' WHERE sku = 'ISO-A'",
        [],
    )
    .unwrap();
    seed_product(&conn, "ISO-B", 2000, 500);
    let first = complete_sale(&conn, &[("ISO-A", 1, 1000)]);
    let _second = complete_sale(&conn, &[("ISO-B", 1, 2000)]);

    let rows = query_sale_lines_with_margin(&conn, &first).unwrap();
    assert_eq!(rows.len(), 1, "only the requested sale's lines");
    assert_eq!(rows[0].sku, "ISO-A");
    assert_eq!(rows[0].name, "Alpha Widget");
    let persisted_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1",
            params![first],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows[0].sale_line_id, persisted_id);
}

/// Mutation pin: rows follow `line_position`, not insertion order.
#[test]
fn margin_query_orders_by_line_position_not_insertion() {
    let conn = fresh();
    seed_product(&conn, "ORD-A", 1000, 300);
    seed_product(&conn, "ORD-B", 2000, 500);
    let sale_id = complete_sale(&conn, &[("ORD-A", 1, 1000), ("ORD-B", 1, 2000)]);
    conn.execute(
        "UPDATE sale_lines SET line_position = CASE sku \
         WHEN 'ORD-A' THEN 20 WHEN 'ORD-B' THEN 10 END \
         WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    let skus: Vec<&str> = rows.iter().map(|row| row.sku.as_str()).collect();
    assert_eq!(skus, ["ORD-B", "ORD-A"]);
}

/// Mutation pin: a legacy line with no name/cost snapshot and no product
/// row falls back to the SKU for its name and 0 for its cost, so the
/// margin is the whole line total rather than NULL/error.
#[test]
fn margin_query_legacy_line_without_product_falls_back_to_sku_and_zero_cost() {
    let conn = fresh();
    seed_product(&conn, "LEG-M", 1000, 300);
    let sale_id = complete_sale(&conn, &[("LEG-M", 2, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute("DELETE FROM products WHERE sku = 'LEG-M'", [])
        .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "LEG-M");
    assert_eq!(rows[0].unit_cost_minor, 0);
    assert_eq!(rows[0].margin_minor, 2000);
    assert_eq!(rows[0].margin_percent, 100.0);
}

/// Mutation pin: a legacy line (no product_id) whose SKU now exists in
/// two tenants resolves to exactly one product — the first by id — so
/// the line is neither duplicated nor priced from the other tenant.
#[test]
fn margin_query_legacy_line_with_duplicate_sku_picks_first_product_once() {
    let conn = fresh();
    seed_product(&conn, "LEG-DUP", 1000, 300);
    let sale_id = complete_sale(&conn, &[("LEG-DUP", 1, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute("DELETE FROM products WHERE sku = 'LEG-DUP'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('a-tenant', 'LEG-DUP', 'Alpha', 1000, 'USD', 't1', 300), \
                ('z-tenant', 'LEG-DUP', 'Zeta', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1, "one sale line, one row");
    assert_eq!(rows[0].name, "Alpha");
    assert_eq!(rows[0].unit_cost_minor, 300);
    assert_eq!(rows[0].margin_minor, 700);
}

/// Margin money is denominated by the line's stored currency, but the
/// row carried no code at all, so consumers formatted `margin_minor`
/// with the sale total's currency and a stored garbage code projected
/// as unlabelled money beside a plausible margin. Twin of the CRM
/// stored-garbage-currency refusal and the menu-engineering/EOD rows,
/// which both carry their normalised code: refuse by field name.
#[test]
fn margin_query_refuses_stored_garbage_line_currency() {
    for garbage in ["", "US1", "USDD"] {
        let conn = fresh();
        seed_product(&conn, "CUR-G", 1000, 300);
        let sale_id = complete_sale(&conn, &[("CUR-G", 1, 1000)]);
        conn.execute(
            "UPDATE sale_lines SET currency = ?1 WHERE sale_id = ?2",
            params![garbage, sale_id],
        )
        .unwrap();

        let err = query_sale_lines_with_margin(&conn, &sale_id)
            .expect_err("garbage line currency must not project margin money");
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

/// A stored spelling variant is the same currency, not a second one:
/// the row carries the normalised code menu-engineering/EOD rows
/// carry, so consumers label the margin with the line's own money.
#[test]
fn margin_query_carries_normalised_line_currency() {
    let conn = fresh();
    seed_product(&conn, "CUR-N", 1000, 300);
    let sale_id = complete_sale(&conn, &[("CUR-N", 1, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET currency = ' usd ' WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].currency, "USD");
    assert_eq!(rows[0].margin_minor, 700);
}

/// Twin parity with the core reports (round 159): a legacy line with no
/// snapshots must resolve its product from the SALE's tenant first. Picking
/// the first product by id across tenants booked another tenant's cost
/// (and name) into this sale's margin.
#[test]
fn margin_query_legacy_line_prefers_the_sales_own_tenant_product() {
    let conn = fresh();
    seed_product(&conn, "LEG-TEN", 1000, 300);
    let sale_id = complete_sale(&conn, &[("LEG-TEN", 1, 1000)]);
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
    conn.execute("DELETE FROM products WHERE sku = 'LEG-TEN'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('a-tenant', 'LEG-TEN', 'Alpha', 1000, 'USD', 't1', 300), \
                ('z-tenant', 'LEG-TEN', 'Zeta', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();

    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1, "one sale line, one row");
    assert_eq!(
        rows[0].name, "Zeta",
        "the sale tenant's product names the line"
    );
    assert_eq!(
        rows[0].unit_cost_minor, 900,
        "the sale tenant's cost, not t1's"
    );
    assert_eq!(rows[0].margin_minor, 100);
}

/// SKU identity is trimmed equality at the sale/refund doors (Rust
/// `trim()`), and menu engineering already resolves its legacy product
/// join on the trimmed SKU. The margin query joined on the raw stored
/// spelling, so a legacy line (no product_id/cost snapshot) stored as
/// ` LEG-PAD ` found no product and booked cost 0 — the whole line
/// total read as profit. Tab/newline padding is the same identity
/// (bare SQLite `TRIM(x)` strips spaces only), the tenant-scoped
/// subquery must still win over another tenant's same-SKU product,
/// and the unscoped fallback must still resolve when the sale's
/// tenant holds no such product.
#[test]
fn margin_query_legacy_line_resolves_product_under_padded_sku() {
    // Space-padded legacy line resolves its product's cost and name.
    let conn = fresh();
    seed_product(&conn, "LEG-PAD", 1000, 300);
    conn.execute(
        "UPDATE products SET name = 'Pad Tea' WHERE sku = 'LEG-PAD'",
        [],
    )
    .unwrap();
    let sale_id = complete_sale(&conn, &[("LEG-PAD", 2, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL, sku = ' LEG-PAD ' WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Pad Tea");
    assert_eq!(
        rows[0].unit_cost_minor, 300,
        "padded legacy SKU must not book cost 0"
    );
    assert_eq!(rows[0].margin_minor, 1400);

    // Tab/newline-padded legacy line, sale tenant t2: the tenant-scoped
    // resolution wins over t1's cheaper same-SKU product.
    let conn = fresh();
    seed_product(&conn, "LEG-PAD2", 1000, 300);
    let sale_id = complete_sale(&conn, &[("LEG-PAD2", 1, 1000)]);
    conn.execute(
        "UPDATE sales SET tenant_id = 't2' WHERE id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL, sku = ?1 WHERE sale_id = ?2",
        params!["\tLEG-PAD2\n", sale_id],
    )
    .unwrap();
    conn.execute("DELETE FROM products WHERE sku = 'LEG-PAD2'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('a-tenant', 'LEG-PAD2', 'Alpha', 1000, 'USD', 't1', 300), \
                ('z-tenant', 'LEG-PAD2', 'Zeta', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1, "one sale line, one row");
    assert_eq!(rows[0].name, "Zeta", "the sale tenant's product");
    assert_eq!(rows[0].unit_cost_minor, 900);
    assert_eq!(rows[0].margin_minor, 100);

    // Padded legacy line whose sale tenant holds no such product: the
    // unscoped fallback still resolves the one product that exists.
    let conn = fresh();
    seed_product(&conn, "LEG-PAD3", 1000, 300);
    let sale_id = complete_sale(&conn, &[("LEG-PAD3", 1, 1000)]);
    conn.execute(
        "UPDATE sales SET tenant_id = 'no-such-tenant' WHERE id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL, sku = ?1 WHERE sale_id = ?2",
        params!["\r\nLEG-PAD3\t", sale_id],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].unit_cost_minor, 300,
        "fallback resolution must trim too"
    );
    assert_eq!(rows[0].margin_minor, 700);
}

/// The margin was computed in SQL (`line_minor - cost * qty`), where
/// SQLite turns an overflowing integer product into a REAL: a line
/// total of `i64::MAX` against cost `2^62` x qty 2 has exact margin
/// -1, but the SQL form rounds both sides to `2^63` as a REAL and
/// reading it back fails as a database error. Compute exactly
/// with a wider intermediate and refuse by field name only when the margin itself leaves i64,
/// the menu-engineering overflow classification.
#[test]
fn margin_query_computes_exact_margin_past_sql_integer_overflow() {
    let conn = fresh();
    seed_product(&conn, "BIG-MARGIN", 1000, 300);
    let sale_id = complete_sale(&conn, &[("BIG-MARGIN", 1, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET qty = 2, line_minor = ?1, cost_minor = ?2 \
         WHERE sale_id = ?3",
        params![i64::MAX, 1_i64 << 62, sale_id],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].margin_minor, -1,
        "exact margin, not the SQL REAL rounding"
    );

    // A margin that truly leaves i64 refuses as Validation naming
    // the field, not as a database error from reading a REAL.
    let conn = fresh();
    seed_product(&conn, "BIG-MARGIN2", 1000, 300);
    let sale_id = complete_sale(&conn, &[("BIG-MARGIN2", 1, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET qty = 2, line_minor = ?1, cost_minor = ?2 \
         WHERE sale_id = ?3",
        params![i64::MIN, i64::MAX, sale_id],
    )
    .unwrap();
    let err = query_sale_lines_with_margin(&conn, &sale_id)
        .expect_err("a margin past i64 must refuse, not round");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "margin_minor",
                ..
            }
        ),
        "expected margin_minor validation refusal, got {err:?}"
    );
}

/// The trimmed-SKU identity cuts both ways: a legacy line whose stored
/// spelling is exact still names the product whose stored SKU carries
/// the padding (a restored/imported catalog row; the product doors trim
/// on write, so the padding arrives with the row, not through them).
/// Resolution trimmed only the line side, so the product was missed,
/// cost booked 0, and the whole line total read as profit. Tenant scope
/// still outranks spelling exactness, an exact-spelling product still
/// wins over a padded twin in the same tenant, and the unscoped
/// fallback still resolves a padded product in another tenant.
#[test]
fn margin_query_legacy_line_resolves_product_with_padded_stored_sku() {
    // Padded stored product SKU resolves cost and name.
    let conn = fresh();
    seed_product(&conn, "PROD-PAD", 1000, 300);
    conn.execute(
        "UPDATE products SET name = 'Pad Tea', sku = ?1 WHERE sku = 'PROD-PAD'",
        params!["\tPROD-PAD\n"],
    )
    .unwrap();
    let sale_id = complete_sale(&conn, &[("PROD-PAD", 2, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Pad Tea");
    assert_eq!(
        rows[0].unit_cost_minor, 300,
        "a padded stored product SKU must not book cost 0"
    );
    assert_eq!(rows[0].margin_minor, 1400);

    // The sale tenant's padded product wins over another tenant's
    // exact-spelling product: tenant scope outranks exactness.
    let conn = fresh();
    seed_product(&conn, "PROD-PAD2", 1000, 300);
    let sale_id = complete_sale(&conn, &[("PROD-PAD2", 1, 1000)]);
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
    conn.execute("DELETE FROM products WHERE sku = 'PROD-PAD2'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('a-exact', 'PROD-PAD2', 'Alpha', 1000, 'USD', 't1', 111), \
                ('z-padded', ' PROD-PAD2 ', 'Zeta', 1000, 'USD', 't2', 900)",
        [],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1, "one sale line, one row");
    assert_eq!(rows[0].name, "Zeta", "the sale tenant's product");
    assert_eq!(rows[0].unit_cost_minor, 900);
    assert_eq!(rows[0].margin_minor, 100);

    // Within one tenant an exact-spelling product wins over a padded
    // twin, even when the padded twin's id sorts first: trimming the
    // product side must not fuse two stored spellings into whichever
    // row happens to sort first.
    let conn = fresh();
    seed_product(&conn, "PROD-PAD3", 1000, 300);
    let sale_id = complete_sale(&conn, &[("PROD-PAD3", 1, 1000)]);
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute("DELETE FROM products WHERE sku = 'PROD-PAD3'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, cost_minor) \
         VALUES ('a-padded', ' PROD-PAD3 ', 'Padded', 1000, 'USD', 'default', 111), \
                ('z-exact', 'PROD-PAD3', 'Exact', 1000, 'USD', 'default', 900)",
        [],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1, "one sale line, one row");
    assert_eq!(rows[0].name, "Exact", "the exact-spelling product");
    assert_eq!(rows[0].unit_cost_minor, 900);

    // Sale tenant holds no such product: the unscoped fallback still
    // resolves a padded product in another tenant.
    let conn = fresh();
    seed_product(&conn, "PROD-PAD4", 1000, 300);
    let sale_id = complete_sale(&conn, &[("PROD-PAD4", 1, 1000)]);
    conn.execute(
        "UPDATE sales SET tenant_id = 'no-such-tenant' WHERE id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE sale_lines SET product_name = NULL, cost_minor = NULL, \
         product_id = NULL WHERE sale_id = ?1",
        params![sale_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET sku = ' PROD-PAD4 ' WHERE sku = 'PROD-PAD4'",
        [],
    )
    .unwrap();
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].unit_cost_minor, 300,
        "fallback resolution must trim the product side too"
    );
    assert_eq!(rows[0].margin_minor, 700);
}

/// The cost basis is judged at this read door too: every write
/// door refuses a negative product cost (COST-SIGN-01), and the
/// inventory read door refuses a stored negative cost because
/// revenue minus a negative cost reads as inflated profit. Neither
/// cost column carries a CHECK and this query reads `sale_lines`
/// and the legacy product row directly, so a row planted by a raw
/// import, restore, or sync replay bypassed those doors and
/// projected here: cost -300 on a 2 x 1000 line reported margin
/// 2600 (130% of revenue). Refuse by field name, snapshot and
/// legacy alike; cost 0 (unset HPP) stays legitimate.
#[test]
fn margin_query_refuses_stored_negative_cost_the_write_doors_refuse() {
    let cases: [(&str, &str, &str); 2] = [
        (
            "negative snapshot cost",
            "UPDATE sale_lines SET cost_minor = -300 WHERE sale_id = ?1",
            "cost_minor",
        ),
        (
            "negative legacy product cost",
            "UPDATE sale_lines SET cost_minor = NULL WHERE sale_id = ?1",
            "cost_minor",
        ),
    ];
    for (label, corrupt, expected_field) in cases {
        let conn = fresh();
        seed_product(&conn, "BASIS", 1000, 300);
        let sale_id = complete_sale(&conn, &[("BASIS", 2, 1000)]);
        if label == "negative legacy product cost" {
            conn.execute(
                "UPDATE products SET cost_minor = -300 WHERE sku = 'BASIS'",
                [],
            )
            .unwrap();
        }
        conn.execute(corrupt, params![sale_id]).unwrap();
        let err = query_sale_lines_with_margin(&conn, &sale_id)
            .expect_err("stored margin basis outside the write-door bounds must refuse");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == expected_field),
            "{label}: expected Validation on `{expected_field}`, got {err:?}"
        );
    }

    // Control: cost 0 (unset HPP) still resolves, margin
    // equal to the line total.
    let conn = fresh();
    seed_product(&conn, "BASIS-OK", 1000, 0);
    let sale_id = complete_sale(&conn, &[("BASIS-OK", 1, 1000)]);
    let rows = query_sale_lines_with_margin(&conn, &sale_id).unwrap();
    assert_eq!(rows[0].margin_minor, 1000);
    assert!((rows[0].margin_percent - 100.0).abs() < 1e-9);
}
