//! Integration pin for the refund netting of the product-sales report.
//!
//! The unit-level pin lives beside the SQL in `db/reports_tests.rs`
//! (`top_products_nets_refunded_units`); this copy exists so the behaviour is also
//! verified through the public `Store` surface, where a report consumer actually sits.

use kasirmu_core::{Cart, CartLine, Currency, Money, Refund, RefundLine, Sale, Sku, migrations};
use rusqlite::Connection;

fn setup() -> Connection {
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

/// A completed one-line sale, seeded straight through the store.
fn seed_completed_sale(conn: &Connection, sku: &str, qty: i64, unit_minor: i64) -> String {
    let store = kasirmu_core::Store::new(conn);
    store
        .create_product(sku, sku, price(unit_minor), None, None, 100, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit_minor)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();
    store
        .update_sale_status(&sale.id, kasirmu_core::SaleStatus::Active)
        .unwrap();
    store
        .update_sale_status(&sale.id, kasirmu_core::SaleStatus::Completed)
        .unwrap();
    sale.id
}

/// TOP-PRODUCTS-IGNORES-REFUNDS-01: a returned unit is neither sold nor revenue.
#[test]
fn top_products_nets_refunded_units() {
    let conn = setup();
    let sale_id = seed_completed_sale(&conn, "NAT", 3, 1000);

    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1 LIMIT 1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    let store = kasirmu_core::Store::new(&conn);
    let refund = Refund::new(
        &sale_id,
        price(1000),
        "one unit back",
        "",
        "staff-1",
        vec![RefundLine::new(
            &line_id,
            "NAT",
            1,
            price(1000),
            price(1000),
        )],
    );
    store.create_refund(&refund).unwrap();

    let rows = store
        .top_products("2000-01-01", "2099-12-31", 10, "revenue")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_qty, 2, "one of the three units was returned");
    assert_eq!(
        rows[0].total_minor, 2000,
        "the returned unit's 1000 is not revenue"
    );
}
