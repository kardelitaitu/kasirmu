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
