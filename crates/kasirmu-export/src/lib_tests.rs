use super::*;
use crate::test_support::FakeSettings;

#[test]
fn export_config_defaults() {
    let cfg = ExportConfig::default();
    assert_eq!(cfg.start_date, "2000-01-01");
    assert_eq!(cfg.end_date, "2099-12-31");
    assert_eq!(cfg.top_product_limit, 25);
    assert_eq!(cfg.low_stock_threshold, 10);
}

// ── Report schedule ────────────────────────────────────────────

#[test]
fn schedule_config_defaults() {
    let cfg = ReportScheduleConfig::default();
    assert!(!cfg.enabled);
    assert_eq!(cfg.cadence, "daily");
    assert_eq!(cfg.report_types.len(), 2);
    assert!(cfg.recipients.is_empty());
    assert_eq!(cfg.send_at_time, "08:00");
    assert_eq!(cfg.timezone, "UTC");
    assert_eq!(cfg.lookback_days, 1);
}

#[test]
fn schedule_save_and_load() {
    let s = FakeSettings::default();

    // Initially no schedule
    let loaded = get_report_schedule(&s).unwrap();
    assert!(loaded.is_none());

    // Save a schedule
    let cfg = ReportScheduleConfig {
        enabled: true,
        cadence: "weekly".to_string(),
        report_types: vec![
            "daily_revenue".to_string(),
            "top_products".to_string(),
            "hourly_heatmap".to_string(),
        ],
        recipients: vec!["owner@store.com".to_string()],
        send_at_time: "06:00".to_string(),
        timezone: "Asia/Jakarta".to_string(),
        lookback_days: 7,
    };
    save_report_schedule(&s, &cfg).unwrap();

    // Load and verify
    let loaded = get_report_schedule(&s).unwrap().unwrap();
    assert!(loaded.enabled);
    assert_eq!(loaded.cadence, "weekly");
    assert_eq!(loaded.report_types.len(), 3);
    assert_eq!(loaded.recipients, vec!["owner@store.com"]);
    assert_eq!(loaded.send_at_time, "06:00");
    assert_eq!(loaded.timezone, "Asia/Jakarta");
    assert_eq!(loaded.lookback_days, 7);
}

#[test]
fn schedule_serde_roundtrip() {
    let cfg = ReportScheduleConfig {
        enabled: true,
        cadence: "monthly".to_string(),
        report_types: vec!["daily_revenue".to_string()],
        recipients: vec!["a@b.com".to_string(), "c@d.com".to_string()],
        send_at_time: "09:00".to_string(),
        timezone: "America/New_York".to_string(),
        lookback_days: 30,
    };
    let json = serde_json::to_string(&cfg).unwrap();
    let back: ReportScheduleConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back.cadence, cfg.cadence);
    assert_eq!(back.recipients, cfg.recipients);
    assert_eq!(back.lookback_days, cfg.lookback_days);
}

#[test]
fn csv_export_top_products_lead_with_currency() {
    // REP-06: the SQL behind these files groups by currency, so a data row is
    // per currency. Without a `currency` cell a reader cannot tell 5,000 USD
    // from 5,000 IDR — the column must be the first cell of header and rows.
    let bundle = AnalyticsBundle {
        metadata: ExportMetadata {
            exported_at: "2026-01-01T00:00:00Z".to_string(),
            tenant_id: "t1".to_string(),
            store_name: "S1".to_string(),
            version: "test".to_string(),
        },
        daily_revenue: Vec::new(),
        weekly_revenue: Vec::new(),
        monthly_revenue: Vec::new(),
        top_products: vec![
            TopProductRow {
                currency: "USD".to_string(),
                product_id: "p-usd".to_string(),
                sku: "WIDGET-USD".to_string(),
                name: "Widget (USD)".to_string(),
                total_qty: 1,
                total_minor: 5000,
                cogs_minor: 2000,
                gross_profit_minor: 3000,
                gross_margin_percent: 60.0,
            },
            TopProductRow {
                currency: "IDR".to_string(),
                product_id: "p-idr".to_string(),
                sku: "WIDGET-IDR".to_string(),
                name: "Widget (IDR)".to_string(),
                total_qty: 3,
                total_minor: 5000,
                cogs_minor: 2000,
                gross_profit_minor: 3000,
                gross_margin_percent: 60.0,
            },
        ],
        hourly_heatmap: Vec::new(),
        category_breakdown: vec![CategoryBreakdownRow {
            currency: "USD".to_string(),
            category_id: None,
            category_name: "Coffee".to_string(),
            total_minor: 5000,
            sale_count: 1,
            percentage: 100.0,
        }],
        low_stock_alerts: Vec::new(),
        active_stock_alerts: Vec::new(),
        category_popularity: Vec::new(),
        category_forecast: Vec::new(),
    };

    let scratch = kasirmu_test_support::ScratchDir::new("oz-pos-test-csv-currency");
    let tmp = scratch.path();
    let files = write_analytics_bundle_csv(&bundle, tmp.to_str().unwrap()).unwrap();

    let path = files
        .iter()
        .find(|f| f.ends_with("top_products.csv"))
        .expect("top_products.csv must be written when top_products is non-empty");
    let contents = std::fs::read_to_string(path).unwrap();
    let header = contents.lines().next().unwrap_or_default();
    assert!(
        header.starts_with("currency,"),
        "top_products.csv header must lead with currency, got: {header}"
    );
    assert!(contents.contains("USD"), "USD row missing:\n{contents}");
    assert!(contents.contains("IDR"), "IDR row missing:\n{contents}");

    // The other two per-currency files gained the same leading column.
    let category_path = files
        .iter()
        .find(|f| f.ends_with("category_breakdown.csv"))
        .expect("category_breakdown.csv must be written");
    let category = std::fs::read_to_string(category_path).unwrap();
    assert!(
        category.starts_with("currency,"),
        "category_breakdown.csv must lead with currency, got: {category}"
    );
}

#[test]
fn csv_cell_escaping() {
    assert_eq!(csv_cell("hello"), "hello");
    assert_eq!(csv_cell("hello, world"), "\"hello, world\"");
    assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
}

// ── CSV escaping: formula injection + bare CR ──────────────────
//
// CLI-EXPORT-CSV-FORMULA-01 neutralised OWASP CSV formula injection in
// the CLI writer and the UI escapers (a cell starting with `=`, `+`,
// `-`, `@`, TAB or CR gets a leading `'`). The bundle writer below is
// the third CSV surface and wrote user-controlled names/SKUs raw, so a
// package-imported product named `=HYPERLINK(...)` evaluated as a
// formula when the bundle was opened in a spreadsheet. A bare CR
// mid-cell was also written unquoted, which record-splitting parsers
// read as a row break.

#[test]
fn csv_cell_neutralises_formula_leading_cells() {
    assert_eq!(csv_cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
    assert_eq!(csv_cell("+1"), "'+1");
    assert_eq!(csv_cell("-2"), "'-2");
    assert_eq!(csv_cell("@SUM(A1)"), "'@SUM(A1)");
    assert_eq!(csv_cell("\tfoo"), "'\tfoo");
    assert_eq!(csv_cell("plain"), "plain");
    assert_eq!(csv_cell(""), "");
}

#[test]
fn csv_cell_quotes_bare_carriage_return() {
    // Mid-cell CR: quoting is what keeps it inside the field.
    assert_eq!(csv_cell("a\rb"), "\"a\rb\"");
    // Leading CR is both neutralised and quoted.
    assert_eq!(csv_cell("\rfoo"), "\"'\rfoo\"");
    assert_eq!(csv_cell("a\nb"), "\"a\nb\"");
}

#[test]
fn csv_row_joins_escaped_cells() {
    let row = csv_row(["plain".to_string(), "a,b".to_string(), "=x".to_string()].into_iter());
    assert_eq!(row, "plain,\"a,b\",'=x");
    assert_eq!(csv_row(std::iter::empty::<String>()), "");
}

#[test]
fn write_csv_cell_matches_csv_cell() {
    for value in [
        "plain",
        "a,b",
        "say \"hi\"",
        "a\nb",
        "a\rb",
        "=formula",
        "-5",
        "",
    ] {
        let mut buf: Vec<u8> = Vec::new();
        write_csv_cell(&mut buf, value).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            csv_cell(value),
            "streaming and string escapers must agree on {value:?}"
        );
    }
}

#[test]
fn bundle_csv_neutralises_formula_product_name_end_to_end() {
    let mut bundle = empty_bundle();
    bundle.top_products.push(TopProductRow {
        currency: "IDR".to_string(),
        product_id: "p1".to_string(),
        sku: "=cmd".to_string(),
        name: "=HYPERLINK(\"https://example.invalid\")".to_string(),
        total_qty: 1,
        total_minor: -500,
        cogs_minor: 0,
        gross_profit_minor: -500,
        gross_margin_percent: 0.0,
    });
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-formula");
    let files = write_analytics_bundle_csv(&bundle, scratch.path().to_str().unwrap()).unwrap();
    let path = files
        .iter()
        .find(|f| f.ends_with("top_products.csv"))
        .unwrap();
    let contents = std::fs::read_to_string(path).unwrap();
    assert!(
        contents.contains("'=cmd"),
        "formula SKU must carry the neutralising prefix:\n{contents}"
    );
    assert!(
        contents.contains("\"'=HYPERLINK"),
        "formula name must be neutralised then quoted:\n{contents}"
    );
    // Negative totals take the same prefix the CLI/UI rule applies, so
    // the three CSV surfaces cannot disagree about a cell.
    assert!(
        contents.contains(",'-500\n"),
        "negative total must be neutralised like the CLI writer:\n{contents}"
    );
}

/// A bundle with metadata only — every report section empty.
fn empty_bundle() -> AnalyticsBundle {
    AnalyticsBundle {
        metadata: ExportMetadata {
            exported_at: "2026-01-01T00:00:00Z".to_string(),
            tenant_id: "t1".to_string(),
            store_name: "S1".to_string(),
            version: "test".to_string(),
        },
        daily_revenue: Vec::new(),
        weekly_revenue: Vec::new(),
        monthly_revenue: Vec::new(),
        top_products: Vec::new(),
        hourly_heatmap: Vec::new(),
        category_breakdown: Vec::new(),
        low_stock_alerts: Vec::new(),
        active_stock_alerts: Vec::new(),
        category_popularity: Vec::new(),
        category_forecast: Vec::new(),
    }
}
