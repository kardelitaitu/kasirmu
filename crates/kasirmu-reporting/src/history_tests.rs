//! Unit tests for the sales-history DTOs and sale mapping.
//!
//! Moved from `kasirmu_bridge::history_tests` with the DTOs (bridge
//! ceiling bank slice B, 2026-12-28).

use super::*;
use kasirmu_core::SaleLine;
use kasirmu_core::db::faktur_pajak::FakturPajakInfo;
use kasirmu_core::{Currency, Money};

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
        id: "line-1".into(),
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
        refunded_qty_by_line: std::collections::BTreeMap::default(),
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
        refunded_qty_by_line: std::collections::BTreeMap::default(),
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
        refunded_qty_by_line: std::collections::BTreeMap::default(),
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

// ── Sale mapping ────────────────────────────────────────────────────

fn make_sale() -> kasirmu_core::Sale {
    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        kasirmu_core::Sku::new("SKU-A"),
        2,
        price(5000),
    ))
    .unwrap();
    let mut sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
    sale.id = "sale-map".into();
    sale.status = kasirmu_core::SaleStatus::Completed;
    sale.payment_method = Some("cash".into());
    sale.tendered_minor = Some(12000);
    sale.user_id = Some("u-map".into());
    sale.created_at = "2026-12-28T00:00:00.000Z".into();
    // Distinct subtotal/tax so a swapped mapping cannot hide behind
    // total == subtotal and tax == 0.
    sale.subtotal = price(9_259);
    sale.tax_total = price(741);
    sale.discount_percent = 10;
    sale.discount_label = Some("Senior 10%".into());
    sale.tip_minor = 250;
    sale.service_charge_minor = 500;
    sale
}

#[test]
fn map_sale_to_item_carries_every_list_field() {
    let item = map_sale_to_item(
        make_sale(),
        Some("LOC-T1-261228-ST-0001".into()),
        Some("01002600000000123".into()),
    );
    assert_eq!(item.id, "sale-map");
    assert_eq!(item.total.minor_units, 10000);
    assert_eq!(item.line_count, 1);
    assert_eq!(item.status, "Completed");
    assert_eq!(item.payment_method.as_deref(), Some("cash"));
    assert_eq!(item.user_id.as_deref(), Some("u-map"));
    assert_eq!(item.created_at, "2026-12-28T00:00:00.000Z");
    assert_eq!(item.display_code.as_deref(), Some("LOC-T1-261228-ST-0001"));
    assert_eq!(item.faktur_pajak.as_deref(), Some("01002600000000123"));
}

#[test]
fn map_sale_to_detail_carries_every_detail_field() {
    let mut refunded = std::collections::BTreeMap::new();
    refunded.insert("line-1".to_string(), 1_i64);
    let detail = map_sale_to_detail(
        make_sale(),
        Some("estimate-note".into()),
        Some("LOC-T1-261228-ST-0001".into()),
        None,
        Some("INV-2026-0001".into()),
        refunded,
    );
    assert_eq!(detail.id, "sale-map");
    assert_eq!(detail.total.minor_units, 10000);
    assert_eq!(
        detail.subtotal.minor_units, 9_259,
        "subtotal is not the tax"
    );
    assert_eq!(detail.tax_total.minor_units, 741, "tax is not the subtotal");
    assert_eq!(detail.line_count, 1);
    assert_eq!(detail.status, "Completed");
    assert_eq!(detail.payment_method.as_deref(), Some("cash"));
    assert_eq!(detail.user_id.as_deref(), Some("u-map"));
    assert_eq!(detail.created_at, "2026-12-28T00:00:00.000Z");
    assert_eq!(detail.tendered_minor, Some(12000));
    assert_eq!(detail.lines.len(), 1);
    assert_eq!(detail.lines[0].sku, "SKU-A");
    assert_eq!(detail.lines[0].qty, 2);
    assert_eq!(detail.tax_estimate_note.as_deref(), Some("estimate-note"));
    assert_eq!(
        detail.display_code.as_deref(),
        Some("LOC-T1-261228-ST-0001")
    );
    assert!(detail.faktur_pajak.is_none());
    assert_eq!(detail.statutory_number.as_deref(), Some("INV-2026-0001"));
    assert_eq!(detail.discount_percent, 10);
    assert_eq!(detail.discount_label.as_deref(), Some("Senior 10%"));
    assert_eq!(detail.tip_minor, 250);
    assert_eq!(detail.service_charge_minor, 500);
    assert_eq!(detail.refunded_qty_by_line.get("line-1"), Some(&1));
}

// ── Stored-currency twin hunt (EOD b39203e7a / margin b5a3b2b44 /
// menu 7468296d3): history DTOs carry typed Money, so garbage cannot
// be summed here — but the mapping passed Currency bytes through
// verbatim. A non-canonical code (`idr`) is not equal to the parsed
// currency and reports the wrong minor-unit exponent (2, not 0), so
// any in-memory formatting of the DTO misplaces the decimal point.
// The mapping canonicalises spelling; garbage bytes stay garbage so
// serialisation still refuses them instead of listing money in no
// currency (or silently defaulting it to USD).

#[test]
fn map_sale_to_item_canonicalises_noncanonical_currency() {
    let mut sale = make_sale();
    sale.total.currency = Currency(*b"idr");
    let item = map_sale_to_item(sale, None, None);
    assert_eq!(item.total.currency, "IDR".parse::<Currency>().unwrap());
    assert_eq!(
        item.total.currency.minor_unit_exponent(),
        0,
        "IDR has no minor unit; lowercase bytes must not format as exponent 2"
    );
    assert_eq!(item.total.minor_units, 10000, "amount is not converted");
}

#[test]
fn map_sale_to_detail_canonicalises_every_money_currency() {
    let mut sale = make_sale();
    sale.total.currency = Currency(*b"UsD");
    sale.subtotal.currency = Currency(*b"uSd");
    sale.tax_total.currency = Currency(*b"usD");
    for line in &mut sale.lines {
        line.unit_price.currency = Currency(*b"usd");
        line.line_total.currency = Currency(*b"uSD");
        line.tax_amount.currency = Currency(*b"Usd");
    }
    let detail = map_sale_to_detail(
        sale,
        None,
        None,
        None,
        None,
        std::collections::BTreeMap::default(),
    );
    assert_eq!(detail.total.currency, usd());
    assert_eq!(detail.subtotal.currency, usd());
    assert_eq!(detail.tax_total.currency, usd());
    assert_eq!(detail.lines[0].unit_price.currency, usd());
    assert_eq!(detail.lines[0].line_total.currency, usd());
    assert_eq!(detail.lines[0].tax_amount.currency, usd());
}

#[test]
fn history_dtos_refuse_garbage_currency_at_serialisation() {
    let mut sale = make_sale();
    sale.total.currency = Currency(*b"U1D");
    let item = map_sale_to_item(sale, None, None);
    assert!(
        serde_json::to_value(&item).is_err(),
        "garbage total currency must not list as money in no currency"
    );

    let mut sale = make_sale();
    sale.lines[0].line_total.currency = Currency([0, 0, 0]);
    let detail = map_sale_to_detail(
        sale,
        None,
        None,
        None,
        None,
        std::collections::BTreeMap::default(),
    );
    assert!(
        serde_json::to_value(&detail).is_err(),
        "garbage line currency must not list under a valid header total"
    );
}

#[test]
fn map_sale_to_detail_preserves_mixed_valid_currencies_unconverted() {
    let mut sale = make_sale();
    let eur: Currency = "EUR".parse().unwrap();
    for line in &mut sale.lines {
        line.unit_price.currency = eur;
        line.line_total.currency = eur;
        line.tax_amount.currency = eur;
    }
    let detail = map_sale_to_detail(
        sale,
        None,
        None,
        None,
        None,
        std::collections::BTreeMap::default(),
    );
    assert_eq!(detail.total.currency, usd(), "header keeps its currency");
    assert_eq!(
        detail.lines[0].line_total.currency, eur,
        "lines are listed in their own currency, never netted into the header"
    );
    assert_eq!(detail.lines[0].line_total.minor_units, 10000);
}
