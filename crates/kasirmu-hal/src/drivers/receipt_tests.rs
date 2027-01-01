use kasirmu_core::Currency;

use super::*;

fn idr_money(amount: i64) -> Money {
    Money {
        minor_units: amount,
        currency: "IDR".parse::<Currency>().unwrap(),
    }
}

fn usd_money(amount: i64) -> Money {
    Money {
        minor_units: amount,
        currency: "USD".parse::<Currency>().unwrap(),
    }
}

fn default_config() -> ReceiptConfig {
    ReceiptConfig::default()
}

fn sample_receipt() -> SalesReceipt {
    SalesReceipt {
        store: StoreInfo {
            name: "OZ MART".into(),
            address: "123 Main Street / Springfield, IL 62701".into(),
            tax_id: Some("12-3456789".into()),
            tax_id_label: Some("NPWP".into()),
        },
        date: "01 Jan 2026".into(),
        receipt_number: "REC-001".into(),
        table_number: None,
        customer_name: None,
        items: vec![
            LineItem {
                name: "Milk 2%".into(),
                quantity: 1,
                unit_price: usd_money(350),
                total_price: usd_money(350),
                tax_amount: Some(usd_money(35)),
                note: None,
            },
            LineItem {
                name: "Bread White".into(),
                quantity: 2,
                unit_price: usd_money(200),
                total_price: usd_money(400),
                tax_amount: Some(usd_money(40)),
                note: None,
            },
            LineItem {
                name: "Eggs (dozen)".into(),
                quantity: 1,
                unit_price: usd_money(450),
                total_price: usd_money(450),
                tax_amount: Some(usd_money(45)),
                note: None,
            },
        ],
        subtotal: usd_money(1200),
        discount: None,
        service_charge: None,
        tip: None,
        tax: Some(usd_money(120)),
        total: usd_money(1320),
        balance_due: None,
        payments: vec![PaymentInfo::new(
            "CASH",
            usd_money(2000),
            Some(usd_money(680)),
        )],
        credit_terms: None,
        faktur_pajak: None,
        document_kind: None,
        reprint_stamp: None,
        tenders_unavailable_note: None,
    }
}

#[test]
fn format_money_dot_default() {
    let cfg = default_config();
    assert_eq!(format_money(&usd_money(1550), &cfg), "15.50");
    assert_eq!(format_money(&usd_money(0), &cfg), "0.00");
    assert_eq!(format_money(&usd_money(100), &cfg), "1.00");
}

#[test]
fn format_money_comma() {
    let cfg = ReceiptConfig {
        decimal_separator: DecimalSeparator::Comma,
        ..default_config()
    };
    assert_eq!(format_money(&usd_money(1550), &cfg), "15,50");
}

#[test]
fn format_money_no_decimals() {
    let cfg = ReceiptConfig {
        decimal_separator: DecimalSeparator::None,
        ..default_config()
    };
    // 15.50 rounds half-up to 16. This pin used to read "15", which was the
    // truncation bug itself; the fraction below half still rounds down.
    assert_eq!(format_money(&usd_money(1550), &cfg), "16");
    assert_eq!(format_money(&usd_money(1449), &cfg), "14");
    assert_eq!(format_money(&usd_money(100), &cfg), "1");
}

#[test]
fn receipt_lines_sum_to_the_printed_total_without_a_separator() {
    // Two lines of USD 12.99 and a total of USD 25.98, printed with no decimal
    // separator. Truncation printed 12 + 12 = 24 against a total of 25 — a receipt
    // whose own arithmetic does not check out.
    let cfg = ReceiptConfig {
        decimal_separator: DecimalSeparator::None,
        ..default_config()
    };
    let line = format_money(&usd_money(1299), &cfg);
    let total = format_money(&usd_money(2598), &cfg);
    assert_eq!(line, "13");
    assert_eq!(total, "26");
    let sum: i64 = line.parse::<i64>().unwrap() + line.parse::<i64>().unwrap();
    assert_eq!(
        sum.to_string(),
        total,
        "the printed lines ({line} + {line}) must equal the printed total ({total})"
    );
}

#[test]
fn format_money_groups_thousands_when_configured() {
    // D6: the renderer had NO grouping at all, so an Indonesian receipt printed
    // `Rp15000` while the on-screen preview - which groups through
    // `Intl.NumberFormat('id-ID')` - showed `Rp 15.000`. In the primary market
    // that is the receipt every customer receives.
    let cfg = ReceiptConfig {
        show_currency: true,
        grouping: ThousandSeparator::Dot,
        ..default_config()
    };
    assert_eq!(format_money(&idr_money(1_500_000), &cfg), "Rp1.500.000");
    assert_eq!(format_money(&idr_money(15_000), &cfg), "Rp15.000");
    assert_eq!(format_money(&idr_money(800), &cfg), "Rp800");
}

#[test]
fn format_money_groups_with_comma_and_space() {
    let comma = ReceiptConfig {
        grouping: ThousandSeparator::Comma,
        ..default_config()
    };
    // 1234567 cents is 12345.67 -> the boundary falls inside the major part.
    assert_eq!(format_money(&usd_money(1_234_567), &comma), "12,345.67");
    let space = ReceiptConfig {
        grouping: ThousandSeparator::Space,
        ..default_config()
    };
    assert_eq!(format_money(&usd_money(1_234_567), &space), "12 345.67");
}

#[test]
fn format_money_ungrouped_by_default() {
    // The pre-existing behaviour, pinned so the new field cannot restyle every
    // store that never opted in.
    let cfg = default_config();
    assert_eq!(cfg.grouping, ThousandSeparator::None);
    assert_eq!(format_money(&idr_money(1_500_000), &cfg), "1500000");
}

#[test]
fn format_money_groups_the_major_part_not_the_fraction() {
    // The split is at the DECIMAL point, so the fraction keeps its own digits:
    // 123456789 cents is 1234567.89, grouped as 1.234.567,89 with a comma decimal.
    let cfg = ReceiptConfig {
        show_currency: true,
        grouping: ThousandSeparator::Dot,
        decimal_separator: DecimalSeparator::Comma,
        ..default_config()
    };
    assert_eq!(format_money(&usd_money(123_456_789), &cfg), "$1.234.567,89");
}

#[test]
fn group_thousands_places_the_boundary_correctly() {
    // The exact-multiple-of-three case has no short leading group: a naive
    // implementation emits ",123456" here.
    assert_eq!(group_thousands("123456", ','), "123,456");
    assert_eq!(group_thousands("123", ','), "123");
    assert_eq!(group_thousands("1234", ','), "1,234");
    assert_eq!(group_thousands("1234567", '.'), "1.234.567");
}

#[test]
fn thousands_separator_parses_the_stored_vocabulary() {
    // `platform/core/src/settings/typed.rs:786` names these four values.
    assert_eq!(
        ThousandSeparator::from_setting("dot"),
        ThousandSeparator::Dot
    );
    assert_eq!(
        ThousandSeparator::from_setting("comma"),
        ThousandSeparator::Comma
    );
    assert_eq!(
        ThousandSeparator::from_setting("space"),
        ThousandSeparator::Space
    );
    assert_eq!(
        ThousandSeparator::from_setting("none"),
        ThousandSeparator::None
    );
    // An unrecognised value loses grouping rather than inventing it.
    assert_eq!(
        ThousandSeparator::from_setting("period"),
        ThousandSeparator::None
    );
    assert_eq!(ThousandSeparator::from_setting(""), ThousandSeparator::None);
}

#[test]
fn format_money_with_currency() {
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    assert_eq!(format_money(&usd_money(1550), &cfg), "$15.50");
}

#[test]
fn format_money_with_currency_no_decimals() {
    let cfg = ReceiptConfig {
        show_currency: true,
        decimal_separator: DecimalSeparator::None,
        ..default_config()
    };
    assert_eq!(format_money(&usd_money(2000), &cfg), "$20");
}

#[test]
fn format_money_negative() {
    let cfg = default_config();
    let m = Money {
        minor_units: -1550,
        currency: "USD".parse::<Currency>().unwrap(),
    };
    assert_eq!(format_money(&m, &cfg), "-15.50");
}

#[test]
fn format_money_negative_sub_major() {
    // -12 cents: the sign must survive delegation even though the major
    // part is zero (format_minor renders "-0.12", not "0.12").
    let cfg = default_config();
    let m = Money {
        minor_units: -12,
        currency: "USD".parse::<Currency>().unwrap(),
    };
    assert_eq!(format_money(&m, &cfg), "-0.12");

    let cfg = ReceiptConfig {
        decimal_separator: DecimalSeparator::None,
        ..default_config()
    };
    assert_eq!(format_money(&m, &cfg), "-0");
}

#[test]
fn format_money_idr_has_no_decimal_tail() {
    // IDR (exp 0) must not acquire a trailing ".0" — the minor unit
    // IS the Rupiah, so 4_450_000 Rp prints as-is under every separator.
    let m = Money {
        minor_units: 4_450_000,
        currency: "IDR".parse::<Currency>().unwrap(),
    };
    assert_eq!(format_money(&m, &default_config()), "4450000");
    let comma = ReceiptConfig {
        decimal_separator: DecimalSeparator::Comma,
        ..default_config()
    };
    assert_eq!(format_money(&m, &comma), "4450000");
    let none = ReceiptConfig {
        decimal_separator: DecimalSeparator::None,
        ..default_config()
    };
    assert_eq!(format_money(&m, &none), "4450000");
}

#[test]
fn format_money_kwd_three_decimals() {
    // KWD (exp 3): 12 fils → 0.012 — the exponent a naive /100 misses.
    let m = Money {
        minor_units: 12,
        currency: "KWD".parse::<Currency>().unwrap(),
    };
    assert_eq!(format_money(&m, &default_config()), "0.012");
    let comma = ReceiptConfig {
        decimal_separator: DecimalSeparator::Comma,
        ..default_config()
    };
    assert_eq!(format_money(&m, &comma), "0,012");
    let none = ReceiptConfig {
        decimal_separator: DecimalSeparator::None,
        ..default_config()
    };
    assert_eq!(format_money(&m, &none), "0");
}

#[test]
fn format_money_currency_prefix_after_sign() {
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let m = Money {
        minor_units: -1550,
        currency: "USD".parse::<Currency>().unwrap(),
    };
    assert_eq!(format_money(&m, &cfg), "-$15.50");
}

#[test]
fn truncate_short_string() {
    assert_eq!(truncate("Hello", 10), "Hello");
}

#[test]
fn truncate_long_string() {
    assert_eq!(truncate("Hello World", 8), "Hello W…");
}

#[test]
fn truncate_multibyte_never_splits_a_codepoint() {
    // "café latte" is c,a,f,é(2 bytes),space,… — a byte cut at 5 lands inside
    // é and used to yield "caf…" (4 bytes of content + ellipsis). That was
    // HAL-1: the budget is a COLUMN width, so it must be counted in cells.
    // Taking max-1 *characters* is inherently boundary-safe, so the
    // panic-safety this test was written for still holds, now at the right
    // width: 5 cells = "café" + "…".
    assert_eq!(truncate("café latte", 5), "café…");
    assert_eq!(cell_width(&truncate("café latte", 5)), 5);
    // A cut that lands mid-codepoint in byte space still yields valid UTF-8.
    for width in 1..12 {
        let cut = truncate("café ☕ latte", width);
        assert!(
            cell_width(&cut) <= width.max(1),
            "width {width} produced a {}-cell result",
            cell_width(&cut)
        );
    }
}

#[test]
fn sales_receipt_contains_store_name() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("OZ MART"));
}

#[test]
fn sales_receipt_contains_receipt_number() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("#REC-001"));
}

#[test]
fn sales_receipt_contains_item_names() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("Milk 2%"));
    assert!(text.contains("Bread White"));
    assert!(text.contains("Eggs (dozen)"));
}

#[test]
fn sales_receipt_contains_total() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("13.20"));
}

#[test]
fn sales_receipt_contains_tax_when_show_tax() {
    let cfg = ReceiptConfig {
        show_tax: true,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("TAX:"));
    assert!(text.contains("1.20"));
}

#[test]
fn sales_receipt_hides_tax_when_show_tax_false() {
    let cfg = ReceiptConfig {
        show_tax: false,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        !text.contains("TAX:"),
        "tax should not appear when show_tax=false"
    );
}

#[test]
fn sales_receipt_shows_per_line_tax() {
    let cfg = ReceiptConfig {
        show_tax: true,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("Tax:"), "per-line tax label should appear");
    assert!(text.contains("0.35"), "milk tax should appear");
    assert!(text.contains("0.40"), "bread tax should appear");
    assert!(text.contains("0.45"), "egg tax should appear");
}

#[test]
fn sales_receipt_hides_per_line_tax_when_show_tax_false() {
    let cfg = ReceiptConfig {
        show_tax: false,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        !text.contains("Tax:"),
        "per-line tax should not appear when show_tax=false"
    );
}

#[test]
fn sales_receipt_contains_currency_when_enabled() {
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("$13.20"),
        "receipt should show $ prefix: {text:?}"
    );
}

#[test]
fn sales_receipt_contains_payment_and_change() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("CASH"));
    assert!(text.contains("20.00"));
    assert!(text.contains("CHANGE:"));
    assert!(text.contains("6.80"));
}

#[test]
fn sales_receipt_prints_idr_without_trailing_decimal() {
    // IDR (exp 0): the Rupiah minor unit IS the whole amount — the
    // printer byte buffer must show "4450000" with no trailing ".0"
    // (the pre-delegation formatter emitted "4450000.0" for exp-0
    // currencies under the default Dot separator).
    let idr: Currency = "IDR".parse().unwrap();
    let money = |minor: i64| Money {
        minor_units: minor,
        currency: idr,
    };
    let r = SalesReceipt {
        store: StoreInfo {
            name: "TOKO OZ".into(),
            address: "Jl. Melati 1 / Jakarta".into(),
            tax_id: None,
            tax_id_label: None,
        },
        date: "01 Jan 2026".into(),
        receipt_number: "REC-IDR".into(),
        table_number: None,
        customer_name: None,
        items: vec![LineItem {
            name: "Paket Nasi".into(),
            quantity: 1,
            unit_price: money(4_450_000),
            total_price: money(4_450_000),
            tax_amount: None,
            note: None,
        }],
        subtotal: money(4_450_000),
        discount: None,
        service_charge: None,
        tip: None,
        tax: None,
        total: money(4_450_000),
        balance_due: None,
        payments: vec![PaymentInfo::new("CASH", money(4_450_000), None)],
        credit_terms: None,
        faktur_pajak: None,
        document_kind: None,
        reprint_stamp: None,
        tenders_unavailable_note: None,
    };

    let data = format_sales_receipt(&r, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("4450000"),
        "IDR amount must print raw: {text}"
    );
    // The negative assertion scans the WHOLE buffer (not just the TOTAL
    // line) on purpose: every value here is 4_450_000, so any single
    // formatted value regressing to a trailing decimal fails the test.
    assert!(
        !text.contains("4450000.0") && !text.contains("4450000."),
        "IDR must not gain a fractional tail under the Dot separator: {text}"
    );

    // The currency-prefix path must also print without a decimal tail.
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let data = format_sales_receipt(&r, &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("Rp4450000"),
        "prefixed IDR amount must print raw: {text}"
    );
}

#[test]
fn sales_receipt_contains_footer() {
    let cfg = ReceiptConfig {
        footer: Some("Thank you for shopping!".into()),
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("Thank you for shopping!"));
}

#[test]
fn sales_receipt_starts_with_esc_init() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    assert!(data.starts_with(escpos::ESC_INIT));
}

#[test]
fn sales_receipt_ends_with_cut() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    assert!(data.ends_with(escpos::CUT_FULL));
}

fn strip_esc(s: &str) -> String {
    let mut out = String::default();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            // Clippy pedantic: the nest and the guard are one condition, and the merge is
            // semantics-preserving here — both arms fall through to the same no-op, unlike
            // the products.rs merge that had to be suppressed.
            if let Some(cmd) = it.next()
                && matches!(cmd, 'E' | 'a' | 'd' | '3' | '!')
            {
                it.next();
            }
        } else if c == '\x1d' {
            it.next();
            it.next();
        } else if !c.is_ascii_control() {
            out.push(c);
        }
    }
    out
}

#[test]
fn narrow_width_uses_32_chars() {
    let cfg = ReceiptConfig {
        paper_width: PaperWidth::Narrow,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let text = String::from_utf8_lossy(&data);
    for line in text.lines() {
        let clean = strip_esc(line);
        let dash_count = clean.matches('─').count();
        if dash_count > 0 {
            assert!(dash_count <= 32, "separator too long: {dash_count}");
        }
        assert!(
            cell_width(&clean) <= 32,
            "line exceeds 32 chars: {:?} (width={})",
            clean,
            cell_width(&clean)
        );
    }

    // Verify IDR high-value items with currency prefix & dot grouping also fit 32 chars
    let mut idr_receipt = sample_receipt();
    idr_receipt.items[0] = LineItem {
        name: "Nasi Goreng Spesial Telur".into(),
        quantity: 2,
        unit_price: idr_money(25_000),
        total_price: idr_money(50_000),
        tax_amount: Some(idr_money(5_000)),
        note: Some("pedas level 3".into()),
    };
    let idr_cfg = ReceiptConfig {
        paper_width: PaperWidth::Narrow,
        show_currency: true,
        grouping: ThousandSeparator::Dot,
        ..default_config()
    };
    let idr_data = format_sales_receipt(&idr_receipt, &idr_cfg);
    let idr_text = String::from_utf8_lossy(&idr_data);
    for line in idr_text.lines() {
        let clean = strip_esc(line);
        assert!(
            cell_width(&clean) <= 32,
            "IDR receipt line exceeds 32 chars: {:?} (width={})",
            clean,
            cell_width(&clean)
        );
    }
}

#[test]
fn right_line_pads_correctly() {
    let result = right_line("TOTAL:", "13.20", 48);
    assert!(result.starts_with("TOTAL:"));
    assert!(result.ends_with("13.20"));
}

#[test]
fn decimal_separator_effective_exponent() {
    assert_eq!(DecimalSeparator::Dot.effective_exponent(2), Some(2));
    assert_eq!(DecimalSeparator::Comma.effective_exponent(3), Some(3));
    assert_eq!(DecimalSeparator::None.effective_exponent(2), None);
}

#[test]
fn currency_symbol_known_codes() {
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let eur: kasirmu_core::Currency = "EUR".parse().unwrap();
    let idr: kasirmu_core::Currency = "IDR".parse().unwrap();
    assert_eq!(currency_symbol(&usd), "$");
    assert_eq!(currency_symbol(&eur), "€");
    assert_eq!(currency_symbol(&idr), "Rp");
}

/// RCP-01: a currency the symbol table does not know must print its own ISO
/// code. Before this test the fallback arm returned `"$"`, so a CHF/INR/CNY
/// store printed `$13.20` on every receipt while the function doc promised
/// "falls back to the code itself".
#[test]
fn currency_symbol_falls_back_to_the_iso_code() {
    let chf: kasirmu_core::Currency = "CHF".parse().unwrap();
    let inr: kasirmu_core::Currency = "INR".parse().unwrap();
    assert_eq!(currency_symbol(&chf), "CHF");
    assert_eq!(currency_symbol(&inr), "INR");
}

/// RCP-01 at the formatting layer: the receipt line must carry the code, not
/// a dollar sign, when the store sells in a currency with no common symbol.
#[test]
fn receipt_prints_the_iso_code_for_a_currency_with_no_common_symbol() {
    let chf = Money {
        minor_units: 1320,
        currency: "CHF".parse::<Currency>().unwrap(),
    };
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    assert_eq!(format_money(&chf, &cfg), "CHF13.20");
}

#[test]
fn receipt_prints_table_number_when_enabled_and_provided() {
    let cfg = ReceiptConfig {
        show_table_number: true,
        ..default_config()
    };
    let mut r = sample_receipt();
    r.table_number = Some("5".into());
    let data = format_sales_receipt(&r, &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("Table: 5"),
        "receipt should contain 'Table: 5'"
    );
}

#[test]
fn receipt_hides_table_number_when_disabled() {
    let cfg = ReceiptConfig {
        show_table_number: false,
        ..default_config()
    };
    let mut r = sample_receipt();
    r.table_number = Some("5".into());
    let data = format_sales_receipt(&r, &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        !text.contains("Table:"),
        "receipt should not contain 'Table:'"
    );
}

#[test]
fn receipt_hides_table_number_when_none() {
    let cfg = ReceiptConfig {
        show_table_number: true,
        ..default_config()
    };
    let mut r = sample_receipt();
    r.table_number = None;
    let data = format_sales_receipt(&r, &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(
        !text.contains("Table:"),
        "receipt should not contain 'Table:'"
    );
}

// ── Barcode & QR code tests ───────────────────────────────────────

#[test]
fn barcode_appears_when_enabled() {
    let cfg = ReceiptConfig {
        barcode_enabled: true,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    // Should contain GS h A0 (barcode height command)
    assert!(
        data.windows(3).any(|w| w == [0x1D, 0x68, 0xA0]),
        "missing GS h barcode height command"
    );
    // Should contain GS k (barcode print command)
    assert!(
        data.windows(2).any(|w| w == [0x1D, 0x6B]),
        "missing GS k barcode print command"
    );
    // Should contain the receipt number data
    let receipt_bytes = b"#REC-001";
    assert!(
        data.windows(receipt_bytes.len())
            .any(|w| w == receipt_bytes),
        "barcode should encode receipt number"
    );
}

#[test]
fn barcode_omitted_when_disabled() {
    let cfg = ReceiptConfig {
        barcode_enabled: false,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    // Should NOT contain GS h A0 (barcode command prefix)
    // But could contain other GS commands, so we check for GS h specifically
    let gs_h_count = data.windows(2).filter(|w| *w == [0x1D, 0x68]).count();
    assert_eq!(gs_h_count, 0, "no GS h commands expected");
}

#[test]
fn qr_code_appears_when_template_provided() {
    let cfg = ReceiptConfig {
        payment_link_template: Some("https://pay.example.com/{receipt}".into()),
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    // Should contain GS ( k (QR code command prefix)
    assert!(
        data.windows(3).any(|w| w == [0x1D, 0x28, 0x6B]),
        "missing GS ( k QR code commands"
    );
    // Should contain the payment URL
    let url = b"https://pay.example.com/REC-001";
    assert!(
        data.windows(url.len()).any(|w| w == url),
        "QR code should contain payment URL with receipt number"
    );
}

#[test]
fn qr_code_with_amount_placeholder() {
    let cfg = ReceiptConfig {
        payment_link_template: Some("https://pay.example.com/{receipt}/{amount}".into()),
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let expected = b"https://pay.example.com/REC-001/1320";
    assert!(
        data.windows(expected.len()).any(|w| w == expected),
        "QR should encode URL with amount"
    );
}

#[test]
fn qr_code_omitted_when_template_none() {
    let cfg = ReceiptConfig {
        payment_link_template: None,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    let url = b"pay.example.com";
    assert!(
        !data.windows(url.len()).any(|w| w == url),
        "QR payment URL should not appear when template is None"
    );
}

#[test]
fn barcode_and_qr_both_appear_when_configured() {
    let item = sample_receipt();
    let cfg = ReceiptConfig {
        barcode_enabled: true,
        payment_link_template: Some("https://pay.example.com/qr".into()),
        ..default_config()
    };
    let data = format_sales_receipt(&item, &cfg);
    // Both barcode and QR commands should appear
    assert!(
        data.windows(2).any(|w| w == [0x1D, 0x6B]),
        "barcode command missing"
    );
    assert!(
        data.windows(3).any(|w| w == [0x1D, 0x28, 0x6B]),
        "QR command missing"
    );
}

// ── HAL-1 regression: multi-byte text must not steal column padding ───

#[test]
fn truncate_returns_exactly_max_cells_for_multibyte_text() {
    for name in [
        "ayam gepuk",
        "kopi ☕☕☕ latte",
        "sate padang",
        "es teh manis",
    ] {
        let cut = truncate(name, 8);
        assert_eq!(
            cell_width(&cut),
            8,
            "truncating {name:?} to 8 cells gave {cut:?}"
        );
    }
    // Under-width text is returned untouched.
    assert_eq!(truncate("short", 10), "short");
    // Degenerate widths still fit the budget.
    assert_eq!(cell_width(&truncate("ab", 1)), 1);
    assert_eq!(truncate("", 4), "");
}

#[test]
fn right_pad_pads_to_cells_not_bytes() {
    for s in ["€1,00", "₩12,345", "Rp 50.000", "฿25.50"] {
        assert_eq!(
            cell_width(&right_pad(s, 12)),
            12,
            "{s:?} did not land on a 12-cell column"
        );
    }
    // Already at or over the column: returned unchanged.
    assert_eq!(right_pad("₩12,345", 3), "₩12,345");
}

#[test]
fn right_line_ends_the_value_exactly_on_the_margin() {
    // Regression: the old content width reserved a separator space the
    // padding branch never emitted, so every totals line landed one cell
    // short of the margin the line-item rows and separator() reach.
    for (label, value) in [
        ("Total", "Rp 1.320"),
        ("Subtotal", "€12.50"),
        ("Tax", "₩1,000"),
        ("Change", "$6.80"),
    ] {
        let line = right_line(label, value, 32);
        assert_eq!(
            cell_width(&line),
            32,
            "{label}/{value} did not end on the 32-cell margin"
        );
    }
}

#[test]
fn right_line_overflows_gracefully_when_nothing_fits() {
    let line = right_line("A very long label", "123456", 10);
    assert_eq!(line, "A very long label 123456");
}

#[test]
fn sales_receipt_prints_faktur_pajak_when_present() {
    let mut r = sample_receipt();
    r.faktur_pajak = Some("01002600000000123".into());
    let data = format_sales_receipt(&r, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("Faktur Pajak: 01002600000000123"),
        "receipt must print Faktur Pajak line: {text}"
    );
}

#[test]
fn prints_menu_order_note_under_item() {
    let mut r = sample_receipt();
    r.items[0].note = Some("pedas".into());
    let data = format_sales_receipt(&r, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("  pedas"),
        "receipt must print menu order note under item: {text}"
    );
}

#[test]
fn sales_receipt_contains_dynamic_tax_id_label() {
    let mut receipt = sample_receipt();
    receipt.store.tax_id = Some("99-8888777".into());
    receipt.store.tax_id_label = Some("GST Reg No".into());
    let data = format_sales_receipt(&receipt, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("GST Reg No: 99-8888777"),
        "receipt must print dynamic tax id label: {text}"
    );
}

#[test]
fn sales_receipt_prints_card_last_four_and_approval_code() {
    let mut receipt = sample_receipt();
    receipt.payments = vec![
        PaymentInfo::new("CARD", usd_money(1320), None)
            .with_card_details(Some("AUTH-9912".into()), Some("4242".into())),
    ];
    let data = format_sales_receipt(&receipt, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("CARD"), "must print payment method");
    assert!(
        text.contains("Card: **** 4242"),
        "must print masked card: {text}"
    );
    assert!(
        text.contains("Appr: AUTH-9912"),
        "must print approval code: {text}"
    );
}

#[test]
fn edc_settlement_slip_formats_expected_sections() {
    let settlement = crate::EdcSettlementResult {
        success: true,
        batch_number: Some("000123".into()),
        transaction_count: 14,
        total_amount: Some(usd_money(254000)),
        message: "BATCH CLOSED".into(),
    };
    let store = StoreInfo {
        name: "Warung Kopi Mantap".into(),
        address: "Jl. Sudirman 45, Jakarta".into(),
        tax_id: None,
        tax_id_label: None,
    };
    let data = format_edc_settlement_slip(
        &settlement,
        &store,
        "EDC-T1",
        "2026-10-07 21:00:00",
        &default_config(),
    );
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("Warung Kopi Mantap"));
    assert!(text.contains("EDC SETTLEMENT SLIP"));
    assert!(text.contains("Batch: 000123"));
    assert!(text.contains("TOTAL TXNS:"));
    assert!(text.contains("14"));
    assert!(text.contains("SETTLEMENT SUCCESS"));
    assert!(text.contains("BATCH CLOSED"));
}

#[test]
fn format_sales_receipt_with_credit_terms() {
    let mut r = sample_receipt();
    r.customer_name = Some("Budi Santoso".into());
    r.payments = vec![PaymentInfo::new("PAY_LATER", usd_money(1320), None)];
    r.credit_terms = Some(CreditTermsInfo {
        customer_name: "Budi Santoso".into(),
        customer_phone: Some("08123456789".into()),
        due_date: Some("2026-11-20".into()),
        outstanding_balance: Some(usd_money(2500)),
    });

    let data = format_sales_receipt(&r, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("Customer: Budi Santoso"));
    assert!(text.contains("NOTA PIUTANG / KASBON"));
    assert!(text.contains("Pelanggan   : Budi Santoso"));
    assert!(text.contains("No. Telp    : 08123456789"));
    assert!(text.contains("Jatuh Tempo : 2026-11-20"));
    assert!(text.contains("TOTAL HUTANG:"));
    assert!(text.contains("25.00"));
    assert!(text.contains("Tanda Tangan Pelanggan:"));
}

#[test]
fn format_kasbon_settlement_slip_output() {
    let store = StoreInfo {
        name: "Warung Kopi Mantap".into(),
        address: "Jl. Sudirman 45, Jakarta".into(),
        tax_id: Some("01.234.567.8-999.000".into()),
        tax_id_label: Some("NPWP".into()),
    };
    let slip = KasbonSettlementReceipt {
        store,
        date: "2026-10-21 15:30".into(),
        settlement_number: "PAY-REC-001".into(),
        customer_name: "Ahmad Wijaya".into(),
        customer_phone: Some("08198765432".into()),
        receivable_reference: Some("REC-20261021-01".into()),
        payment_method: "cash".into(),
        previous_balance: idr_money(150_000),
        amount_paid: idr_money(100_000),
        remaining_balance: idr_money(50_000),
        cashier_name: Some("Bambang".into()),
        note: Some("Cicilan ke-1".into()),
    };

    let cfg = ReceiptConfig {
        paper_width: PaperWidth::Standard,
        grouping: ThousandSeparator::Dot,
        ..default_config()
    };
    let data = format_kasbon_settlement_slip(&slip, &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("Warung Kopi Mantap"));
    assert!(text.contains("BUKTI PEMBAYARAN KASBON"));
    assert!(text.contains("#PAY-REC-001"));
    assert!(text.contains("Pelanggan   : Ahmad Wijaya"));
    assert!(text.contains("No. Telp    : 08198765432"));
    assert!(text.contains("No. Piutang : REC-20261021-01"));
    assert!(text.contains("Metode      : CASH"));
    assert!(text.contains("HUTANG AWAL:"));
    assert!(text.contains("JUMLAH BAYAR:"));
    assert!(text.contains("SISA PIUTANG:"));
    assert!(text.contains("Kasir: Bambang"));
    assert!(text.contains("Catatan: Cicilan ke-1"));
    assert!(text.contains("bukti pembayaran yang sah"));
}

#[test]
fn an_under_tot_tender_prints_a_balance_due_line() {
    // RECEIPT-UNVERIFIED-PAYMENTS-01: a 47 000 bill tendered with 40 000 used
    // to print a paid-looking receipt (TOTAL then CASH, nothing else).
    let mut r = sample_receipt();
    r.total = idr_money(47_000);
    r.subtotal = idr_money(47_000);
    r.tax = None;
    r.payments = vec![PaymentInfo::new("CASH", idr_money(40_000), None)];
    r.balance_due = Some(idr_money(7_000));

    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).to_string();
    assert!(
        text.contains("BALANCE DUE"),
        "an under-total tender must say what is still owed:\n{text}"
    );
    assert!(text.contains('7'), "the marker carries the amount:\n{text}");

    // A settled receipt prints no marker.
    r.balance_due = None;
    let settled = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).to_string();
    assert!(!settled.contains("BALANCE DUE"));
}

#[test]
fn a_reprint_stamp_and_unavailable_tenders_note_print_on_paper() {
    // REPRINT-FABRICATES-TENDER-01 / ADR-74 D2: a reprint whose tender
    // breakdown cannot be proved carries the stamp and the unavailable
    // line instead of a fabricated tender row. The note wraps on narrow
    // (58 mm / 32-cell) paper rather than overflowing or truncating.
    let mut r = sample_receipt();
    r.payments = Vec::new();
    r.reprint_stamp = Some("CETAK ULANG".into());
    r.tenders_unavailable_note = Some("Rincian pembayaran tidak tersedia pada salinan ini".into());

    let narrow = ReceiptConfig {
        paper_width: PaperWidth::Narrow,
        ..default_config()
    };
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &narrow)).to_string();
    assert!(text.contains("CETAK ULANG"), "stamp missing:\n{text}");
    for word in ["Rincian", "pembayaran", "tidak", "tersedia", "salinan"] {
        assert!(text.contains(word), "note word {word} missing:\n{text}");
    }
    // Visible width only: ESC/POS command bytes ride on the same lines.
    for line in text.lines() {
        let mut visible = String::default();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' || c == '\u{1d}' {
                // Command byte plus its parameter byte(s) are not cells.
                let _ = chars.next();
                let _ = chars.next();
            } else if !c.is_control() {
                visible.push(c);
            }
        }
        assert!(
            cell_width(&visible) <= 32,
            "line overflows narrow paper: {visible:?}"
        );
    }

    // An original receipt (no stamp, no note) prints neither.
    let original =
        String::from_utf8_lossy(&format_sales_receipt(&sample_receipt(), &narrow)).to_string();
    assert!(!original.contains("CETAK ULANG"));
    assert!(!original.contains("Rincian pembayaran"));
}

#[test]
fn right_line_fills_a_line_that_exactly_fits_without_overflowing() {
    // A totals line whose label and value together are exactly the page
    // width leaves no cell for a separator. The old branch emitted one
    // anyway, so the line measured width+1 and a 32-cell printer wrapped
    // the amount onto a line of its own. The overflow branch keeps its
    // separator (pinned by right_line_overflows_gracefully_when_nothing_fits);
    // this is the exact-fit arm.
    let label = "TOTAL:";
    let value = "9".repeat(32 - label.len());
    let line = right_line(label, &value, 32);
    assert_eq!(cell_width(&line), 32, "{line:?} overflowed the page");
    assert!(line.ends_with(&value), "{line:?} lost the amount");
    assert!(line.starts_with(label), "{line:?} lost the label");
}

#[test]
fn right_line_exact_fit_holds_for_a_narrow_page() {
    // 16-cell page (58 mm at 12 cpi is usually 32; a few BLE printers expose
    // 16 in their profile). Same arm, different arithmetic.
    let line = right_line("DUE:", "Rp 1.234.567", 16);
    assert_eq!(cell_width(&line), 16, "{line:?} overflowed a 16-cell page");
}

#[test]
fn receipt_neutralises_control_bytes_in_user_text() {
    // A catalogue name is caller data. ESC/POS commands are built from control
    // bytes, so a name carrying `GS V 0` (cut) or a newline must not reach the
    // buffer verbatim — RECEIPT-USER-TEXT-INJECTS-ESC-POS-01.
    let mut receipt = sample_receipt();
    receipt.items[0].name = "Tea\x1d\x56\x00\nLatte".to_string();
    let bytes = format_sales_receipt(&receipt, &default_config());

    let cut_commands = bytes.windows(2).filter(|w| **w == [0x1d, 0x56]).count();
    assert_eq!(
        cut_commands,
        1,
        "the receipt should contain exactly its own cut command; the name injected \
         {extra}",
        extra = cut_commands - 1
    );
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("TeaVLatte"),
        "the name's visible characters should survive sanitisation: {text}"
    );
    // The stream legitimately carries ESC/POS commands (0x1B, the real cut), so the
    // check above is scoped to the name's own sequence rather than "no controls".
    assert!(
        text.contains("TeaVLatte"),
        "the visible characters of the name survive"
    );
}

#[test]
fn a_discounted_tipped_receipt_prints_the_rows_that_reach_its_total() {
    // RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01 / RECEIPT-TIP-SERVICE-ROW-ABSENT-01:
    // the paper printed SUBTOTAL / TAX / TOTAL only, so a discounted, tipped or
    // service-charged sale handed the customer a slip whose printed rows could not
    // add up to its own TOTAL. Each adjustment now has its row, in the order a till
    // receipt uses: SUBTOTAL, DISCOUNT, TAX, SERVICE, TIP, TOTAL.
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let mut r = sample_receipt();
    // 10.00 - 1.00 discount + 0.90 tax + 0.50 service + 0.40 tip = 10.80.
    r.subtotal = usd_money(1000);
    r.discount = Some(usd_money(100));
    r.tax = Some(usd_money(90));
    r.service_charge = Some(usd_money(50));
    r.tip = Some(usd_money(40));
    r.total = usd_money(1080);

    let data = String::from_utf8_lossy(&format_sales_receipt(&r, &cfg)).into_owned();

    assert!(
        data.contains("DISCOUNT:"),
        "the discount row is missing:\n{data}"
    );
    assert!(
        data.contains("-$1.00"),
        "the discount must print as a negative amount:\n{data}"
    );
    assert!(
        data.contains("SERVICE:"),
        "the service-charge row is missing:\n{data}"
    );
    assert!(data.contains("TIP:"), "the tip row is missing:\n{data}");

    // Position matters: a row printed after TOTAL cannot be part of the sum the
    // customer is checking.
    let pos = |needle: &str| {
        data.find(needle)
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    assert!(pos("SUBTOTAL:") < pos("DISCOUNT:"));
    assert!(pos("DISCOUNT:") < pos("TAX:"));
    assert!(pos("TAX:") < pos("SERVICE:"));
    assert!(pos("SERVICE:") < pos("TIP:"));
    // `TOTAL:` is a SUBSTRING of `SUBTOTAL:`, so the first hit is not the total
    // row — the last one is (the payment section below only prints methods).
    assert!(pos("TIP:") < data.rfind("TOTAL:").expect("the total row is missing"));
}

#[test]
fn a_receipt_without_adjustments_prints_no_empty_rows() {
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let data = String::from_utf8_lossy(&format_sales_receipt(&sample_receipt(), &cfg)).into_owned();
    assert!(!data.contains("DISCOUNT:"));
    assert!(!data.contains("SERVICE:"));
    assert!(!data.contains("TIP:"));
}

#[test]
fn a_kitchen_chit_prints_no_prices_and_no_totals() {
    // KITCHEN-CHIT-PRINTS-ZERO-PRICES-01 (round 98): the UI sends a kitchen chit with
    // unit_price / total_price / subtotal / total all zero on purpose (a kitchen ticket
    // is not a bill), and the formatter printed every one of them. A 32-column ticket
    // therefore read `2x @ Rp 0` under each item and closed with `SUBTOTAL: Rp 0` /
    // `TOTAL: Rp 0` - money nobody owes on a document that is not a receipt. The kind
    // travels in document_kind (both shells already use it to pick the kitchen/bar
    // printer), so the formatter can honour it instead of printing the zeroes.
    let cfg = ReceiptConfig {
        show_currency: true,
        // Explicit even though a production ticket now prints its table regardless of
        // this flag: this case is about the money lines, and
        // a_kitchen_chit_names_its_table_even_when_receipts_hide_it covers the flag.
        show_table_number: true,
        ..default_config()
    };
    let mut r = sample_receipt();
    r.document_kind = Some("kitchen".into());
    r.table_number = Some("T4".into());
    r.items = vec![LineItem {
        name: "Nasi Goreng".into(),
        quantity: 2,
        unit_price: idr_money(0),
        total_price: idr_money(0),
        tax_amount: None,
        note: Some("pedas".into()),
    }];
    r.subtotal = idr_money(0);
    r.discount = None;
    r.service_charge = None;
    r.tip = None;
    r.tax = None;
    r.total = idr_money(0);
    r.payments = vec![];

    let data = String::from_utf8_lossy(&format_sales_receipt(&r, &cfg)).into_owned();

    // What the kitchen needs is still there.
    assert!(
        data.contains("Nasi Goreng"),
        "the item name is missing:\n{data}"
    );
    assert!(data.contains("pedas"), "the line note is missing:\n{data}");
    assert!(data.contains("T4"), "the table number is missing:\n{data}");

    // What it must not carry: a price, a subtotal, a total.
    assert!(
        !data.contains(" @ "),
        "a kitchen chit must not price its lines:\n{data}"
    );
    assert!(
        !data.contains("SUBTOTAL:"),
        "a kitchen chit must not print a subtotal:\n{data}"
    );
    assert!(
        !data.contains("TOTAL:"),
        "a kitchen chit must not print a total:\n{data}"
    );
}

#[test]
fn a_bar_chit_prints_no_prices_and_no_totals() {
    // The bar is the same document shape as the kitchen (buildKitchenChitReceipt,
    // documentKind "bar"), so it is graded separately rather than assumed to follow.
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let mut r = sample_receipt();
    r.document_kind = Some("bar".into());
    r.items = vec![LineItem {
        name: "Es Teh".into(),
        quantity: 1,
        unit_price: idr_money(0),
        total_price: idr_money(0),
        tax_amount: None,
        note: None,
    }];
    r.subtotal = idr_money(0);
    r.total = idr_money(0);
    r.payments = vec![];

    let data = String::from_utf8_lossy(&format_sales_receipt(&r, &cfg)).into_owned();
    assert!(
        data.contains("Es Teh"),
        "the drink name is missing:\n{data}"
    );
    assert!(
        !data.contains("SUBTOTAL:"),
        "a bar chit must not print a subtotal:\n{data}"
    );
    assert!(
        !data.contains("TOTAL:"),
        "a bar chit must not print a total:\n{data}"
    );
}

#[test]
fn a_kitchen_chit_names_its_table_even_when_receipts_hide_it() {
    // KITCHEN-CHIT-TABLE-SETTING-01 (round 99): `show_table_number` is a RECEIPT
    // layout option ("Show table number" under Receipt format, settings.ftl:1108)
    // and it DEFAULTS TO FALSE - ReceiptConfig::default at receipt.rs:207, the bridge's
    // unwrap_or(false) at crates/kasirmu-bridge/src/hardware.rs:488, pinned by
    // crates/kasirmu-bridge/src/settings_tests.rs:47. The table
    // line honoured it for every document, so a restaurant on shipped defaults sent
    // kitchen and bar tickets that named their items and no table, with nothing for the
    // pass to route by. A production ticket has no privacy to protect: its only job is
    // to say what to make and where it goes.
    let cfg = default_config();
    assert!(
        !cfg.show_table_number,
        "this case is only meaningful while the flag defaults to false"
    );
    let mut r = sample_receipt();
    r.document_kind = Some("kitchen".into());
    r.table_number = Some("T4".into());

    let data = String::from_utf8_lossy(&format_sales_receipt(&r, &cfg)).into_owned();
    assert!(
        data.contains("Table: T4"),
        "a kitchen ticket must name its table even when receipts hide theirs:\n{data}"
    );
}

#[test]
fn a_customer_receipt_still_honours_the_table_number_flag() {
    // The other half of KITCHEN-CHIT-TABLE-SETTING-01: the flag keeps its meaning on
    // customer paper, where the table number is a privacy choice rather than routing.
    let mut r = sample_receipt();
    r.table_number = Some("T4".into());

    let hidden = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert!(
        !hidden.contains("Table: T4"),
        "a receipt must still hide the table when the store asked it to:\n{hidden}"
    );

    let shown = ReceiptConfig {
        show_table_number: true,
        ..default_config()
    };
    let visible = String::from_utf8_lossy(&format_sales_receipt(&r, &shown)).into_owned();
    assert!(
        visible.contains("Table: T4"),
        "a receipt must print the table when the store asked it to:\n{visible}"
    );
}

// ── HAL-2: grouping vs no-decimal rounding, blank identity fields ──

#[test]
fn hal2_grouped_no_decimal_rounds_through_the_separator() {
    // Grouping was applied to the major part BEFORE the no-decimal rounding
    // increment, so the increment carried through the separator character
    // itself: USD 1999.50 with comma grouping printed "1-,000" (the comma
    // incremented to '-'), and the round-down arm re-grouped an already
    // grouped string into "1,,999".
    let comma = ReceiptConfig {
        show_currency: true,
        decimal_separator: DecimalSeparator::None,
        grouping: ThousandSeparator::Comma,
        ..default_config()
    };
    assert_eq!(format_money(&usd_money(199_950), &comma), "$2,000");
    assert_eq!(format_money(&usd_money(199_949), &comma), "$1,999");
    assert_eq!(format_money(&usd_money(99_950), &comma), "$1,000");
    assert_eq!(format_money(&usd_money(1_999_950), &comma), "$20,000");
    assert_eq!(format_money(&usd_money(-199_950), &comma), "-$2,000");

    let dot = ReceiptConfig {
        grouping: ThousandSeparator::Dot,
        ..comma.clone()
    };
    assert_eq!(format_money(&usd_money(199_950), &dot), "$2.000");
    assert_eq!(format_money(&usd_money(199_949), &dot), "$1.999");

    let space = ReceiptConfig {
        grouping: ThousandSeparator::Space,
        ..comma
    };
    assert_eq!(format_money(&usd_money(199_950), &space), "$2 000");
    assert_eq!(format_money(&usd_money(199_949), &space), "$1 999");
}

#[test]
fn hal2_blank_identity_fields_print_like_absent_ones() {
    // A settings row saved blank arrives as Some("") / Some("   "), not None.
    // It used to print "NPWP: ", a right-aligned "Table: ", "Customer: ", a
    // footer separator over an empty line, and a QR code encoding spaces.
    let mut blank = sample_receipt();
    blank.store.tax_id = Some("   ".into());
    blank.store.tax_id_label = Some("NPWP".into());
    blank.faktur_pajak = Some(" ".into());
    blank.table_number = Some("  ".into());
    blank.customer_name = Some(String::default());
    let blank_cfg = ReceiptConfig {
        show_table_number: true,
        footer: Some("   ".into()),
        payment_link_template: Some("   ".into()),
        ..default_config()
    };

    let mut absent = blank.clone();
    absent.store.tax_id = None;
    absent.faktur_pajak = None;
    absent.table_number = None;
    absent.customer_name = None;
    let absent_cfg = ReceiptConfig {
        show_table_number: true,
        ..default_config()
    };

    assert_eq!(
        format_sales_receipt(&blank, &blank_cfg),
        format_sales_receipt(&absent, &absent_cfg),
        "blank Some(..) identity fields must print exactly like None"
    );
}

#[test]
fn hal2_padded_identity_fields_print_trimmed() {
    let mut r = sample_receipt();
    r.store.tax_id = Some(" 12-3456789 ".into());
    r.store.tax_id_label = Some("   ".into());
    r.table_number = Some(" T5 ".into());
    r.customer_name = Some(" Budi ".into());
    let cfg = ReceiptConfig {
        show_table_number: true,
        footer: Some(" Thanks ".into()),
        payment_link_template: Some(" https://pay.example.com/{receipt} ".into()),
        ..default_config()
    };
    let data = format_sales_receipt(&r, &cfg);
    let text = String::from_utf8_lossy(&data);
    // A blank label falls back to the default rather than printing ": 12-…".
    assert!(text.contains("Tax ID: 12-3456789"), "{text}");
    assert!(text.contains("Table: T5"), "{text}");
    assert!(text.contains("Customer: Budi"), "{text}");
    assert!(text.contains("Thanks"), "{text}");
    // The QR payload is the link, not the link wrapped in spaces.
    let url = b"https://pay.example.com/REC-001";
    assert!(data.windows(url.len()).any(|w| w == url), "{text}");
    assert!(
        !data
            .windows(url.len() + 2)
            .any(|w| w[0] == b' ' && &w[1..=url.len()] == url),
        "QR payload must not carry the template's padding spaces"
    );
}

#[test]
fn hal2_blank_payment_and_credit_optionals_print_nothing() {
    let mut blank = sample_receipt();
    blank.payments = vec![
        PaymentInfo::new("PAY_LATER", usd_money(1320), None)
            .with_card_details(Some(" ".into()), Some(String::default())),
    ];
    blank.credit_terms = Some(CreditTermsInfo {
        customer_name: "Budi".into(),
        customer_phone: Some("  ".into()),
        due_date: Some(String::default()),
        outstanding_balance: None,
    });
    let mut absent = blank.clone();
    absent.payments = vec![PaymentInfo::new("PAY_LATER", usd_money(1320), None)];
    absent.credit_terms = Some(CreditTermsInfo {
        customer_name: "Budi".into(),
        customer_phone: None,
        due_date: None,
        outstanding_balance: None,
    });
    assert_eq!(
        format_sales_receipt(&blank, &default_config()),
        format_sales_receipt(&absent, &default_config()),
        "blank card/reference/phone/due-date must print exactly like None"
    );
}

#[test]
fn hal2_blank_receipt_number_prints_no_barcode() {
    let mut r = sample_receipt();
    r.receipt_number = "   ".into();
    let enabled = ReceiptConfig {
        barcode_enabled: true,
        ..default_config()
    };
    assert_eq!(
        format_sales_receipt(&r, &enabled),
        format_sales_receipt(&r, &default_config()),
        "a blank receipt number has nothing to encode"
    );
}

#[test]
fn hal2_blank_slip_optionals_print_like_absent_ones() {
    let store = StoreInfo {
        name: "Warung Kopi Mantap".into(),
        address: "Jl. Sudirman 45, Jakarta".into(),
        tax_id: Some("  ".into()),
        tax_id_label: Some("NPWP".into()),
    };
    let blank_edc = crate::EdcSettlementResult {
        success: true,
        batch_number: Some(" ".into()),
        transaction_count: 14,
        total_amount: None,
        message: "   ".into(),
    };
    let absent_edc = crate::EdcSettlementResult {
        success: true,
        batch_number: None,
        transaction_count: 14,
        total_amount: None,
        message: String::default(),
    };
    assert_eq!(
        format_edc_settlement_slip(
            &blank_edc,
            &store,
            "EDC-T1",
            "2026-10-07",
            &default_config()
        ),
        format_edc_settlement_slip(
            &absent_edc,
            &store,
            "EDC-T1",
            "2026-10-07",
            &default_config()
        ),
        "blank EDC batch/message/tax-id must print exactly like absent"
    );

    let blank_kasbon = KasbonSettlementReceipt {
        store: store.clone(),
        date: "2026-10-21 15:30".into(),
        settlement_number: "PAY-REC-001".into(),
        customer_name: "Ahmad Wijaya".into(),
        customer_phone: Some(" ".into()),
        receivable_reference: Some(String::default()),
        payment_method: "cash".into(),
        previous_balance: idr_money(150_000),
        amount_paid: idr_money(100_000),
        remaining_balance: idr_money(50_000),
        cashier_name: Some("  ".into()),
        note: Some(" ".into()),
    };
    let absent_kasbon = KasbonSettlementReceipt {
        customer_phone: None,
        receivable_reference: None,
        cashier_name: None,
        note: None,
        ..blank_kasbon.clone()
    };
    assert_eq!(
        format_kasbon_settlement_slip(&blank_kasbon, &default_config()),
        format_kasbon_settlement_slip(&absent_kasbon, &default_config()),
        "blank kasbon optionals must print exactly like None"
    );
}

// ── RECEIPT-BOUNDS: wrap recursion + pre-builder caps ────
//
// A crafted product name / note arriving via sync or import must not be
// able to overflow the stack in `wrap_text` or make the builder allocate
// and print an unbounded receipt. Oversize input is refused whole with a
// short refusal slip: truncating the item list would print a TOTAL the
// visible lines do not reach, and this API returns `Vec<u8>`, so there is
// no error channel to refuse through.

#[test]
fn wrap_text_long_unbroken_word_does_not_recurse() {
    // 320_000 unbroken cells at width 32 is 10_000 hard-split chunks. The
    // recursive implementation needed one stack frame (plus a fresh copy
    // of the remainder) per chunk; on a deliberately small stack that
    // aborts the process. The iterative one must produce the exact same
    // chunks from heap state alone.
    let word = "a".repeat(320_000);
    let expected = word.clone();
    let lines = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || wrap_text(&word, 32))
        .expect("spawn wrap thread")
        .join()
        .expect("wrap thread must not panic");
    assert_eq!(lines.len(), 10_000);
    assert!(lines.iter().all(|line| line.chars().count() == 32));
    assert_eq!(lines.concat(), expected);
}

#[test]
fn wrap_text_preserves_existing_wrapping() {
    assert_eq!(wrap_text("hello world foo", 5), ["hello", "world", "foo"]);
    // A hard-split remainder stands on its own line; it does not merge
    // with the following word (the pre-existing recursive semantics).
    let long = format!("{} tail", "a".repeat(35));
    assert_eq!(
        wrap_text(&long, 32),
        ["a".repeat(32), "aaa".to_string(), "tail".to_string()]
    );
    // Multi-byte characters split on char boundaries, counted as cells.
    let accented = "é".repeat(70);
    let lines = wrap_text(&accented, 32);
    assert_eq!(
        lines.iter().map(|l| l.chars().count()).collect::<Vec<_>>(),
        [32, 32, 6]
    );
    assert_eq!(lines.concat(), accented);
    assert_eq!(wrap_text("", 32), [] as [std::string::String; 0]);
    assert_eq!(wrap_text("   ", 32), [] as [std::string::String; 0]);
}

fn assert_refused(data: &[u8], what: &str) {
    let text = String::from_utf8_lossy(data);
    assert!(
        text.contains("TOO LARGE"),
        "{what} must be refused with a refusal slip, got {} bytes",
        data.len()
    );
    assert!(
        data.len() < 1024,
        "{what} refusal must stay bounded, got {} bytes",
        data.len()
    );
    assert!(
        !text.contains("TOTAL:"),
        "{what} refusal must not print a total the lines do not reach"
    );
}

#[test]
fn receipt_with_100k_items_is_refused_before_building() {
    let mut r = sample_receipt();
    let item = r.items[0].clone();
    r.items = vec![item; 100_000];
    let data = format_sales_receipt(&r, &default_config());
    assert_refused(&data, "100k-item receipt");
    assert!(!String::from_utf8_lossy(&data).contains("Milk"));
}

#[test]
fn receipt_with_megabyte_note_is_refused() {
    let mut r = sample_receipt();
    r.items[0].note = Some("x".repeat(1_000_000));
    assert_refused(
        &format_sales_receipt(&r, &default_config()),
        "megabyte item note",
    );

    // The tenders-unavailable note is the wrap_text path: a megabyte
    // unbroken word there must refuse, not recurse.
    let mut r = sample_receipt();
    r.tenders_unavailable_note = Some("y".repeat(1_000_000));
    assert_refused(
        &format_sales_receipt(&r, &default_config()),
        "megabyte tenders note",
    );
}

#[test]
fn receipt_total_input_cap_refuses_many_large_fields() {
    // Each note is under the per-field cap and the item count is modest,
    // but together they exceed the total input budget.
    let mut r = sample_receipt();
    let mut item = r.items[0].clone();
    item.note = Some("n".repeat(4_000));
    r.items = vec![item; 200];
    assert_refused(
        &format_sales_receipt(&r, &default_config()),
        "200 items with 4k notes",
    );
}

#[test]
fn receipt_with_many_payments_is_refused() {
    let mut r = sample_receipt();
    let payment = r.payments[0].clone();
    r.payments = vec![payment; 10_000];
    assert_refused(
        &format_sales_receipt(&r, &default_config()),
        "10k-payment receipt",
    );
}

#[test]
fn receipt_qr_template_expansion_is_refused() {
    // Placeholder substitution multiplies: a template full of {receipt}
    // against a long receipt number must refuse before the substituted
    // string is built, not after the QR clamp.
    let mut r = sample_receipt();
    r.receipt_number = "R".repeat(1_000);
    let cfg = ReceiptConfig {
        payment_link_template: Some("{receipt}".repeat(10_000)),
        ..default_config()
    };
    assert_refused(&format_sales_receipt(&r, &cfg), "QR template expansion");
}

#[test]
fn large_but_legitimate_receipt_still_prints_in_full() {
    let mut r = sample_receipt();
    let base = r.items[0].clone();
    r.items = (0..500)
        .map(|i| LineItem {
            name: format!("Item{i}"),
            note: Some("less ice, extra shot".into()),
            ..base.clone()
        })
        .collect();
    let data = format_sales_receipt(&r, &default_config());
    let text = String::from_utf8_lossy(&data);
    assert!(!text.contains("TOO LARGE"), "500-item receipt must print");
    assert!(
        text.contains("Item499"),
        "last item must print: {text:.200}"
    );
    assert!(text.contains("TOTAL:"));
}

#[test]
fn oversize_edc_and_kasbon_slips_are_refused() {
    let store = sample_receipt().store;
    let settlement = crate::EdcSettlementResult {
        success: true,
        batch_number: None,
        transaction_count: 1,
        total_amount: None,
        message: "m".repeat(1_000_000),
    };
    assert_refused(
        &format_edc_settlement_slip(
            &settlement,
            &store,
            "EDC-T1",
            "2026-10-07",
            &default_config(),
        ),
        "megabyte EDC message",
    );

    let slip = KasbonSettlementReceipt {
        store,
        date: "2026-10-21".into(),
        settlement_number: "PAY-REC-001".into(),
        customer_name: "Ahmad Wijaya".into(),
        customer_phone: None,
        receivable_reference: None,
        payment_method: "cash".into(),
        previous_balance: idr_money(150_000),
        amount_paid: idr_money(100_000),
        remaining_balance: idr_money(50_000),
        cashier_name: None,
        note: Some("k".repeat(1_000_000)),
    };
    assert_refused(
        &format_kasbon_settlement_slip(&slip, &default_config()),
        "megabyte kasbon note",
    );
}

#[test]
fn receipt_qr_substitution_over_cap_skips_qr_but_prints_receipt() {
    // Template and receipt number are each within the per-field cap, but
    // substitution would build a ~400k string only for the QR clamp to
    // cut it to 65_532. The QR is skipped whole (a clamped QR cannot
    // scan); the receipt itself still prints.
    let mut r = sample_receipt();
    r.receipt_number = "R".repeat(1_000);
    let cfg = ReceiptConfig {
        payment_link_template: Some("{receipt}".repeat(400)),
        ..default_config()
    };
    let data = format_sales_receipt(&r, &cfg);
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("TOTAL:"), "receipt must still print");
    assert!(
        data.len() < 8192,
        "output must stay bounded, got {} bytes",
        data.len()
    );
    assert!(
        !data.windows(3).any(|w| w == [0x1D, 0x28, 0x6B]),
        "no QR command may be emitted for an over-cap substitution"
    );
}

#[test]
fn pay_later_without_credit_terms_still_prints_the_kasbon_nota() {
    // The bridge normally builds credit_terms for a pay_later tender, but
    // the receipt builder is also reachable without them. The customer
    // copy of a debt sale must still be a nota piutang with a signature
    // line -- never a paid-looking receipt -- and a blank customer name
    // must not print an empty Pelanggan line.
    let mut r = sample_receipt();
    r.customer_name = Some("Budi Santoso".into());
    r.payments = vec![PaymentInfo::new("pay_later", usd_money(1320), None)];
    r.credit_terms = None;
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).to_string();
    assert!(text.contains("NOTA PIUTANG / KASBON"), "{text}");
    assert!(text.contains("Pelanggan   : Budi Santoso"), "{text}");
    assert!(text.contains("Tanda Tangan Pelanggan:"), "{text}");
    assert!(text.contains("(........................)"), "{text}");

    r.customer_name = Some("   ".into());
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).to_string();
    assert!(text.contains("NOTA PIUTANG / KASBON"), "{text}");
    assert!(
        !text.contains("Pelanggan   :"),
        "blank name prints no line: {text}"
    );
    assert!(text.contains("Tanda Tangan Pelanggan:"), "{text}");

    // A settled cash receipt is not a debt nota.
    r.payments = vec![PaymentInfo::new("CASH", usd_money(1320), None)];
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).to_string();
    assert!(!text.contains("NOTA PIUTANG"), "{text}");
}

#[test]
fn format_money_prints_each_table_currency_symbol_not_a_dollar() {
    // The receipt is the document the customer keeps: a GBP/JPY/MYR/PHP/
    // THB/KRW/BRL store must see its own symbol, and a code outside the
    // table prints the code itself -- never a borrowed dollar sign.
    let cfg = ReceiptConfig {
        show_currency: true,
        ..default_config()
    };
    let money = |code: &str, minor: i64| Money {
        minor_units: minor,
        currency: code.parse::<Currency>().unwrap(),
    };
    for (code, minor, expected) in [
        ("GBP", 1550, "\u{00a3}15.50"),
        ("JPY", 1500, "\u{00a5}1500"),
        ("MYR", 1550, "RM15.50"),
        ("PHP", 1550, "\u{20b1}15.50"),
        ("THB", 1550, "\u{0e3f}15.50"),
        ("KRW", 1500, "\u{20a9}1500"),
        ("BRL", 1550, "R$15.50"),
        ("CHF", 1550, "CHF15.50"),
    ] {
        assert_eq!(
            format_money(&money(code, minor), &cfg),
            expected,
            "{code} receipt prefix"
        );
    }
}

// ── Mutation-survivor pins (Coding Agent #3, 2026-12-29) ──
// Manual mutants that the suite above did not kill; each assertion
// below is the exact behaviour/bytes the mutant changed.

#[test]
fn truncate_at_two_cells_keeps_one_character_plus_ellipsis() {
    assert_eq!(truncate("abc", 2), "a\u{2026}");
    assert_eq!(truncate("abc", 1), "\u{2026}");
    assert_eq!(truncate("ab", 2), "ab");
}

#[test]
fn zero_discount_service_and_tip_print_no_rows() {
    // Some(0) is "no adjustment", like None: a DISCOUNT:/SERVICE:/TIP:
    // row reading 0.00 would be an empty row on the customer copy.
    let mut r = sample_receipt();
    r.discount = Some(usd_money(0));
    r.service_charge = Some(usd_money(0));
    r.tip = Some(usd_money(0));
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert!(!text.contains("DISCOUNT:"), "{text}");
    assert!(!text.contains("SERVICE:"), "{text}");
    assert!(!text.contains("TIP:"), "{text}");
}

#[test]
fn paper_widths_are_exactly_32_and_48_cells() {
    assert_eq!(PaperWidth::Narrow.chars(), 32);
    assert_eq!(PaperWidth::Standard.chars(), 48);
    for (paper, cells) in [(PaperWidth::Narrow, 32usize), (PaperWidth::Standard, 48)] {
        let cfg = ReceiptConfig {
            paper_width: paper,
            ..default_config()
        };
        let data = format_sales_receipt(&sample_receipt(), &cfg);
        let text = String::from_utf8_lossy(&data);
        let separator = text
            .lines()
            .map(strip_esc)
            .find(|line| line.contains('\u{2500}'))
            .expect("receipt has a separator line");
        assert_eq!(cell_width(&separator), cells, "separator spans the paper");
    }
}

#[test]
fn item_and_per_line_tax_rows_end_exactly_on_the_margin() {
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    let lines: Vec<String> = text.lines().map(strip_esc).collect();
    let item = lines
        .iter()
        .find(|line| line.contains("Milk 2%"))
        .expect("item row");
    assert_eq!(
        item,
        &format!(
            "Milk 2%{}1{}3.50{}3.50",
            " ".repeat(17),
            " ".repeat(7),
            " ".repeat(8)
        )
    );
    assert_eq!(cell_width(item), 48);
    let tax = lines
        .iter()
        .find(|line| line.contains("Tax:"))
        .expect("per-line tax row");
    assert_eq!(tax, &format!("{}Tax:   0.35", " ".repeat(37)));
    assert_eq!(cell_width(tax), 48);
}

#[test]
fn barcode_payload_is_the_hash_prefixed_receipt_number() {
    // The date line also prints "#REC-001" as text, so a bare
    // contains() cannot prove the barcode encodes it: pin the whole
    // GS k command, length byte included.
    let cfg = ReceiptConfig {
        barcode_enabled: true,
        ..default_config()
    };
    let data = format_sales_receipt(&sample_receipt(), &cfg);
    // n=10: the {B code-set selector plus the 8 receipt bytes.
    let mut command = vec![0x1D, 0x6B, 73, 10];
    command.extend_from_slice(b"{B#REC-001");
    assert!(
        data.windows(command.len()).any(|w| w == command.as_slice()),
        "GS k must encode #REC-001"
    );
}

#[test]
fn kasbon_slip_at_exactly_zero_remaining_prints_paid_off() {
    let slip = KasbonSettlementReceipt {
        store: StoreInfo {
            name: "Warung".into(),
            address: "Jl. Sudirman".into(),
            tax_id: None,
            tax_id_label: None,
        },
        date: "2026-10-21".into(),
        settlement_number: "PAY-1".into(),
        customer_name: "Ahmad".into(),
        customer_phone: None,
        receivable_reference: None,
        payment_method: "cash".into(),
        previous_balance: idr_money(50_000),
        amount_paid: idr_money(50_000),
        remaining_balance: idr_money(0),
        cashier_name: None,
        note: None,
    };
    let text = String::from_utf8_lossy(&format_kasbon_settlement_slip(&slip, &default_config()))
        .into_owned();
    assert!(text.contains("*** LUNAS / PAID OFF ***"), "{text}");
    let date_line = text
        .lines()
        .map(strip_esc)
        .find(|line| line.starts_with("2026-10-21"))
        .expect("kasbon date line");
    assert_eq!(cell_width(&date_line), 48, "{date_line:?}");
    assert!(date_line.ends_with("#PAY-1"), "{date_line:?}");

    let mut still_owed = slip.clone();
    still_owed.remaining_balance = idr_money(1);
    let text = String::from_utf8_lossy(&format_kasbon_settlement_slip(
        &still_owed,
        &default_config(),
    ))
    .into_owned();
    assert!(!text.contains("LUNAS"), "{text}");
}

#[test]
fn wrap_text_keeps_words_that_exactly_fill_the_line() {
    assert_eq!(wrap_text("hello world", 11), ["hello world"]);
    assert_eq!(wrap_text("aa bb cc", 5), ["aa bb", "cc"]);
}

#[test]
fn date_and_receipt_number_line_ends_exactly_on_the_margin() {
    // Every other right-aligned row (totals, table number) ends on the
    // paper margin; the date/#number line landed one cell short, so the
    // receipt number jagged against the separator above it.
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let text = String::from_utf8_lossy(&data);
    let line = text
        .lines()
        .map(strip_esc)
        .find(|line| line.starts_with("01 Jan 2026"))
        .expect("date line");
    assert_eq!(cell_width(&line), 48, "{line:?}");
    assert!(line.ends_with("#REC-001"), "{line:?}");
}

#[test]
fn production_ticket_kinds_match_case_insensitively_and_include_kot() {
    // Mutation survivors: dropping "kot" from the kind list, or matching
    // case-sensitively, both passed the suite. The kind crosses IPC as free
    // text, so " KITCHEN " from a shell must still suppress every price.
    for kind in ["kot", " KITCHEN ", "Bar"] {
        let mut r = sample_receipt();
        r.document_kind = Some(kind.into());
        let text =
            String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
        assert!(
            text.contains("QTY   ITEM"),
            "{kind:?} ticket header:\n{text}"
        );
        assert!(
            !text.contains("TOTAL:"),
            "{kind:?} must print no total:\n{text}"
        );
        assert!(
            !text.contains("SUBTOTAL:"),
            "{kind:?} must print no subtotal:\n{text}"
        );
    }
    // A customer document kind keeps its money blocks.
    let mut r = sample_receipt();
    r.document_kind = Some("invoice".into());
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert!(text.contains("TOTAL:"), "invoice keeps totals:\n{text}");
}

#[test]
fn qr_template_estimated_exactly_at_the_cap_still_prints() {
    // Mutation survivor: `estimated < MAX_QR_PAYLOAD_BYTES` passed, because
    // no test sat exactly on the estimate boundary. 16 placeholders against
    // a 3_840-byte receipt number plus 3_948 padding bytes estimates to
    // exactly 65_532, the largest QR payload the store command can carry.
    let mut r = sample_receipt();
    r.receipt_number = "R".repeat(3_840);
    let template = format!("{}{}", "{receipt}".repeat(16), "x".repeat(3_948));
    assert_eq!(template.len(), 4_092);
    let cfg = ReceiptConfig {
        payment_link_template: Some(template),
        ..default_config()
    };
    let data = format_sales_receipt(&r, &cfg);
    // Substituted payload is 16 * 3_840 + 3_948 = 65_388 bytes; the GS ( k
    // store header carries 65_388 + 3 = 0xFF6F as pL=0x6F, pH=0xFF.
    let header = [0x1D, 0x28, 0x6B, 0x6F, 0xFF, 0x31, 0x50, 0x30];
    assert!(
        data.windows(header.len()).any(|w| w == header),
        "a QR estimated exactly at the cap must print"
    );

    // One padding byte more estimates over the cap and the QR is skipped
    // whole, while the receipt itself still prints.
    let over = ReceiptConfig {
        payment_link_template: Some(format!("{}{}", "{receipt}".repeat(16), "x".repeat(3_949))),
        ..default_config()
    };
    let data = format_sales_receipt(&r, &over);
    assert!(
        !data.windows(3).any(|w| w == [0x1D, 0x28, 0x6B]),
        "an over-cap QR estimate must skip the QR whole"
    );
    assert!(String::from_utf8_lossy(&data).contains("TOTAL:"));
}

#[test]
fn receipt_at_exactly_the_item_cap_prints_and_one_more_is_refused() {
    // Mutation survivor: `items.len() >= MAX_RECEIPT_ITEMS` passed; the cap
    // is a maximum, not an exclusive bound.
    let mut r = sample_receipt();
    r.items = vec![r.items[0].clone(); MAX_RECEIPT_ITEMS];
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert_eq!(text.matches("Milk 2%").count(), MAX_RECEIPT_ITEMS);
    assert!(text.contains("TOTAL:"), "at-cap receipt prints in full");

    r.items.push(r.items[0].clone());
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert!(text.contains("DOCUMENT TOO LARGE TO PRINT"), "{text}");
    assert!(!text.contains("TOTAL:"), "refusal slip names no totals");
}

#[test]
fn receipt_at_exactly_the_payment_cap_prints_and_one_more_is_refused() {
    // Mutation survivor: `payments.len() >= MAX_RECEIPT_PAYMENTS` passed.
    let mut r = sample_receipt();
    r.payments = vec![PaymentInfo::new("CASH", usd_money(100), None); MAX_RECEIPT_PAYMENTS];
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert_eq!(text.matches("CASH").count(), MAX_RECEIPT_PAYMENTS);
    assert!(text.contains("TOTAL:"));

    r.payments
        .push(PaymentInfo::new("CASH", usd_money(100), None));
    let text = String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
    assert!(text.contains("DOCUMENT TOO LARGE TO PRINT"), "{text}");
}

#[test]
fn receipt_field_at_exactly_the_field_cap_prints_and_one_byte_more_is_refused() {
    // Mutation survivor: `field.len() >= MAX_RECEIPT_FIELD_BYTES` passed.
    let cfg = ReceiptConfig {
        footer: Some("f".repeat(MAX_RECEIPT_FIELD_BYTES)),
        ..default_config()
    };
    let text = String::from_utf8_lossy(&format_sales_receipt(&sample_receipt(), &cfg)).into_owned();
    assert!(
        text.contains(&"f".repeat(MAX_RECEIPT_FIELD_BYTES)),
        "an at-cap footer prints in full"
    );

    let over = ReceiptConfig {
        footer: Some("f".repeat(MAX_RECEIPT_FIELD_BYTES + 1)),
        ..default_config()
    };
    let text =
        String::from_utf8_lossy(&format_sales_receipt(&sample_receipt(), &over)).into_owned();
    assert!(text.contains("DOCUMENT TOO LARGE TO PRINT"), "{text}");
    assert!(!text.contains("TOTAL:"), "refusal slip names no totals");
}

#[test]
fn refusal_slip_and_receipt_end_with_feed_three_then_full_cut() {
    // Mutation survivor: the refusal slip feeding 2 lines instead of 3
    // passed. Both documents must clear the cutter the same way.
    let mut r = sample_receipt();
    r.items = vec![r.items[0].clone(); MAX_RECEIPT_ITEMS + 1];
    let refusal = format_sales_receipt(&r, &default_config());
    assert_eq!(
        &refusal[refusal.len() - 6..],
        &[0x1B, 0x64, 3, 0x1D, 0x56, 0x00],
        "refusal slip ends feed-3 + full cut"
    );
    let normal = format_sales_receipt(&sample_receipt(), &default_config());
    assert_eq!(
        &normal[normal.len() - 6..],
        &[0x1B, 0x64, 3, 0x1D, 0x56, 0x00],
        "sales receipt ends feed-3 + full cut"
    );
}

#[test]
fn centered_and_bold_centered_lines_restore_alignment_and_bold() {
    // Mutation survivors: dropping BOLD_OFF after a bold-centred line, or
    // dropping the ALIGN_LEFT restore after a centred line, both passed —
    // every following line would inherit bold/centred state on paper.
    let data = format_sales_receipt(&sample_receipt(), &default_config());
    let mut bold_center = vec![0x1B, 0x45, 0x01, 0x1B, 0x61, 0x01];
    bold_center.extend_from_slice(b"OZ MART");
    bold_center.extend_from_slice(&[0x0A, 0x1B, 0x61, 0x00, 0x1B, 0x45, 0x00]);
    assert!(
        data.windows(bold_center.len())
            .any(|w| w == bold_center.as_slice()),
        "store name is bold-centred, then left-aligned and unbolded"
    );
    let mut center = vec![0x1B, 0x61, 0x01];
    center.extend_from_slice(b"123 Main Street");
    center.extend_from_slice(&[0x0A, 0x1B, 0x61, 0x00]);
    assert!(
        data.windows(center.len()).any(|w| w == center.as_slice()),
        "address line is centred, then left alignment is restored"
    );
}

#[test]
fn kasbon_overpaid_remaining_balance_prints_paid_off() {
    // Mutation survivor: `remaining == 0` in place of `<= 0` passed. An
    // overpayment leaves a negative remaining balance and is still lunas.
    let slip = KasbonSettlementReceipt {
        store: StoreInfo {
            name: "Warung".into(),
            address: "Jl. Sudirman".into(),
            tax_id: None,
            tax_id_label: None,
        },
        date: "2026-10-21".into(),
        settlement_number: "PAY-2".into(),
        customer_name: "Ahmad".into(),
        customer_phone: None,
        receivable_reference: None,
        payment_method: "cash".into(),
        previous_balance: idr_money(50_000),
        amount_paid: idr_money(60_000),
        remaining_balance: idr_money(-10_000),
        cashier_name: None,
        note: None,
    };
    let text = String::from_utf8_lossy(&format_kasbon_settlement_slip(&slip, &default_config()))
        .into_owned();
    assert!(text.contains("*** LUNAS / PAID OFF ***"), "{text}");
}

#[test]
fn edc_slip_with_blank_message_emits_no_empty_centred_line() {
    // Mutation survivor: centring the message unconditionally passed the
    // blank-vs-absent equality pin, because both arms then centred an empty
    // string. The blank slip must contain no empty centred line at all.
    let store = StoreInfo {
        name: "Warung Kopi Mantap".into(),
        address: "Jl. Sudirman 45, Jakarta".into(),
        tax_id: None,
        tax_id_label: None,
    };
    let settlement = crate::EdcSettlementResult {
        success: true,
        batch_number: None,
        transaction_count: 14,
        total_amount: None,
        message: "   ".into(),
    };
    let data = format_edc_settlement_slip(
        &settlement,
        &store,
        "EDC-T1",
        "2026-10-07",
        &default_config(),
    );
    let empty_center = [0x1B, 0x61, 0x01, 0x0A, 0x1B, 0x61, 0x00];
    assert!(
        !data.windows(empty_center.len()).any(|w| w == empty_center),
        "a blank settlement message prints no line"
    );
}

#[test]
fn a_non_positive_balance_due_prints_no_balance_due_line() {
    // A settled (zero) or over-tendered (negative) balance_due arriving over
    // IPC must not print a bold BALANCE DUE marker: discount, service and
    // tip already guard on > 0 in this formatter, balance_due did not.
    for due in [0, -7_000] {
        let mut r = sample_receipt();
        r.balance_due = Some(idr_money(due));
        let text =
            String::from_utf8_lossy(&format_sales_receipt(&r, &default_config())).into_owned();
        assert!(
            !text.contains("BALANCE DUE"),
            "balance_due {due} must print no marker:\n{text}"
        );
    }
}

#[test]
fn truncate_to_zero_cells_returns_empty() {
    // The documented contract is at most `max` cells; max = 0 is reachable
    // when wide price/total columns squeeze the item-name column to zero,
    // and returning "…" there printed one cell over the budget.
    assert_eq!(truncate("Milk", 0), "");
    assert_eq!(truncate("", 0), "");
    assert_eq!(truncate("Milk", 1), "…");
}
