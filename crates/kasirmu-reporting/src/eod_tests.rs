//! Unit tests for the EOD sheet types and builder.
//!
//! Moved from `kasirmu_bridge::history_tests` with the builder (bridge
//! ceiling bank slice B, 2026-12-28); the bridge keeps only the wrapper
//! error-mapping pins. `temp_conn` mirrors the bridge harness fixture:
//! a fully migrated store DB with the provisioned baseline seeded.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::refund::Refund;
use kasirmu_core::{Currency, Money};

fn temp_conn() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn unique_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("{prefix}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

// ── PaymentBreakdown ────────────────────────────────────────────────

#[test]
fn payment_breakdown_debug() {
    let pb = PaymentBreakdown {
        method: "cash".into(),
        count: 15,
        total: 50000,
    };
    let d = format!("{pb:?}");
    assert!(d.contains("cash"));
    assert!(d.contains("15"));
}

#[test]
fn payment_breakdown_serialize() {
    let pb = PaymentBreakdown {
        method: "card".into(),
        count: 42,
        total: 120000,
    };
    let json = serde_json::to_value(&pb).unwrap();
    assert_eq!(json["method"], "card");
    assert_eq!(json["count"], 42);
    assert_eq!(json["total"], 120000);
}

// ── EodReport ───────────────────────────────────────────────────────

#[test]
fn eod_report_debug() {
    let report = EodReport {
        total_sales: 100,
        total_revenue: 500000,
        currency: "IDR".into(),
        payment_breakdown: vec![],
        void_count: 3,
        void_total: 15000,
        discount_count: 10,
        discount_total: 25000,
        hourly_breakdown: vec![],
        receivable_collections_count: 2,
        receivable_collections_total: 100000,
        receivable_breakdown: vec![],
        totals_by_currency: vec![],
        mixed_currency: false,
    };
    let d = format!("{report:?}");
    assert!(d.contains("100"));
    assert!(d.contains("IDR"));
}

#[test]
fn eod_report_serialize() {
    let report = EodReport {
        total_sales: 50,
        total_revenue: 250000,
        currency: "USD".into(),
        payment_breakdown: vec![PaymentBreakdown {
            method: "cash".into(),
            count: 30,
            total: 150000,
        }],
        void_count: 1,
        void_total: 5000,
        discount_count: 5,
        discount_total: 10000,
        hourly_breakdown: vec![],
        receivable_collections_count: 1,
        receivable_collections_total: 50000,
        receivable_breakdown: vec![PaymentBreakdown {
            method: "cash".into(),
            count: 1,
            total: 50000,
        }],
        totals_by_currency: vec![EodCurrencyTotal {
            currency: "USD".into(),
            sale_count: 50,
            total_minor: 250000,
            discount_count: 5,
            discount_total_minor: 10000,
            void_count: 0,
            void_total_minor: 0,
        }],
        mixed_currency: false,
    };
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["total_sales"], 50);
    assert_eq!(json["currency"], "USD");
    assert_eq!(json["receivable_collections_count"], 1);
    assert_eq!(json["receivable_collections_total"], 50000);
    assert_ne!(
        json["payment_breakdown"].as_array().unwrap(),
        &Vec::<serde_json::Value>::new()
    );
    assert_eq!(json["mixed_currency"].as_bool(), Some(false));
    assert_eq!(json["totals_by_currency"][0]["currency"], "USD");
}

// ── C5: the EOD sheet's header and body share one day definition ───

/// C5. `build_eod_report` used to derive the header from the store-local
/// daily summary (REP-03: `DATE(created_at, tz) = DATE(now, tz)`) while every
/// money sub-query underneath it used bare `date(created_at) = date('now')`
/// — the UTC day. On a fixture carrying a refund AND a void, the two halves
/// must now agree, and the void must stay out of revenue while remaining
/// reported.
#[test]
fn eod_report_reconciles_on_a_refund_and_void_fixture() {
    let conn = temp_conn();
    let store = Store::new(&conn);

    let sale = |total: i64, status: &str, method: &str, discount: i64| {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, discount_percent, created_at, updated_at)
             VALUES (?1, ?2, 'USD', 1, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![unique_id("eod"), total, status, method, discount],
        )
        .expect("seed sale");
    };

    // Revenue: one discounted cash sale (later partly refunded) and one card sale.
    sale(5_000, "completed", "cash", 10);
    sale(2_000, "completed", "card", 0);
    // Not revenue: a voided sale (it keeps its total_minor) and a pending one.
    sale(9_000, "voided", "cash", 0);
    sale(7_000, "pending", "cash", 0);

    // The refund itself goes through the real path, so this fixture is not a
    // hand-written status the product could never produce.
    let completed_cash_id: String = conn
        .query_row(
            "SELECT id FROM sales WHERE status = 'completed' AND payment_method = 'cash'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    store
        .create_refund(&Refund::new(
            &completed_cash_id,
            Money {
                minor_units: 1_000,
                currency: usd(),
            },
            "C5 fixture",
            "",
            "user-1",
            vec![],
        ))
        .expect("a refund against a completed sale must succeed");

    let report = build_eod_report(&conn).expect("EOD report");

    // Header: completed sales only — not the void, not the pending row.
    assert_eq!(
        report.total_sales, 2,
        "header counts the two completed sales"
    );
    assert_eq!(
        report.total_revenue, 7_000,
        "a voided sale must not change total_revenue"
    );

    // Body: the payment breakdown sums to exactly the header. This is the
    // reconciliation that failed while the two halves used different days.
    let paid: i64 = report.payment_breakdown.iter().map(|p| p.total).sum();
    assert_eq!(
        paid, report.total_revenue,
        "header and payment breakdown must agree on one sheet"
    );
    let paid_count: i64 = report.payment_breakdown.iter().map(|p| p.count).sum();
    assert_eq!(paid_count, report.total_sales);

    // The void is excluded from revenue but still on the sheet, exactly once.
    assert_eq!(report.void_count, 1);
    assert_eq!(report.void_total, 9_000);
    assert!(
        report.void_total > 0 && !report.payment_breakdown.iter().any(|p| p.total == 9_000),
        "the void's money must appear as a void, never inside the breakdown"
    );

    // Discount is a slice of revenue, not a fourth number.
    assert_eq!(report.discount_count, 1);
    assert!(
        report.discount_total > 0 && report.discount_total <= report.total_revenue,
        "discount {} must sit inside revenue {}",
        report.discount_total,
        report.total_revenue
    );
}

/// EOD-MIXED-CURRENCY-SUM-01. A business day can hold sales in more than one
/// currency (the hourly export grew a currency column precisely because it can),
/// and `build_eod_report` used to add every completed sale's `total_minor`
/// together and label the sum with whichever currency came first — a number
/// true in no currency (measured: USD 5 000 + IDR 500 000 reported as
/// `currency: "USD", total_revenue: 505 000`). The headline figures must
/// describe ONE currency, with every currency's own slice exposed beside them.
#[test]
fn eod_report_does_not_sum_across_currencies() {
    let conn = temp_conn();

    let sale = |currency: &str, total: i64, method: &str| {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, 'completed', ?4, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![unique_id("eod"), total, currency, method],
        )
        .expect("seed sale");
    };
    let void = |currency: &str, total: i64| {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, 'voided', 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![unique_id("eod"), total, currency],
        )
        .expect("seed voided sale");
    };
    // 5 000 minor in USD is $50.00; 500 000 minor in IDR is Rp 500 000.
    sale("USD", 5_000, "cash");
    sale("IDR", 500_000, "cash");
    // Voids are money on the sheet too, and they get the same treatment.
    void("USD", 7_000);
    void("IDR", 900_000);

    let report = build_eod_report(&conn).expect("EOD report");

    assert!(
        report.mixed_currency,
        "a two-currency day must announce itself"
    );
    let mut codes: Vec<&str> = report
        .totals_by_currency
        .iter()
        .map(|t| t.currency.as_str())
        .collect();
    codes.sort_unstable();
    assert_eq!(codes, vec!["IDR", "USD"], "both slices are exposed");

    // The headline is the currency that carries the day's money, and its total
    // is that currency's alone — never 505 000 of nothing.
    assert_eq!(report.currency, "IDR");
    assert_eq!(
        report.total_revenue, 500_000,
        "the IDR slice, not USD + IDR minor units"
    );
    assert_eq!(report.total_sales, 1, "one IDR sale, not both");
    let paid: i64 = report.payment_breakdown.iter().map(|p| p.total).sum();
    assert_eq!(
        paid, report.total_revenue,
        "breakdown agrees with the headline"
    );
    assert!(
        report.payment_breakdown.iter().all(|p| p.total != 5_000),
        "the USD slice must not leak into the IDR breakdown"
    );

    // And the USD money is still on the sheet, in its own slice.
    let usd = report
        .totals_by_currency
        .iter()
        .find(|t| t.currency == "USD")
        .expect("USD slice");
    assert_eq!((usd.sale_count, usd.total_minor), (1, 5_000));

    // Voids follow the same rule: the sheet's void line is the IDR void alone,
    // and each slice carries its own.
    assert_eq!(report.void_count, 1, "one IDR void");
    assert_eq!(report.void_total, 900_000, "the IDR void, not 907 000");
    assert_eq!(usd.void_count, 1);
    assert_eq!(usd.void_total_minor, 7_000);
}

/// A day that only settled piutang (no sales) must still show its collections:
/// the headline falls back to the collections' own currency rather than a
/// hardcoded one that would then filter them out.
#[test]
fn eod_report_shows_collections_on_a_sales_free_day() {
    let conn = temp_conn();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES ('c1', 'A', '{now}', '{now}');
         INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('r1', 'default', 'c1', 'pos', 'INV', 60000, 60000, 'IDR', 'paid', '', '{now}', '{now}');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, note)
         VALUES ('p1', 'default', 'r1', 60000, 'IDR', 'cash', '{now}', 'settled');"
    ))
    .unwrap();

    let report = build_eod_report(&conn).expect("EOD report");
    assert_eq!(report.total_sales, 0);
    assert_eq!(report.total_revenue, 0);
    assert_eq!(
        report.currency, "IDR",
        "the collections keep the sheet honest"
    );
    assert_eq!(report.receivable_collections_count, 1);
    assert_eq!(report.receivable_collections_total, 60000);
    assert!(!report.mixed_currency);
}

/// The same mixed-currency rule for piutang collections: the sheet's
/// receivable block is denominated in the headline currency, so a USD
/// collection must not be added to an IDR one.
#[test]
fn eod_report_receivable_collections_stay_in_the_headline_currency() {
    let conn = temp_conn();
    let store = Store::new(&conn);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // An IDR sale carries the day, so IDR is the headline.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
         VALUES ('s-idr', 500000, 'IDR', 1, 'completed', 'cash', ?1, ?1)",
        rusqlite::params![now],
    )
    .unwrap();
    store.export_eod_breakdown().expect("breakdown query");
    conn.execute_batch(&format!(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES ('c1', 'A', '{now}', '{now}');
         INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('r1', 'default', 'c1', 'pos', 'INV', 100000, 100000, 'IDR', 'paid', '', '{now}', '{now}');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, note)
         VALUES ('p1', 'default', 'r1', 60000, 'IDR', 'cash', '{now}', 'idr'),
                ('p2', 'default', 'r1', 999, 'USD', 'cash', '{now}', 'usd');"
    ))
    .unwrap();

    let report = build_eod_report(&conn).expect("EOD report");
    assert_eq!(report.currency, "IDR");
    assert_eq!(
        report.receivable_collections_total, 60000,
        "an IDR collection block must not absorb USD minor units"
    );
    assert_eq!(report.receivable_collections_count, 1);
    let paid: i64 = report.receivable_breakdown.iter().map(|p| p.total).sum();
    assert_eq!(paid, report.receivable_collections_total);
}

#[test]
fn eod_report_includes_receivable_collections() {
    let conn = temp_conn();

    // Seed a completed cash sale
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
         VALUES ('sale-1', 10000, 'USD', 1, 'completed', 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        [],
    )
    .expect("seed sale");

    // Seed customer, receivable, and receivable payment collected today
    let rec_id = unique_id("eod");
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('cust-1', 'Alice', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        [],
    )
    .expect("seed customer");

    conn.execute(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES (?1, 'default', 'cust-1', 'pos', 'INV-001', 5000, 5000, 'USD', 'paid', '', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        rusqlite::params![rec_id],
    )
    .expect("seed receivable");

    conn.execute(
        "INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, note)
         VALUES ('pay-rec-1', 'default', ?1, 5000, 'USD', 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), 'Kasbon settlement')",
        rusqlite::params![rec_id],
    )
    .expect("seed receivable payment");

    let report = build_eod_report(&conn).expect("EOD report");
    assert_eq!(report.total_sales, 1);
    assert_eq!(report.total_revenue, 10000);
    assert_eq!(report.receivable_collections_count, 1);
    assert_eq!(report.receivable_collections_total, 5000);
    assert_eq!(report.receivable_breakdown.len(), 1);
    assert_eq!(report.receivable_breakdown[0].method, "cash");
    assert_eq!(report.receivable_breakdown[0].total, 5000);
}

#[test]
fn money_bounds_eod_report_overflow_refused_not_wrapped() {
    // Two payment methods each totalling i64::MAX in one currency: folding
    // them into the currency slice must refuse, not wrap total_revenue.
    let conn = temp_conn();
    for method in ["cash", "card"] {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, 'USD', 1, 'completed', ?3, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![unique_id("eod"), i64::MAX, method],
        )
        .expect("seed sale");
    }
    assert!(build_eod_report(&conn).is_err());
}

fn seed_eod_sale(
    conn: &rusqlite::Connection,
    id: &str,
    currency: &str,
    total: i64,
    status: &str,
    method: &str,
    discount: i64,
) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, discount_percent, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        rusqlite::params![id, total, currency, status, method, discount],
    )
    .unwrap();
}

/// A completed sale at a fixed UTC hour
/// today, so the hourly SQL sums stay in separate buckets and only
/// the bridge fold can overflow. Callers pin the store timezone to
/// UTC first so the business day is the UTC day at any wall time.
fn seed_eod_sale_at_hour(
    conn: &rusqlite::Connection,
    id: &str,
    currency: &str,
    total: i64,
    method: &str,
    discount: i64,
    hour: u32,
) {
    let created_at = format!(
        "{}T{hour:02}:00:00.000Z",
        chrono::Utc::now().format("%Y-%m-%d")
    );
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, discount_percent, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1, 'completed', ?4, ?5, ?6, ?6)",
        rusqlite::params![id, total, currency, method, discount, created_at],
    )
    .unwrap();
}

fn seed_collection(
    conn: &rusqlite::Connection,
    id: &str,
    currency: &str,
    amount: i64,
    method: &str,
) {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT OR IGNORE INTO customers (id, name, created_at, updated_at) VALUES ('c-{id}', 'A', '{now}', '{now}');
         INSERT OR IGNORE INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('r-{id}', 'default', 'c-{id}', 'pos', 'INV-{id}', {amount}, {amount}, '{currency}', 'paid', '', '{now}', '{now}');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, note)
         VALUES ('p-{id}', 'default', 'r-{id}', {amount}, '{currency}', '{method}', '{now}', 'settled');"
    ))
    .unwrap();
}

#[test]
fn eod_void_only_empty_tie_and_collection_headline() {
    // Empty day: the USD fallback headline with every figure zero.
    let conn = temp_conn();
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
    assert_eq!((report.total_sales, report.total_revenue), (0, 0));
    assert_eq!((report.void_count, report.void_total), (0, 0));
    assert!(report.totals_by_currency.is_empty());
    assert!(report.payment_breakdown.is_empty());
    assert!(!report.mixed_currency);

    // Void-only day: the voided currency still gets its slice and
    // the headline void line, with no revenue invented.
    let conn = temp_conn();
    seed_eod_sale(&conn, "void-1", "USD", 7_000, "voided", "cash", 0);
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
    assert_eq!((report.total_sales, report.total_revenue), (0, 0));
    assert_eq!((report.void_count, report.void_total), (1, 7_000));
    assert_eq!(report.totals_by_currency.len(), 1);
    let slice = &report.totals_by_currency[0];
    assert_eq!(
        (
            slice.sale_count,
            slice.total_minor,
            slice.void_count,
            slice.void_total_minor
        ),
        (0, 0, 1, 7_000),
        "a void-only currency keeps its slice with zero takings"
    );
    assert!(!report.mixed_currency);

    // Void-only PLUS a piutang collection in another currency: the
    // collection is the day's money, so it headlines and stays on
    // the sheet; the void keeps its own slice. Before the fix the
    // void's currency headlined and the collection was filtered
    // off the sheet entirely.
    let conn = temp_conn();
    seed_eod_sale(&conn, "void-1", "USD", 7_000, "voided", "cash", 0);
    seed_collection(&conn, "coll-1", "IDR", 60_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(
        report.currency, "IDR",
        "the collection carries the day's money"
    );
    assert_eq!(report.receivable_collections_count, 1);
    assert_eq!(report.receivable_collections_total, 60_000);
    assert_eq!((report.total_sales, report.total_revenue), (0, 0));
    assert_eq!(
        (report.void_count, report.void_total),
        (0, 0),
        "the headline void line is the headline currency's; the USD void is in its slice"
    );
    let usd = report
        .totals_by_currency
        .iter()
        .find(|t| t.currency == "USD")
        .expect("the void slice stays on the sheet");
    assert_eq!((usd.void_count, usd.void_total_minor), (1, 7_000));
    assert!(report.mixed_currency, "the sheet spans two currencies");

    // Equal takings in two currencies: the currency code breaks
    // the tie deterministically, largest-first ordering intact.
    let conn = temp_conn();
    seed_eod_sale(&conn, "tie-usd", "USD", 5_000, "completed", "cash", 0);
    seed_eod_sale(&conn, "tie-idr", "IDR", 5_000, "completed", "cash", 0);
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "IDR", "the code breaks the tie");
    assert_eq!(
        report.total_revenue, 5_000,
        "one currency's takings, never the sum"
    );
    assert!(report.mixed_currency);
    assert_eq!(
        report
            .totals_by_currency
            .iter()
            .map(|t| t.currency.as_str())
            .collect::<Vec<_>>(),
        vec!["IDR", "USD"],
        "slices are ordered largest first, code breaking ties"
    );
}

#[test]
fn eod_faults_and_fold_overflows_refuse() {
    // Breakdown fault: a renamed payment-method column faults the
    // sheet rather than printing a header over a missing body.
    let conn = temp_conn();
    seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    conn.execute_batch("ALTER TABLE sales RENAME COLUMN payment_method TO eod_gone;")
        .unwrap();
    assert!(
        build_eod_report(&conn).is_err(),
        "a broken breakdown query must fault the EOD sheet"
    );

    // Voids fault: a fractional void total cannot be read as minor
    // units and must fault rather than vanish from the sheet.
    let conn = temp_conn();
    seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
         VALUES ('void-frac', 1.5, 'USD', 1, 'voided', 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        [],
    )
    .unwrap();
    assert!(
        build_eod_report(&conn).is_err(),
        "an unreadable void total must fault the EOD sheet"
    );

    // Collections fault: a renamed amount column faults the sheet
    // rather than dropping the piutang block.
    let conn = temp_conn();
    seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    seed_collection(&conn, "coll-1", "USD", 5_000, "cash");
    conn.execute_batch("ALTER TABLE receivable_payments RENAME COLUMN amount_minor TO eod_gone;")
        .unwrap();
    assert!(
        build_eod_report(&conn).is_err(),
        "a broken collections query must fault the EOD sheet"
    );

    // Fold overflow, total: two methods each just under i64::MAX
    // fit their own SQL sums; folding them into the currency slice
    // must refuse as the EOD overflow, not wrap revenue negative.
    let conn = temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    seed_eod_sale_at_hour(&conn, "big-cash", "USD", i64::MAX - 10, "cash", 0, 1);
    seed_eod_sale_at_hour(&conn, "big-card", "USD", i64::MAX - 10, "card", 0, 2);
    assert!(
        matches!(build_eod_report(&conn), Err(EodError::TotalOverflow)),
        "the refusal must be the fold overflow"
    );

    // Fold overflow, discount total alone: the totals cancel, so
    // only the discount fold can overflow.
    let conn = temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    seed_eod_sale_at_hour(&conn, "disc-cash", "USD", i64::MAX - 10, "cash", 10, 1);
    seed_eod_sale_at_hour(&conn, "disc-card", "USD", i64::MAX - 10, "card", 10, 2);
    seed_eod_sale_at_hour(&conn, "offset-card", "USD", -(i64::MAX - 10), "card", 0, 2);
    assert!(
        matches!(build_eod_report(&conn), Err(EodError::TotalOverflow)),
        "the refusal must be the fold overflow"
    );

    // Fold overflow, receivable total: two collection methods each
    // just under i64::MAX in the headline currency.
    let conn = temp_conn();
    seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    seed_collection(&conn, "big-cash", "USD", i64::MAX - 10, "cash");
    seed_collection(&conn, "big-card", "USD", i64::MAX - 10, "card");
    assert!(
        matches!(build_eod_report(&conn), Err(EodError::TotalOverflow)),
        "the refusal must be the fold overflow"
    );
}

/// Mutation pins (2026-12-29): the collection headline must be the
/// currency carrying the day's collection money in TOTAL, folded per
/// currency like the sales slices — not the largest single
/// (method, currency) row. Split across two methods, IDR collections
/// of 40 000 + 40 000 outweigh a single USD 60 000 row; picking the
/// largest row headlined USD and filtered the larger IDR total off
/// the receivable block entirely.
#[test]
fn eod_collection_headline_uses_per_currency_totals() {
    let conn = temp_conn();
    seed_collection(&conn, "idr-cash", "IDR", 40_000, "cash");
    seed_collection(&conn, "idr-card", "IDR", 40_000, "card");
    seed_collection(&conn, "usd-cash", "USD", 60_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(
        report.currency, "IDR",
        "80 000 IDR collected across methods carries the day, not the 60 000 USD row"
    );
    assert_eq!(report.receivable_collections_count, 2);
    assert_eq!(report.receivable_collections_total, 80_000);
    assert_eq!(report.receivable_breakdown.len(), 2);
    assert!(
        report
            .receivable_breakdown
            .iter()
            .all(|r| r.count == 1 && r.total == 40_000),
        "each IDR method row keeps its own count and total"
    );
    assert!(report.mixed_currency);

    // The fold matches on the row's own currency: USD split across
    // methods outweighs a single larger IDR row, and the IDR total
    // must not absorb the USD rows.
    let conn = temp_conn();
    seed_collection(&conn, "idr-only", "IDR", 40_000, "cash");
    seed_collection(&conn, "usd-cash2", "USD", 30_000, "cash");
    seed_collection(&conn, "usd-card2", "USD", 30_000, "card");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
    assert_eq!(report.receivable_collections_count, 2);
    assert_eq!(report.receivable_collections_total, 60_000);

    // Equal per-currency collection totals: the currency code breaks
    // the tie, the same rule the sales slices use.
    let conn = temp_conn();
    seed_collection(&conn, "tie-idr", "IDR", 50_000, "cash");
    seed_collection(&conn, "tie-usd", "USD", 50_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "IDR", "the code breaks the tie");
    assert_eq!(report.receivable_collections_total, 50_000);
    assert_eq!(report.receivable_collections_count, 1);

    // A single large collection still headlines over a small one in
    // another currency (the largest total, never the smallest).
    let conn = temp_conn();
    seed_collection(&conn, "big-idr", "IDR", 60_000, "cash");
    seed_collection(&conn, "small-usd", "USD", 999, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "IDR");
    assert_eq!(report.receivable_collections_total, 60_000);

    // A currency's first (only) row counts in full: a single USD
    // 60 000 collection headlines over a single IDR 50 000 one.
    let conn = temp_conn();
    seed_collection(&conn, "only-idr", "IDR", 50_000, "cash");
    seed_collection(&conn, "only-usd", "USD", 60_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
    assert_eq!(report.receivable_collections_total, 60_000);

    // The per-currency fold is checked: two methods each just under
    // i64::MAX refuse as the EOD overflow, not a wrapped headline.
    let conn = temp_conn();
    seed_collection(&conn, "big-cash", "IDR", i64::MAX - 10, "cash");
    seed_collection(&conn, "big-card", "IDR", i64::MAX - 10, "card");
    assert!(
        matches!(build_eod_report(&conn), Err(EodError::TotalOverflow)),
        "the refusal must be the fold overflow"
    );
}

/// Mutation pins (2026-12-29): exact discount figures folded across
/// payment methods, the receivable row count, the hourly body, and
/// the single-currency mixed flag — each previously asserted only
/// loosely enough that a swapped or dropped figure survived.
#[test]
fn eod_exact_discount_receivable_hourly_and_mixed_figures() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "disc-cash", "USD", 5_000, "completed", "cash", 10);
    seed_eod_sale(&conn, "disc-card", "USD", 2_000, "completed", "card", 10);
    seed_collection(&conn, "coll-1", "USD", 5_000, "cash");
    let report = build_eod_report(&conn).unwrap();

    assert_eq!((report.total_sales, report.total_revenue), (2, 7_000));
    // Both methods discounted: the count folds counts (2), the total
    // folds the discounted sales' totals (5 000 + 2 000) — neither
    // figure may be read from the other.
    assert_eq!(report.discount_count, 2);
    assert_eq!(report.discount_total, 7_000);
    let slice = &report.totals_by_currency[0];
    assert_eq!(
        (slice.discount_count, slice.discount_total_minor),
        (2, 7_000)
    );

    // The receivable row carries its collection count, not its total.
    assert_eq!(report.receivable_breakdown.len(), 1);
    assert_eq!(report.receivable_breakdown[0].count, 1);
    assert_eq!(report.receivable_breakdown[0].total, 5_000);

    // The hourly body is on the sheet and reconciles with the header.
    assert!(!report.hourly_breakdown.is_empty());
    assert!(report.hourly_breakdown.iter().all(|h| h.currency == "USD"));
    assert_eq!(
        report
            .hourly_breakdown
            .iter()
            .map(|h| h.total_minor)
            .sum::<i64>(),
        report.total_revenue
    );
    assert_eq!(
        report
            .hourly_breakdown
            .iter()
            .map(|h| h.sale_count)
            .sum::<i64>(),
        report.total_sales
    );

    // One currency across sales and collections is not mixed, however
    // many rows repeat the code.
    assert!(!report.mixed_currency);

    // Void-only in two currencies, no collections: both slices have
    // zero takings, so the code tie-break puts IDR first and it
    // headlines; the USD void stays in its own slice.
    let conn = temp_conn();
    seed_eod_sale(&conn, "void-idr", "IDR", 100, "voided", "cash", 0);
    seed_eod_sale(&conn, "void-usd", "USD", 9_000, "voided", "cash", 0);
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "IDR", "the code breaks the tie");
    assert_eq!((report.void_count, report.void_total), (1, 100));
    assert_eq!(
        report
            .totals_by_currency
            .iter()
            .map(|t| t.currency.as_str())
            .collect::<Vec<_>>(),
        vec!["IDR", "USD"]
    );
    assert!(report.mixed_currency);
}

/// Mutation pin: equal tender totals order by method name ascending,
/// so the sheet order is a function of the data alone (the fold
/// comes out of a `BTreeMap` keyed by method, then sorts by total).
#[test]
fn eod_fold_orders_equal_tender_totals_by_method_name() {
    let rows = fold_method_rows(
        vec![
            PaymentBreakdown {
                method: "cash".into(),
                count: 1,
                total: 5_000,
            },
            PaymentBreakdown {
                method: "card".into(),
                count: 2,
                total: 5_000,
            },
            PaymentBreakdown {
                method: "qris".into(),
                count: 1,
                total: 9_000,
            },
        ],
        "other",
    )
    .unwrap();
    let order: Vec<(&str, i64, i64)> = rows
        .iter()
        .map(|r| (r.method.as_str(), r.count, r.total))
        .collect();
    assert_eq!(
        order,
        vec![("qris", 1, 9_000), ("card", 2, 5_000), ("cash", 1, 5_000)],
        "largest total first, method name breaks the tie"
    );
}

/// A zero-total completed sale (fully discounted / free items)
/// carries no money, like a void-only slice: it must not headline
/// over another currency's piutang collection and filter that
/// collection off the sheet. A negative-total sale does carry
/// money and keeps the headline.
#[test]
fn eod_zero_total_sale_does_not_headline_over_collections() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "free-1", "USD", 0, "completed", "cash", 100);
    seed_collection(&conn, "coll-1", "IDR", 60_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(
        report.currency, "IDR",
        "the collection carries the day's money"
    );
    assert_eq!(report.receivable_collections_count, 1);
    assert_eq!(report.receivable_collections_total, 60_000);
    assert!(report.mixed_currency);
    let usd = report
        .totals_by_currency
        .iter()
        .find(|t| t.currency == "USD")
        .expect("the zero-total sale slice stays on the sheet");
    assert_eq!((usd.sale_count, usd.total_minor), (1, 0));

    let conn = temp_conn();
    seed_eod_sale(&conn, "neg-1", "USD", -5_000, "completed", "cash", 0);
    seed_collection(&conn, "coll-2", "IDR", 60_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD", "a negative total is still money");
    assert_eq!(report.total_revenue, -5_000);
    assert_eq!(report.receivable_collections_total, 0);
    assert!(report.mixed_currency);
}

/// Mutation pin: tender names that differ only in case or padding are
/// one tender. Without the lowercase step the sheet printed `Cash` and
/// `CASH` as two methods and split the day's cash total across them.
#[test]
fn eod_fold_merges_case_and_padding_variants_of_one_tender() {
    let rows = fold_method_rows(
        vec![
            PaymentBreakdown {
                method: " Cash ".into(),
                count: 1,
                total: 3_000,
            },
            PaymentBreakdown {
                method: "CASH".into(),
                count: 2,
                total: 2_000,
            },
            PaymentBreakdown {
                method: "card".into(),
                count: 1,
                total: 1_000,
            },
        ],
        "other",
    )
    .unwrap();
    let order: Vec<(&str, i64, i64)> = rows
        .iter()
        .map(|r| (r.method.as_str(), r.count, r.total))
        .collect();
    assert_eq!(
        order,
        vec![("cash", 3, 5_000), ("card", 1, 1_000)],
        "case/padding variants fold into one cash row with summed count and total"
    );
}

/// Mutation pin: `totals_by_currency` is largest takings first and
/// the headline is that slice, even when the currency codes sort
/// the other way. The older mixed-currency fixture had IDR both
/// alphabetically first and largest, so a code-ordered sheet passed
/// it. Equal takings break the tie on the code.
#[test]
fn eod_totals_by_currency_order_by_takings_not_code() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "eur-1", "EUR", 5_000, "completed", "cash", 0);
    seed_eod_sale(&conn, "usd-1", "USD", 500_000, "completed", "cash", 0);
    let report = build_eod_report(&conn).unwrap();
    let slices: Vec<(&str, i64, i64)> = report
        .totals_by_currency
        .iter()
        .map(|t| (t.currency.as_str(), t.sale_count, t.total_minor))
        .collect();
    assert_eq!(
        slices,
        vec![("USD", 1, 500_000), ("EUR", 1, 5_000)],
        "largest takings first, not alphabetical"
    );
    assert_eq!(report.currency, "USD", "the headline is the largest slice");
    assert_eq!(report.total_revenue, 500_000);

    let conn = temp_conn();
    seed_eod_sale(&conn, "usd-tie", "USD", 7_000, "completed", "cash", 0);
    seed_eod_sale(&conn, "eur-tie", "EUR", 7_000, "completed", "cash", 0);
    let report = build_eod_report(&conn).unwrap();
    let codes: Vec<&str> = report
        .totals_by_currency
        .iter()
        .map(|t| t.currency.as_str())
        .collect();
    assert_eq!(
        codes,
        vec!["EUR", "USD"],
        "equal takings: code breaks the tie"
    );
    assert_eq!(report.currency, "EUR");
}

/// Mutation pin: a blank tender name files under the caller's
/// fallback label -- `other` for sales, `cash` for collections --
/// and merges with a literal row of that label, instead of
/// printing as an unnamed method row.
#[test]
fn eod_blank_tender_files_under_other_for_sales_and_cash_for_collections() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "blank-1", "IDR", 10_000, "completed", "   ", 0);
    seed_eod_sale(&conn, "other-1", "IDR", 2_000, "completed", "other", 0);
    seed_collection(&conn, "blank-coll", "IDR", 6_000, " ");
    seed_collection(&conn, "cash-coll", "IDR", 1_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    let paid: Vec<(&str, i64, i64)> = report
        .payment_breakdown
        .iter()
        .map(|p| (p.method.as_str(), p.count, p.total))
        .collect();
    assert_eq!(
        paid,
        vec![("other", 2, 12_000)],
        "blank sale tender merges into other"
    );
    let collected: Vec<(&str, i64, i64)> = report
        .receivable_breakdown
        .iter()
        .map(|p| (p.method.as_str(), p.count, p.total))
        .collect();
    assert_eq!(
        collected,
        vec![("cash", 2, 7_000)],
        "blank collection tender merges into cash"
    );
}

/// Currency identity is case/trim-insensitive everywhere else in the
/// system (`Currency::from_str` normalises to uppercase, sync compares
/// via `normalised_currency` = trim + ASCII-uppercase), so a stored
/// `usd` row is the same money as a `USD` row. The EOD builder keyed
/// slices on the raw string, so one currency spelled two ways read as
/// a mixed-currency day: the headline kept only the largest spelling,
/// and the void/collection lines in other spellings were filtered
/// off the sheet entirely.
#[test]
fn eod_currency_spelling_variants_are_one_currency() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "usd-upper", "USD", 5_000, "completed", "cash", 0);
    seed_eod_sale(&conn, "usd-lower", "usd", 3_000, "completed", "card", 0);
    seed_eod_sale(&conn, "usd-void", "Usd", 9_000, "voided", "cash", 0);
    seed_collection(&conn, "usd-coll", "uSd", 6_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
    assert!(
        !report.mixed_currency,
        "one currency spelled two ways is not a mixed-currency day"
    );
    assert_eq!(
        (report.total_sales, report.total_revenue),
        (2, 8_000),
        "both spellings' takings belong to the headline"
    );
    assert_eq!(report.totals_by_currency.len(), 1);
    assert_eq!(report.totals_by_currency[0].currency, "USD");
    assert_eq!(
        (report.void_count, report.void_total),
        (1, 9_000),
        "the void in another spelling stays on the sheet"
    );
    assert_eq!(
        (
            report.receivable_collections_count,
            report.receivable_collections_total
        ),
        (1, 6_000),
        "the collection in another spelling stays on the sheet"
    );
    assert!(
        report.hourly_breakdown.iter().all(|h| h.currency == "USD"),
        "hourly rows carry the normalised code"
    );
    assert_eq!(
        report
            .hourly_breakdown
            .iter()
            .map(|h| h.total_minor)
            .sum::<i64>(),
        report.total_revenue,
        "hourly body reconciles with the headline"
    );
}

/// Stored garbage currency must not denominate the EOD sheet: the
/// builder only trim/uppercased codes, so a blank or malformed stored
/// code became its own slice and, when largest, the headline
/// `currency` — takings labelled in no currency (an empty code
/// reformats as the workspace default on screen). Twin of the
/// menu-engineering/margin stored-garbage refusal; spelling variants
/// of a real code stay legitimate (pinned above).
#[test]
fn eod_refuses_stored_garbage_sale_currency() {
    for garbage in ["", "US1", "USDD"] {
        let conn = temp_conn();
        seed_eod_sale(&conn, "eod-garbage", garbage, 5_000, "completed", "cash", 0);
        let err =
            build_eod_report(&conn).expect_err("garbage sale currency must not headline the sheet");
        assert!(
            matches!(
                err,
                EodError::Core(CoreError::Validation {
                    field: "currency",
                    ..
                })
            ),
            "expected currency validation refusal for {garbage:?}, got {err:?}"
        );
    }
}

/// A void in a garbage currency used to get its own slice in
/// `totals_by_currency` (and flip `mixed_currency`), presenting a
/// cancelled sale's money in a code that is not a currency. Refuse
/// by field name like a garbage completed sale.
#[test]
fn eod_refuses_stored_garbage_void_currency() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "eod-ok", "USD", 5_000, "completed", "cash", 0);
    seed_eod_sale(&conn, "eod-void-garbage", "US1", 9_000, "voided", "cash", 0);
    let err = build_eod_report(&conn).expect_err("garbage void currency must not slice the sheet");
    assert!(
        matches!(
            err,
            EodError::Core(CoreError::Validation {
                field: "currency",
                ..
            })
        ),
        "expected currency validation refusal, got {err:?}"
    );
}

/// A receivable collection in a garbage currency used to be filtered
/// off the headline receivable block (or headline a sales-free day
/// in no currency), so collected piutang silently vanished from the
/// sheet's figures. Refuse by field name instead.
#[test]
fn eod_refuses_stored_garbage_collection_currency() {
    let conn = temp_conn();
    seed_eod_sale(&conn, "eod-ok2", "USD", 5_000, "completed", "cash", 0);
    seed_collection(&conn, "eod-coll-garbage", "", 6_000, "cash");
    let err = build_eod_report(&conn)
        .expect_err("garbage collection currency must not vanish from the sheet");
    assert!(
        matches!(
            err,
            EodError::Core(CoreError::Validation {
                field: "currency",
                ..
            })
        ),
        "expected currency validation refusal, got {err:?}"
    );
}

/// Mutation pin: the hourly body is ordered by hour ascending, with
/// the currency code breaking same-hour ties. The fold sorts the
/// body explicitly, but the suite only ever summed it, so reversing
/// either key survived -- the printed hourly strip would run
/// backwards or shuffle its same-hour currencies between runs.
#[test]
fn eod_hourly_breakdown_orders_by_hour_then_currency() {
    let conn = temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    seed_eod_sale_at_hour(&conn, "hour-14-usd", "USD", 3_000, "cash", 0, 14);
    seed_eod_sale_at_hour(&conn, "hour-9-usd", "USD", 1_000, "cash", 0, 9);
    seed_eod_sale_at_hour(&conn, "hour-9-idr", "IDR", 2_000, "cash", 0, 9);
    seed_eod_sale_at_hour(&conn, "hour-9-eur", "EUR", 500, "cash", 0, 9);
    let report = build_eod_report(&conn).unwrap();
    let hourly: Vec<(i64, &str, i64, i64)> = report
        .hourly_breakdown
        .iter()
        .map(|h| (h.hour, h.currency.as_str(), h.total_minor, h.sale_count))
        .collect();
    assert_eq!(
        hourly,
        vec![
            (9, "EUR", 500, 1),
            (9, "IDR", 2_000, 1),
            (9, "USD", 1_000, 1),
            (14, "USD", 3_000, 1),
        ],
        "hour ascending, currency code breaking same-hour ties"
    );
}

#[test]
fn eod_empty_day_headlines_the_store_default_currency() {
    // An empty day carries no money, but the sheet still names a
    // currency, and consumers format the zero figures (and pick the
    // minor-unit exponent) from it. Hardcoding USD labelled an IDR
    // store's empty sheet in a currency it does not trade in; the
    // store default is the same resolution customer creation uses
    // (CLI-CUSTOMER-CURRENCY-DEFAULT-01), canonicalised the same way.
    let conn = temp_conn();
    kasirmu_core::Settings::set_default_currency(&conn, "idr").unwrap();
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(
        report.currency, "IDR",
        "the empty sheet is denominated in the store default"
    );
    assert_eq!((report.total_sales, report.total_revenue), (0, 0));
    assert!(report.totals_by_currency.is_empty());
    assert!(!report.mixed_currency);

    // A garbage stored default must not denominate the sheet in no
    // currency: fall back to the historical USD, as customer
    // creation does, rather than refusing an otherwise empty day.
    let conn = temp_conn();
    // Seeded raw: the typed setter now refuses a malformed code, but
    // a legacy or foreign writer's row can still hold one.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.default', 'not-a-currency')",
        [],
    )
    .unwrap();
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
}

/// The headline slice is the one carrying the day's largest amount,
/// and a negative total carries money too (pinned above): ranking
/// slices by signed total headlines a +100 USD day over a
/// -1_000_000 IDR day, and on an all-negative day headlines -100
/// over -1_000_000 — the sheet is denominated in the currency with
/// the least money moving, and the payment/receivable blocks filter
/// to it. Rank by magnitude; the code still breaks ties.
/// (Collections need no such rule: `receivable_payments.amount_minor`
/// is CHECK > 0, so a per-currency collection total is never
/// negative.)
#[test]
fn eod_headline_ranks_negative_totals_by_magnitude() {
    // Positive-small vs negative-large: the negative slice headlines.
    let conn = temp_conn();
    seed_eod_sale(&conn, "usd-small", "USD", 100, "completed", "cash", 0);
    seed_eod_sale(&conn, "idr-neg", "IDR", -1_000_000, "completed", "cash", 0);
    seed_collection(&conn, "idr-coll", "IDR", 60_000, "cash");
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(
        report.currency, "IDR",
        "the largest amount moving headlines, sign aside"
    );
    assert_eq!((report.total_sales, report.total_revenue), (1, -1_000_000));
    assert_eq!(report.receivable_collections_total, 60_000);
    let codes: Vec<&str> = report
        .totals_by_currency
        .iter()
        .map(|t| t.currency.as_str())
        .collect();
    assert_eq!(codes, vec!["IDR", "USD"], "slices rank by magnitude");

    // All-negative day: the most negative slice headlines, not the
    // one nearest zero.
    let conn = temp_conn();
    seed_eod_sale(&conn, "usd-neg-small", "USD", -100, "completed", "cash", 0);
    seed_eod_sale(
        &conn,
        "idr-neg-large",
        "IDR",
        -1_000_000,
        "completed",
        "cash",
        0,
    );
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "IDR");
    assert_eq!(report.total_revenue, -1_000_000);

    // The extreme negative ranks too: magnitude must not overflow
    // or panic on `i64::MIN`.
    let conn = temp_conn();
    seed_eod_sale(&conn, "usd-pos", "USD", 100, "completed", "cash", 0);
    seed_eod_sale(&conn, "eur-min", "EUR", i64::MIN, "completed", "cash", 0);
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "EUR");
    assert_eq!(report.total_revenue, i64::MIN);
}
