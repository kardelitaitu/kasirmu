//! Unit tests for the sales-history DTOs and session rejection (test
//! relocation: moved out of `apps/desktop-client/src/commands/history_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `history.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs from the bridge module directly. The
//! three token-rejection tests drive `BridgeCtx::resolve_session` through
//! the headless `TestBridge` harness instead of the tauri `AppState`.

use super::*;
use crate::testing::TestBridge;
use foundation::{Currency, Money};
use kasirmu_core::SaleLine;
use kasirmu_core::refund::Refund;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn make_sale_line(sale_id: &str, sku: &str, qty: i64, unit: i64) -> SaleLine {
    SaleLine {
        id: uuid::Uuid::now_v7().to_string(),
        sale_id: sale_id.into(),
        sku: sku.into(),
        qty,
        unit_price: price(unit),
        line_total: price(unit * qty),
        line_position: 1,
        tax_amount: Money::zero(usd()),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    }
}

// ── SaleListItem ───────────────────────────────────────────────────

#[test]
fn sale_list_item_debug() {
    let item = SaleListItem {
        id: "s1".into(),
        total: price(5000),
        line_count: 3,
        status: "completed".into(),
        payment_method: Some("cash".into()),
        user_id: Some("u1".into()),
        created_at: "2025-01-01".into(),
        display_code: None,
        faktur_pajak: None,
    };
    let d = format!("{item:?}");
    assert!(d.contains("s1"));
    assert!(d.contains("5000"));
    assert!(d.contains("completed"));
}

// ── F2-7: the estimate note rides the detail DTO ───────────────────

fn make_detail(note: Option<String>) -> SaleDetail {
    SaleDetail {
        id: "s-est".into(),
        total: price(770),
        subtotal: price(700),
        tax_total: price(70),
        line_count: 1,
        status: "Pending".into(),
        payment_method: Some("cash".into()),
        tendered_minor: Some(770),
        user_id: None,
        created_at: "2026-09-10T00:00:00.000Z".into(),
        lines: vec![],
        tax_estimate_note: note,
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        // See sale_detail_debug: the four checkout-polish fields, at their
        // #[serde(default)] zero values.
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: Default::default(),
    }
}

#[test]
fn sale_detail_carries_the_estimate_stamp_when_claimed() {
    let json = serde_json::to_value(make_detail(Some(
        "{\"estimated\":true,\"computed_tax\":70}".into(),
    )))
    .unwrap();
    assert_eq!(
        json["taxEstimateNote"], "{\"estimated\":true,\"computed_tax\":70}",
        "the badge source rides the wire camelCase"
    );
}

#[test]
fn sale_detail_serializes_null_when_unstamped() {
    let json = serde_json::to_value(make_detail(None)).unwrap();
    assert!(
        json["taxEstimateNote"].is_null(),
        "NULL = unstamped — absence must never read as a claim"
    );
}

#[test]
fn sale_list_item_serialize() {
    let item = SaleListItem {
        id: "s2".into(),
        total: price(7500),
        line_count: 1,
        status: "voided".into(),
        payment_method: None,
        user_id: None,
        created_at: "2025-06-01".into(),
        display_code: None,
        faktur_pajak: None,
    };
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["id"], "s2");
    assert_eq!(json["status"], "voided");
    assert!(json["payment_method"].is_null());
}

// ── SaleDetail ──────────────────────────────────────────────────────

#[test]
fn sale_detail_debug() {
    let detail = SaleDetail {
        id: "sd1".into(),
        total: price(10000),
        subtotal: price(10000),
        tax_total: Money::zero(usd()),
        line_count: 2,
        status: "completed".into(),
        payment_method: Some("card".into()),
        tendered_minor: Some(12000),
        user_id: Some("u2".into()),
        created_at: "2025-03-15".into(),
        lines: vec![make_sale_line("sd1", "SKU-A", 2, 5000)],
        tax_estimate_note: None,
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        // Added with the checkout-polish fields (a4a2f343c). All four are
        // #[serde(default)], so these are the zero values a sale without a
        // discount, tip or service charge actually carries.
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: Default::default(),
    };
    let d = format!("{detail:?}");
    assert!(d.contains("sd1"));
    assert!(d.contains("SKU-A"));
}

#[test]
fn sale_detail_serialize() {
    let detail = SaleDetail {
        id: "sd2".into(),
        total: price(3000),
        subtotal: price(3000),
        tax_total: Money::zero(usd()),
        line_count: 1,
        status: "completed".into(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        created_at: "2025-01-01".into(),
        lines: vec![],
        tax_estimate_note: None,
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        // See sale_detail_debug: the four checkout-polish fields, at their
        // #[serde(default)] zero values.
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: Default::default(),
    };
    let json = serde_json::to_value(&detail).unwrap();
    assert_eq!(json["id"], "sd2");
    assert!(
        json["paymentMethod"].is_null(),
        "camelCase wire: paymentMethod"
    );
    assert!(
        json["tenderedMinor"].is_null(),
        "camelCase wire: tenderedMinor"
    );
    assert!(
        json["taxEstimateNote"].is_null(),
        "camelCase wire: taxEstimateNote"
    );
    assert_eq!(json["lines"].as_array().unwrap().len(), 0);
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
        json["payment_breakdown"].as_array().unwrap().as_slice(),
        [] as [std::string::String; 0]
    );
    assert_eq!(json["mixed_currency"].as_bool(), Some(false));
    assert_eq!(json["totals_by_currency"][0]["currency"], "USD");
}

// ── Session token rejection tests ─────────────────────────────────

#[test]
fn list_sales_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn get_sale_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn export_reports_scoped_reject_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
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
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);

    let sale = |total: i64, status: &str, method: &str, discount: i64| {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, discount_percent, created_at, updated_at)
             VALUES (?1, ?2, 'USD', 1, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![uuid::Uuid::now_v7().to_string(), total, status, method, discount],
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
    let conn = crate::testing::temp_conn();

    let sale = |currency: &str, total: i64, method: &str| {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, 'completed', ?4, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![uuid::Uuid::now_v7().to_string(), total, currency, method],
        )
        .expect("seed sale");
    };
    let void = |currency: &str, total: i64| {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, 'voided', 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![uuid::Uuid::now_v7().to_string(), total, currency],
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
    let conn = crate::testing::temp_conn();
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
    let conn = crate::testing::temp_conn();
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
    let conn = crate::testing::temp_conn();

    // Seed a completed cash sale
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
         VALUES ('sale-1', 10000, 'USD', 1, 'completed', 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        [],
    )
    .expect("seed sale");

    // Seed customer, receivable, and receivable payment collected today
    let rec_id = uuid::Uuid::now_v7().to_string();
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

// ── Phase 6: e-Faktur tests ────────────────────────────────────────

#[test]
fn stamp_faktur_pajak_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn create_faktur_pengganti_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn sale_detail_serializes_faktur_pajak_when_stamped() {
    let mut detail = make_detail(None);
    detail.faktur_pajak = Some(FakturPajakInfo {
        nsfp: "2600000000123".into(),
        kode_transaksi: "01".into(),
        status: "00".into(),
        formatted: "01002600000000123".into(),
    });
    let json = serde_json::to_value(&detail).unwrap();
    assert_eq!(json["fakturPajak"]["formatted"], "01002600000000123");
    assert_eq!(json["fakturPajak"]["nsfp"], "2600000000123");
    assert_eq!(json["fakturPajak"]["kodeTransaksi"], "01");
    assert_eq!(json["fakturPajak"]["status"], "00");
}

#[test]
fn sale_detail_serializes_statutory_number() {
    let mut detail = make_detail(None);
    detail.statutory_number = Some("INV-2026-0001".into());
    let json = serde_json::to_value(&detail).unwrap();
    assert_eq!(json["statutoryNumber"], "INV-2026-0001");
}

// ── Slice 9: scoped doors (refusal + reads) ───────────────────────

fn slice9_seed_sales(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    for (id, total, status) in [
        ("sale-9a", 5_000_i64, "completed"),
        ("sale-9b", 2_000, "completed"),
        ("sale-9p", 7_000, "pending"),
    ] {
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at) \
             VALUES (?1, ?2, 'USD', 1, ?3, 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![id, total, status],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn slice9_history_scoped_reads_and_exports() {
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let export = bridge.token_granting(permissions::REPORTS_EXPORT).await;
    let ctx = bridge.ctx();

    let listed = list_sales_scoped(&ctx, &view).await.unwrap();
    assert_eq!(
        listed.sales.len(),
        3,
        "list carries pending too; EOD is completed-only"
    );
    assert!(listed.sales.iter().any(|s| s.id == "sale-9a"));
    let bounded = list_sales_scoped_bounded(&ctx, &view, Some(1), Some(0))
        .await
        .unwrap();
    assert_eq!(bounded.sales.len(), 1, "limit pushed down");
    let beyond = list_sales_scoped_bounded(&ctx, &view, Some(10), Some(99))
        .await
        .unwrap();
    assert!(
        beyond.sales.is_empty(),
        "offset past end is empty, not error"
    );

    let detail = get_sale_scoped(&ctx, &view, "sale-9a")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.total.minor_units, 5_000);
    assert!(
        get_sale_scoped(&ctx, &view, "ghost")
            .await
            .unwrap()
            .is_none()
    );
    assert!(get_sale_scoped(&ctx, &view, "").await.unwrap().is_none());

    assert!(
        !export_daily_summary_scoped(&ctx, &export)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !export_sales_by_hour_scoped(&ctx, &export)
            .await
            .unwrap()
            .is_empty()
    );
    let eod = export_eod_report_scoped(&ctx, &export).await.unwrap();
    assert_eq!(eod.total_sales, 2);
    assert_eq!(eod.total_revenue, 7_000);
}

#[tokio::test]
async fn slice9_history_refusals() {
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let process = bridge.token_granting(permissions::SALES_PROCESS).await;
    let ctx = bridge.ctx();

    // Wrong-permission tokens refuse every door they do not hold.
    assert!(matches!(
        export_daily_summary_scoped(&ctx, &view).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        export_eod_report_scoped(&ctx, &view).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_sales_scoped(&ctx, &process).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_sale_scoped(&ctx, &process, "sale-9a").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        stamp_faktur_pajak_scoped(
            &ctx,
            &view,
            StampFakturPajakArgs {
                sale_id: "sale-9a".into(),
                nsfp: "2600000000123".into(),
                kode_transaksi: None,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Invalid session refuses all doors.
    assert!(matches!(
        list_sales_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_sale_scoped(&ctx, "bogus", "x").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        export_sales_by_hour_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_faktur_pengganti_scoped(&ctx, "bogus", "x").await,
        Err(BridgeError::InvalidSession)
    ));

    // Faktur refusals: ghost sale, malformed NSFP, pengganti before stamp.
    assert!(
        stamp_faktur_pajak_scoped(
            &ctx,
            &process,
            StampFakturPajakArgs {
                sale_id: "ghost".into(),
                nsfp: "2600000000123".into(),
                kode_transaksi: None
            },
        )
        .await
        .is_err()
    );
    assert!(
        stamp_faktur_pajak_scoped(
            &ctx,
            &process,
            StampFakturPajakArgs {
                sale_id: "sale-9a".into(),
                nsfp: "123".into(),
                kode_transaksi: None
            },
        )
        .await
        .is_err()
    );
    assert!(
        create_faktur_pengganti_scoped(&ctx, &process, "sale-9b")
            .await
            .is_err()
    );
    assert!(
        create_faktur_pengganti_scoped(&ctx, &process, "ghost")
            .await
            .is_err()
    );

    // Happy path: stamp then pengganti, detail carries the faktur.
    let stamped = stamp_faktur_pajak_scoped(
        &ctx,
        &process,
        StampFakturPajakArgs {
            sale_id: "sale-9a".into(),
            nsfp: "2600000000123".into(),
            kode_transaksi: Some("01".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(stamped.nsfp, "2600000000123");
    let detail = get_sale_scoped(&ctx, &view, "sale-9a")
        .await
        .unwrap()
        .unwrap();
    assert!(detail.faktur_pajak.is_some());
    let pengganti = create_faktur_pengganti_scoped(&ctx, &process, "sale-9a")
        .await
        .unwrap();
    assert_eq!(pengganti.nsfp, "2600000000123");
}

#[test]
fn money_bounds_eod_report_overflow_refused_not_wrapped() {
    // Two payment methods each totalling i64::MAX in one currency: folding
    // them into the currency slice must refuse, not wrap total_revenue.
    let conn = crate::testing::temp_conn();
    for method in ["cash", "card"] {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, 'USD', 1, 'completed', ?3, strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![uuid::Uuid::now_v7().to_string(), i64::MAX, method],
        )
        .expect("seed sale");
    }
    assert!(build_eod_report(&conn).is_err());
}

// ── Slice 26c: history uncovered doors ───────────────────────────────
//
// The slice-25 measurement left history.rs with 21 uncovered lines:
// the void-only EOD slice (never seeded), the list/detail mapping
// over fully-populated rows (display code and faktur were only ever
// None on the list door), the subscription faults behind the list
// door, and the unsafe-store / poisoned-lock / broken-table arms of
// every scoped door. The void-only pin also exposed a headline bug:
// a day with only a voided USD sale and an IDR piutang collection
// picked the void's currency as the headline and filtered the
// collection off the sheet entirely.

fn s26c_store_exec(bridge: &TestBridge, sql: &str) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(sql).unwrap();
}

/// Every history door, normalised to `Result<(), BridgeError>` so one
/// fault posture can be asserted across all of them.
async fn s26c_all_history_doors(
    bridge: &TestBridge,
    view: &str,
    process: &str,
    export: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "list_sales",
            list_sales_scoped(&ctx, view).await.map(|_| ()),
        ),
        (
            "get_sale",
            get_sale_scoped(&ctx, view, "sale-9a").await.map(|_| ()),
        ),
        (
            "stamp_faktur_pajak",
            stamp_faktur_pajak_scoped(
                &ctx,
                process,
                StampFakturPajakArgs {
                    sale_id: "sale-9a".into(),
                    nsfp: "2600000000123".into(),
                    kode_transaksi: None,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "create_faktur_pengganti",
            create_faktur_pengganti_scoped(&ctx, process, "sale-9a")
                .await
                .map(|_| ()),
        ),
        (
            "export_daily_summary",
            export_daily_summary_scoped(&ctx, export).await.map(|_| ()),
        ),
        (
            "export_sales_by_hour",
            export_sales_by_hour_scoped(&ctx, export).await.map(|_| ()),
        ),
        (
            "export_eod_report",
            export_eod_report_scoped(&ctx, export).await.map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s26c_history_list_and_detail_map_every_field_and_cap_old_sales() {
    // One fully-populated sale with distinct values in every field,
    // so a swapped mapping (display code <-> faktur, tip <-> service,
    // subtotal <-> tax) cannot pass. The list door previously only
    // ever mapped rows whose display_code and faktur were None.
    let bridge = TestBridge::new();
    s26c_store_exec(
        &bridge,
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            subtotal_minor, tax_total_minor, tip_minor, service_charge_minor,
                            display_code, tax_estimate_note, statutory_number,
                            faktur_pajak_nsfp, faktur_pajak_kode_transaksi, faktur_pajak_status,
                            created_at, updated_at)
         VALUES ('s26c-rich', 12345, 'USD', 2, 'completed', 'card',
                 13000, 7, 'Senior', 'user-rich',
                 11000, 1345, 111, 222,
                 'LOC1-TERM1-261227-STF-0001', '{\"estimated\":true}', 'INV-2026-0042',
                 '2600000000123', '01', '00',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('s26c-line1', 's26c-rich', 'RICH-1', 3, 4000, 12000, 'USD', 1),
                ('s26c-line2', 's26c-rich', 'RICH-2', 1, 345, 345, 'USD', 2);
         INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('s26c-refund', 's26c-rich', 4000, 'USD', 'damaged', '', 'user-rich',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'));
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('s26c-refund-line', 's26c-refund', 's26c-line1', 'RICH-1', 1, 4000, 4000, 'USD',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'));
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
         VALUES ('s26c-old', 999, 'USD', 1, 'completed', 'cash',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now','-400 days'),
                 strftime('%Y-%m-%dT%H:%M:%fZ','now','-400 days'));",
    );
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let ctx = bridge.ctx();

    let listed = list_sales_scoped(&ctx, &view).await.unwrap();
    assert!(
        listed.sales_history_capped,
        "the free tier window is applied and must say so"
    );
    assert_eq!(
        listed.sales.len(),
        1,
        "the 400-day-old sale is outside the window"
    );
    let item = &listed.sales[0];
    assert_eq!(item.id, "s26c-rich");
    assert_eq!(item.total.minor_units, 12345);
    assert_eq!(item.total.currency.to_string(), "USD");
    assert_eq!(item.line_count, 2);
    assert_eq!(item.status, "Completed");
    assert_eq!(item.payment_method.as_deref(), Some("card"));
    assert_eq!(item.user_id.as_deref(), Some("user-rich"));
    assert_eq!(
        item.display_code.as_deref(),
        Some("LOC1-TERM1-261227-STF-0001"),
        "the frozen receipt code rides the list row"
    );
    assert_eq!(
        item.faktur_pajak.as_deref(),
        Some("01002600000000123"),
        "the formatted 17-digit faktur rides the list row, not the display code"
    );

    // A zero limit clamps to one row rather than erroring or
    // returning the whole history.
    let bounded = list_sales_scoped_bounded(&ctx, &view, Some(0), None)
        .await
        .unwrap();
    assert_eq!(bounded.sales.len(), 1, "limit 0 clamps to a single row");

    let detail = get_sale_scoped(&ctx, &view, "s26c-rich")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.id, "s26c-rich");
    assert_eq!(detail.total.minor_units, 12345);
    assert_eq!(detail.subtotal.minor_units, 11000, "subtotal, not tax");
    assert_eq!(detail.tax_total.minor_units, 1345, "tax, not subtotal");
    assert_eq!(detail.line_count, 2);
    assert_eq!(detail.status, "Completed");
    assert_eq!(detail.payment_method.as_deref(), Some("card"));
    assert_eq!(detail.tendered_minor, Some(13000));
    assert_eq!(detail.user_id.as_deref(), Some("user-rich"));
    assert_eq!(detail.lines.len(), 2);
    assert_eq!(detail.lines[0].sku, "RICH-1");
    assert_eq!(detail.lines[0].qty, 3);
    assert_eq!(
        detail.display_code.as_deref(),
        Some("LOC1-TERM1-261227-STF-0001")
    );
    assert_eq!(
        detail.tax_estimate_note.as_deref(),
        Some("{\"estimated\":true}")
    );
    let faktur = detail.faktur_pajak.expect("stamped faktur on the detail");
    assert_eq!(faktur.nsfp, "2600000000123");
    assert_eq!(faktur.kode_transaksi, "01");
    assert_eq!(faktur.status, "00");
    assert_eq!(faktur.formatted, "01002600000000123");
    assert_eq!(detail.statutory_number.as_deref(), Some("INV-2026-0042"));
    assert_eq!(detail.discount_percent, 7);
    assert_eq!(detail.discount_label.as_deref(), Some("Senior"));
    assert_eq!(detail.tip_minor, 111, "tip, not service");
    assert_eq!(detail.service_charge_minor, 222, "service, not tip");
    assert_eq!(
        detail.refunded_qty_by_line.get("s26c-line1"),
        Some(&1),
        "one of the three RICH-1 units is already back"
    );
    assert_eq!(detail.refunded_qty_by_line.get("s26c-line2"), None);

    // The detail door has no history window: the old sale the list
    // capped away is still fetchable by id.
    let old = get_sale_scoped(&ctx, &view, "s26c-old")
        .await
        .unwrap()
        .expect("detail reads past the list window");
    assert_eq!(old.total.minor_units, 999);
}

#[tokio::test]
async fn s26c_history_unsafe_store_and_poisoned_lock_refuse_every_door() {
    // Unsafe store id: every door refuses Internal at the store
    // open — including the list door, whose subscription read runs
    // against the global DB first.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let mut unsafe_tokens = Vec::new();
    for permission in [
        permissions::SALES_VIEW,
        permissions::SALES_PROCESS,
        permissions::REPORTS_EXPORT,
    ] {
        let token = bridge.token_granting(permission).await;
        let mut session = bridge
            .sessions()
            .read()
            .unwrap()
            .get(&token)
            .expect("token_granting registered the session")
            .clone();
        session.store_id = "../s26c-escape".into();
        let unsafe_token = format!("unsafe-{permission}");
        bridge
            .sessions()
            .write()
            .unwrap()
            .insert(unsafe_token.clone(), session);
        unsafe_tokens.push(unsafe_token);
    }
    let doors = s26c_all_history_doors(
        &bridge,
        &unsafe_tokens[0],
        &unsafe_tokens[1],
        &unsafe_tokens[2],
    )
    .await;
    assert_eq!(doors.len(), 7, "every history door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }

    // Poisoned store lock: Internal naming the lock on every door,
    // never an empty list, a missing sale, or a stamped faktur.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let process = bridge.token_granting(permissions::SALES_PROCESS).await;
    let export = bridge.token_granting(permissions::REPORTS_EXPORT).await;
    // Control: the same setup answers before the poison.
    assert_eq!(
        list_sales_scoped(&bridge.ctx(), &view)
            .await
            .unwrap()
            .sales
            .len(),
        3
    );
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
    let doors = s26c_all_history_doors(&bridge, &view, &process, &export).await;
    assert_eq!(doors.len(), 7, "every history door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s26c_history_remaining_session_and_permission_gates() {
    // The gates slice 9 did not reach: bogus tokens on the stamp,
    // daily-summary and EOD doors, and view-only tokens on the
    // pengganti and sales-by-hour doors.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let ctx = bridge.ctx();

    assert!(matches!(
        stamp_faktur_pajak_scoped(
            &ctx,
            "bogus",
            StampFakturPajakArgs {
                sale_id: "sale-9a".into(),
                nsfp: "2600000000123".into(),
                kode_transaksi: None,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        export_daily_summary_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        export_eod_report_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_faktur_pengganti_scoped(&ctx, &view, "sale-9a").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        export_sales_by_hour_scoped(&ctx, &view).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn s26c_history_list_subscription_faults_refuse() {
    // No subscription row at all: the list door refuses Internal
    // rather than guessing a history window.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    {
        let db = bridge.ctx().lock_global().await;
        db.execute_batch("DELETE FROM tenant_subscription;")
            .unwrap();
    }
    let err = list_sales_scoped(&bridge.ctx(), &view)
        .await
        .expect_err("a missing subscription must refuse the list");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("subscription not found")),
        "expected the missing-subscription Internal, got {err:?}"
    );

    // A broken subscription table is a Core fault, not the
    // missing-row Internal and not an uncapped list.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    {
        let db = bridge.ctx().lock_global().await;
        db.execute_batch("ALTER TABLE tenant_subscription RENAME TO s26c_subscription_gone;")
            .unwrap();
    }
    let err = list_sales_scoped(&bridge.ctx(), &view)
        .await
        .expect_err("a broken subscription table must fault the list");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core subscription fault, got {err:?}"
    );

    // A tampered licence payload: load degrades the row to Free,
    // and the list door then refuses on signature verification
    // rather than serving history under an unverifiable row.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    {
        let db = bridge.ctx().lock_global().await;
        db.execute_batch(
            "UPDATE tenant_subscription
             SET tier_key = 'premium', signature = 'forged-signature',
                 signed_payload = '{\"tier_key\":\"premium\"}';",
        )
        .unwrap();
    }
    let err = list_sales_scoped(&bridge.ctx(), &view)
        .await
        .expect_err("an unverifiable subscription must refuse the list");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::InvalidSubscriptionSignature,
                ..
            }
        ),
        "expected the signature refusal, got {err:?}"
    );
}

#[tokio::test]
async fn s26c_history_broken_tables_refuse_instead_of_empty_or_partial() {
    // Sales table gone: every read/export door faults Core rather
    // than answering empty, missing, or a zeroed sheet.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let process = bridge.token_granting(permissions::SALES_PROCESS).await;
    let export = bridge.token_granting(permissions::REPORTS_EXPORT).await;
    s26c_store_exec(&bridge, "DROP TABLE sales;");
    for (door, result) in s26c_all_history_doors(&bridge, &view, &process, &export).await {
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "{door} with a broken sales table must fault Core: {result:?}"
        );
    }

    // The list door's batch sub-reads fault individually: a renamed
    // display-code or faktur column must not degrade to None codes.
    for column in ["display_code", "faktur_pajak_nsfp"] {
        let bridge = TestBridge::new();
        slice9_seed_sales(&bridge);
        let view = bridge.token_granting(permissions::SALES_VIEW).await;
        s26c_store_exec(
            &bridge,
            &format!("ALTER TABLE sales RENAME COLUMN {column} TO s26c_gone;"),
        );
        let err = list_sales_scoped(&bridge.ctx(), &view)
            .await
            .expect_err("a broken list sub-read must fault the list");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "renamed {column}: expected a Core fault, got {err:?}"
        );
    }

    // The detail door's sub-reads likewise: each renamed column (or
    // the dropped refund-lines table) faults the detail rather than
    // answering a partial sale with the field silently absent.
    for sql in [
        "ALTER TABLE sales RENAME COLUMN tax_estimate_note TO s26c_gone;",
        "ALTER TABLE sales RENAME COLUMN display_code TO s26c_gone;",
        "ALTER TABLE sales RENAME COLUMN faktur_pajak_nsfp TO s26c_gone;",
        "ALTER TABLE sales RENAME COLUMN statutory_number TO s26c_gone;",
        "DROP TABLE refund_lines;",
    ] {
        let bridge = TestBridge::new();
        slice9_seed_sales(&bridge);
        let view = bridge.token_granting(permissions::SALES_VIEW).await;
        s26c_store_exec(&bridge, sql);
        let err = get_sale_scoped(&bridge.ctx(), &view, "sale-9a")
            .await
            .expect_err("a broken detail sub-read must fault the detail");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{sql}: expected a Core fault, got {err:?}"
        );
    }
}

fn s26c_seed_eod_sale(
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
fn s26c_seed_eod_sale_at_hour(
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

fn s26c_seed_collection(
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
fn s26c_eod_void_only_empty_tie_and_collection_headline() {
    // Empty day: the USD fallback headline with every figure zero.
    let conn = crate::testing::temp_conn();
    let report = build_eod_report(&conn).unwrap();
    assert_eq!(report.currency, "USD");
    assert_eq!((report.total_sales, report.total_revenue), (0, 0));
    assert_eq!((report.void_count, report.void_total), (0, 0));
    assert!(report.totals_by_currency.is_empty());
    assert!(report.payment_breakdown.is_empty());
    assert!(!report.mixed_currency);

    // Void-only day: the voided currency still gets its slice and
    // the headline void line, with no revenue invented.
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "void-1", "USD", 7_000, "voided", "cash", 0);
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
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "void-1", "USD", 7_000, "voided", "cash", 0);
    s26c_seed_collection(&conn, "coll-1", "IDR", 60_000, "cash");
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
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "tie-usd", "USD", 5_000, "completed", "cash", 0);
    s26c_seed_eod_sale(&conn, "tie-idr", "IDR", 5_000, "completed", "cash", 0);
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
fn s26c_eod_faults_and_fold_overflows_refuse() {
    // Breakdown fault: a renamed payment-method column faults the
    // sheet rather than printing a header over a missing body.
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    conn.execute_batch("ALTER TABLE sales RENAME COLUMN payment_method TO s26c_gone;")
        .unwrap();
    assert!(
        build_eod_report(&conn).is_err(),
        "a broken breakdown query must fault the EOD sheet"
    );

    // Voids fault: a fractional void total cannot be read as minor
    // units and must fault rather than vanish from the sheet.
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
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
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    s26c_seed_collection(&conn, "coll-1", "USD", 5_000, "cash");
    conn.execute_batch("ALTER TABLE receivable_payments RENAME COLUMN amount_minor TO s26c_gone;")
        .unwrap();
    assert!(
        build_eod_report(&conn).is_err(),
        "a broken collections query must fault the EOD sheet"
    );

    // Fold overflow, total: two methods each just under i64::MAX
    // fit their own SQL sums; folding them into the currency slice
    // must refuse as the EOD overflow, not wrap revenue negative.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    s26c_seed_eod_sale_at_hour(&conn, "big-cash", "USD", i64::MAX - 10, "cash", 0, 1);
    s26c_seed_eod_sale_at_hour(&conn, "big-card", "USD", i64::MAX - 10, "card", 0, 2);
    match build_eod_report(&conn) {
        Err(BridgeError::Invalid(m)) => assert!(
            m.contains("overflow"),
            "the refusal must be the fold overflow, got {m}"
        ),
        other => panic!("expected the EOD overflow Invalid, got {other:?}"),
    }

    // Fold overflow, discount total alone: the totals cancel, so
    // only the discount fold can overflow.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    s26c_seed_eod_sale_at_hour(&conn, "disc-cash", "USD", i64::MAX - 10, "cash", 10, 1);
    s26c_seed_eod_sale_at_hour(&conn, "disc-card", "USD", i64::MAX - 10, "card", 10, 2);
    s26c_seed_eod_sale_at_hour(&conn, "offset-card", "USD", -(i64::MAX - 10), "card", 0, 2);
    match build_eod_report(&conn) {
        Err(BridgeError::Invalid(m)) => assert!(
            m.contains("overflow"),
            "the refusal must be the fold overflow, got {m}"
        ),
        other => panic!("expected the EOD overflow Invalid, got {other:?}"),
    }

    // Fold overflow, receivable total: two collection methods each
    // just under i64::MAX in the headline currency.
    let conn = crate::testing::temp_conn();
    s26c_seed_eod_sale(&conn, "s1", "USD", 1_000, "completed", "cash", 0);
    s26c_seed_collection(&conn, "big-cash", "USD", i64::MAX - 10, "cash");
    s26c_seed_collection(&conn, "big-card", "USD", i64::MAX - 10, "card");
    match build_eod_report(&conn) {
        Err(BridgeError::Invalid(m)) => assert!(
            m.contains("overflow"),
            "the refusal must be the fold overflow, got {m}"
        ),
        other => panic!("expected the EOD overflow Invalid, got {other:?}"),
    }
}
