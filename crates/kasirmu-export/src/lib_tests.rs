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
    assert_eq!(cfg.report_types, vec!["daily_revenue", "top_products"]);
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
    // Leading whitespace/control padding is trimmed by spreadsheets before
    // the formula check, so it must not smuggle a trigger past the prefix.
    assert_eq!(csv_cell(" =2+5"), "' =2+5");
    assert_eq!(csv_cell("\t=2+5"), "'\t=2+5");
    assert_eq!(csv_cell("|calc"), "'|calc");
    assert_eq!(csv_cell("%calc"), "'%calc");
    assert_eq!(csv_cell(" plain"), " plain");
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
fn csv_cell_padding_scan_and_delimiter_contract() {
    // The trigger scan skips whitespace AND control padding in any
    // order: a control char after a space must not hide the trigger
    // (mutation survivor: trimming whitespace only).
    assert_eq!(csv_cell(" \u{1}=2+5"), "' \u{1}=2+5");
    assert_eq!(csv_cell(" \t @SUM(A1)"), "' \t @SUM(A1)");
    // Any leading control char neutralises, not only TAB/CR.
    assert_eq!(csv_cell("\u{1}foo"), "'\u{1}foo");
    // Non-breaking space is whitespace padding too.
    assert_eq!(csv_cell("\u{a0}=2+5"), "'\u{a0}=2+5");
    // Padding without a trigger stays untouched.
    assert_eq!(csv_cell(" \u{1}plain"), " \u{1}plain");
    // Comma is the only delimiter: a semicolon neither quotes the
    // cell nor splits it (mutation survivor: quoting on ';').
    assert_eq!(csv_cell("a;b"), "a;b");
    assert_eq!(csv_cell(";"), ";");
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
        contents.contains(",1,'-500,p1,0,'-500,0.00\n"),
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

// ── Bundle CSV: every section, empty bundle, writer errors ─────

fn full_bundle() -> AnalyticsBundle {
    let mut bundle = empty_bundle();
    bundle.daily_revenue.push(DailyRevenueRow {
        date: "2026-01-02".to_string(),
        total_minor: 15000,
        currency: "IDR".to_string(),
        sale_count: 3,
        cogs_minor: 9000,
        gross_profit_minor: 6000,
        gross_margin_percent: 40.0,
        refund_minor: 0,
        net_revenue_minor: 15000,
    });
    bundle.weekly_revenue.push(WeeklyRevenueRow {
        week_start: "2025-12-29".to_string(),
        total_minor: 70000,
        currency: "IDR".to_string(),
        sale_count: 14,
        cogs_minor: 0,
        gross_profit_minor: 70000,
        gross_margin_percent: 100.0,
        refund_minor: 0,
        net_revenue_minor: 70000,
    });
    bundle.monthly_revenue.push(MonthlyRevenueRow {
        month: "2026-01".to_string(),
        total_minor: 300000,
        currency: "IDR".to_string(),
        sale_count: 60,
        cogs_minor: 0,
        gross_profit_minor: 300000,
        gross_margin_percent: 100.0,
        refund_minor: 0,
        net_revenue_minor: 300000,
    });
    bundle.top_products.push(TopProductRow {
        currency: "IDR".to_string(),
        product_id: "p1".to_string(),
        sku: "KOPI-01".to_string(),
        name: "Kopi, Tubruk".to_string(),
        total_qty: 10,
        total_minor: 50000,
        cogs_minor: 30000,
        gross_profit_minor: 20000,
        gross_margin_percent: 40.0,
    });
    bundle.hourly_heatmap.push(HourlyHeatmapRow {
        currency: "IDR".to_string(),
        day_of_week: 5,
        hour: 9,
        total_minor: 20000,
        sale_count: 4,
    });
    bundle.category_breakdown.push(CategoryBreakdownRow {
        currency: "IDR".to_string(),
        category_id: Some("c1".to_string()),
        category_name: "Minuman \"Segar\"".to_string(),
        total_minor: 50000,
        sale_count: 10,
        percentage: 33.333,
    });
    bundle.low_stock_alerts.push(LowStockAlert {
        product_id: "p2".to_string(),
        sku: "SUSU-01".to_string(),
        name: "Susu".to_string(),
        current_qty: 2,
        threshold: 10,
        currency: "IDR".to_string(),
        price_minor: 8000,
        cost_minor: 5000,
    });
    bundle.active_stock_alerts.push(StockAlertEvent {
        id: "ev1".to_string(),
        threshold_id: "th1".to_string(),
        product_id: "p2".to_string(),
        location_id: "loc1".to_string(),
        current_qty: 2,
        threshold: 10,
        status: "active".to_string(),
        triggered_at: "2026-01-02T01:00:00Z".to_string(),
        acknowledged_at: None,
        resolved_at: None,
        acknowledged_by: None,
        product_sku: "SUSU-01".to_string(),
        product_name: "Susu".to_string(),
    });
    bundle.category_popularity.push(CategoryPopularityRow {
        category_id: "c1".to_string(),
        category_name: Some("Minuman".to_string()),
        product_count: 4,
        mean_score: 0.5,
        catalog_ratio: 1.25,
        top_products: vec![
            CategoryTopProduct {
                sku: "KOPI-01".to_string(),
                name: "Kopi".to_string(),
                popularity_score: 0.9,
                rank: 1,
                percentile: 1.0,
            },
            CategoryTopProduct {
                sku: "TEH-01".to_string(),
                name: "Teh".to_string(),
                popularity_score: 0.1,
                rank: 2,
                percentile: 0.0,
            },
        ],
    });
    // Uncategorized row: no name, and no top products — the category
    // contributes no data rows but must not break the section.
    bundle.category_popularity.push(CategoryPopularityRow {
        category_id: String::default(),
        category_name: None,
        product_count: 1,
        mean_score: 0.0,
        catalog_ratio: 0.0,
        top_products: Vec::new(),
    });
    bundle.category_forecast.push(CategoryForecastRow {
        category_id: "c1".to_string(),
        category_name: Some("Minuman".to_string()),
        forecast_units: 42,
        trend_per_period: -1.5,
        recent_avg_units: 40.25,
    });
    bundle.category_forecast.push(CategoryForecastRow {
        category_id: String::default(),
        category_name: None,
        forecast_units: 0,
        trend_per_period: 0.0,
        recent_avg_units: 0.0,
    });
    bundle
}

fn read_exported(files: &[String], name: &str) -> String {
    let path = files
        .iter()
        .find(|f| f.ends_with(name))
        .unwrap_or_else(|| panic!("{name} must be written, got {files:?}"));
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn bundle_csv_writes_every_section_exactly() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-full");
    let files =
        write_analytics_bundle_csv(&full_bundle(), scratch.path().to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 11, "metadata + 10 sections: {files:?}");

    let metadata = read_exported(&files, "metadata.json");
    let parsed: serde_json::Value = serde_json::from_str(&metadata).unwrap();
    assert_eq!(parsed["tenant_id"], "t1");
    assert_eq!(parsed["store_name"], "S1");
    assert_eq!(parsed["version"], "test");
    assert_eq!(parsed["exported_at"], "2026-01-01T00:00:00Z");

    assert_eq!(
        read_exported(&files, "daily_revenue.csv"),
        "date,total_minor,currency,sale_count,cogs_minor,gross_profit_minor,\
         gross_margin_percent,refund_minor,net_revenue_minor\n\
         2026-01-02,15000,IDR,3,9000,6000,40.00,0,15000\n"
    );
    assert_eq!(
        read_exported(&files, "weekly_revenue.csv"),
        "week_start,total_minor,currency,sale_count,cogs_minor,gross_profit_minor,\
         gross_margin_percent,refund_minor,net_revenue_minor\n\
         2025-12-29,70000,IDR,14,0,70000,100.00,0,70000\n"
    );
    assert_eq!(
        read_exported(&files, "monthly_revenue.csv"),
        "month,total_minor,currency,sale_count,cogs_minor,gross_profit_minor,\
         gross_margin_percent,refund_minor,net_revenue_minor\n\
         2026-01,300000,IDR,60,0,300000,100.00,0,300000\n"
    );
    assert_eq!(
        read_exported(&files, "top_products.csv"),
        "currency,sku,name,total_qty,total_minor,product_id,cogs_minor,\
         gross_profit_minor,gross_margin_percent\n\
         IDR,KOPI-01,\"Kopi, Tubruk\",10,50000,p1,30000,20000,40.00\n"
    );
    assert_eq!(
        read_exported(&files, "hourly_heatmap.csv"),
        "currency,day_of_week,hour,total_minor,sale_count\nIDR,5,9,20000,4\n"
    );
    assert_eq!(
        read_exported(&files, "category_breakdown.csv"),
        "currency,category_name,total_minor,sale_count,percentage,category_id\n\
         IDR,\"Minuman \"\"Segar\"\"\",50000,10,33.3,c1\n"
    );
    assert_eq!(
        read_exported(&files, "low_stock_alerts.csv"),
        "product_id,sku,name,current_qty,threshold,currency,price_minor,cost_minor\n\
         p2,SUSU-01,Susu,2,10,IDR,8000,5000\n"
    );
    assert_eq!(
        read_exported(&files, "active_stock_alerts.csv"),
        "id,threshold_id,product_id,location_id,current_qty,threshold,status,\
         triggered_at,product_sku,product_name,acknowledged_at,resolved_at,\
         acknowledged_by\n\
         ev1,th1,p2,loc1,2,10,active,2026-01-02T01:00:00Z,SUSU-01,Susu,,,\n"
    );
    assert_eq!(
        read_exported(&files, "category_popularity.csv"),
        "category_id,category_name,product_count,mean_score,catalog_ratio,rank,sku,\
         product_name,popularity_score,percentile\n\
         c1,Minuman,4,0.5000,1.2500,1,KOPI-01,Kopi,0.9000,1.0000\n\
         c1,Minuman,4,0.5000,1.2500,2,TEH-01,Teh,0.1000,0.0000\n"
    );
    assert_eq!(
        read_exported(&files, "category_forecast.csv"),
        "category_id,category_name,forecast_units,trend_per_period,recent_avg_units\n\
         c1,Minuman,42,'-1.50,40.25\n,,0,0.00,0.00\n"
    );
}

#[test]
fn bundle_csv_popularity_unnamed_category_writes_empty_name_cell() {
    // Mutation survivor: the full-bundle fixture's unnamed category
    // has no top products, so it emits no row and the name fallback
    // was never exercised. An unnamed category WITH a ranked product
    // must write an empty name cell, not an invented label a reader
    // would take for a real category.
    let mut bundle = empty_bundle();
    bundle.category_popularity.push(CategoryPopularityRow {
        category_id: "c-none".to_string(),
        category_name: None,
        product_count: 1,
        mean_score: 0.25,
        catalog_ratio: 0.5,
        top_products: vec![CategoryTopProduct {
            sku: "SKU-1".to_string(),
            name: "Widget".to_string(),
            popularity_score: 0.75,
            rank: 1,
            percentile: 0.5,
        }],
    });
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-pop-unnamed");
    let files = write_analytics_bundle_csv(&bundle, scratch.path().to_str().unwrap()).unwrap();
    assert_eq!(
        read_exported(&files, "category_popularity.csv"),
        "category_id,category_name,product_count,mean_score,catalog_ratio,rank,sku,\
         product_name,popularity_score,percentile\n\
         c-none,,1,0.2500,0.5000,1,SKU-1,Widget,0.7500,0.5000\n"
    );
}

#[test]
fn bundle_csv_empty_bundle_writes_metadata_only() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-empty");
    let files =
        write_analytics_bundle_csv(&empty_bundle(), scratch.path().to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].ends_with("metadata.json"));
    // No section files are created for empty sections.
    let entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["metadata.json".to_string()]);
}

#[test]
fn bundle_csv_creates_nested_directory_and_overwrites() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-nested");
    let nested = scratch.path().join("a/b/c");
    let files = write_analytics_bundle_csv(&full_bundle(), nested.to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 11);
    // Second write into the same directory overwrites in place.
    let again = write_analytics_bundle_csv(&empty_bundle(), nested.to_str().unwrap()).unwrap();
    assert_eq!(again.len(), 1);
    assert!(nested.join("metadata.json").exists());
}

#[test]
fn bundle_csv_reexport_removes_stale_section_files() {
    // Re-exporting into the same directory (documented overwrite) with
    // now-empty sections must not leave the previous export's CSVs
    // beside the fresh metadata.json, where a directory reader would
    // take stale rows as part of the fresh, complete bundle.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-stale");
    let files =
        write_analytics_bundle_csv(&full_bundle(), scratch.path().to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 11);
    let again =
        write_analytics_bundle_csv(&empty_bundle(), scratch.path().to_str().unwrap()).unwrap();
    assert_eq!(again.len(), 1);
    let mut entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    entries.sort();
    assert_eq!(entries, vec!["metadata.json".to_string()]);
}

#[test]
fn bundle_csv_failed_export_preserves_previous_metadata_marker() {
    // A refused export installs nothing: the previous bundle's
    // metadata.json completeness marker stays with the previous
    // sections, untouched, instead of being stripped by an in-place
    // writer that then fails partway.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-partial");
    std::fs::write(scratch.path().join("metadata.json"), b"sentinel").unwrap();
    std::fs::create_dir_all(scratch.path().join("daily_revenue.csv")).unwrap();
    let err = write_analytics_bundle_csv(&full_bundle(), scratch.path().to_str().unwrap())
        .expect_err("an unwritable section file must refuse");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    assert_eq!(
        std::fs::read(scratch.path().join("metadata.json")).unwrap(),
        b"sentinel",
        "failed export must leave the previous marker untouched"
    );
}

#[test]
fn bundle_csv_refuses_when_dir_path_is_a_file() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-dirfile");
    let file_path = scratch.path().join("not-a-dir");
    std::fs::write(&file_path, b"x").unwrap();
    let err = write_analytics_bundle_csv(&full_bundle(), file_path.to_str().unwrap())
        .expect_err("a file where the export directory belongs must refuse");
    assert!(
        matches!(err, ExportError::Internal(_)),
        "expected Internal, got {err:?}"
    );
}

#[test]
fn bundle_csv_refuses_blank_destination_dir() {
    // A blank destination is not ".": Path::new("") has no file name,
    // so it fell into the in-place install and wrote the bundle into
    // the process working directory, overwriting any metadata.json /
    // section CSVs there while reporting success. A whitespace-only
    // destination is the same blank field one step removed (a
    // directory literally named with spaces under the cwd). Refuse
    // before touching anything, like the file-destination refusal.
    for dir in ["", "   ", "\t"] {
        let err = write_analytics_bundle_csv(&full_bundle(), dir)
            .expect_err("a blank export directory must refuse, not mean the cwd");
        assert!(
            matches!(err, ExportError::Validation { field: "dir", .. }),
            "expected Validation on dir for {dir:?}, got {err:?}"
        );
    }
}

#[test]
fn bundle_csv_refuses_when_metadata_path_is_a_directory() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-metadir");
    std::fs::create_dir_all(scratch.path().join("metadata.json")).unwrap();
    let err = write_analytics_bundle_csv(&full_bundle(), scratch.path().to_str().unwrap())
        .expect_err("an unwritable metadata.json must refuse, not skip");
    assert!(
        matches!(err, ExportError::Internal(_)),
        "expected Internal, got {err:?}"
    );
}

#[test]
fn bundle_csv_refuses_when_section_path_is_a_directory() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-secdir");
    std::fs::create_dir_all(scratch.path().join("daily_revenue.csv")).unwrap();
    let err = write_analytics_bundle_csv(&full_bundle(), scratch.path().to_str().unwrap())
        .expect_err("an unwritable section file must refuse, not skip the section");
    assert!(
        matches!(err, ExportError::Internal(_)),
        "expected Internal, got {err:?}"
    );
    // metadata.json is the completeness marker, written last: a
    // refused export leaves no marker beside partial sections.
    assert!(!scratch.path().join("metadata.json").exists());
}

#[test]
fn bundle_csv_failed_reexport_preserves_previous_bundle() {
    // Failure injection: a directory squatting on a section name
    // refuses the re-export. The previous good bundle (and unrelated
    // files beside it) must survive untouched — writing in place
    // removed the metadata marker and overwrote earlier sections
    // before hitting the squatting name, destroying the old bundle
    // without installing a new one. No staging leftovers either.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-preserve");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(dest.join("weekly_revenue.csv")).unwrap();
    std::fs::write(dest.join("metadata.json"), b"sentinel-metadata").unwrap();
    std::fs::write(dest.join("daily_revenue.csv"), b"sentinel-daily").unwrap();
    std::fs::write(dest.join("keep.txt"), b"keep").unwrap();
    let err = write_analytics_bundle_csv(&full_bundle(), dest.to_str().unwrap())
        .expect_err("a squatting section directory must refuse");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    assert_eq!(
        std::fs::read(dest.join("metadata.json")).unwrap(),
        b"sentinel-metadata",
        "failed re-export destroyed the previous metadata marker"
    );
    assert_eq!(
        std::fs::read(dest.join("daily_revenue.csv")).unwrap(),
        b"sentinel-daily",
        "failed re-export overwrote a previous section"
    );
    assert_eq!(std::fs::read(dest.join("keep.txt")).unwrap(), b"keep");
    let mut parent_entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    parent_entries.sort();
    assert_eq!(
        parent_entries,
        vec!["bundle".to_string()],
        "staging/aside directories must be cleaned up"
    );
}

#[cfg(unix)]
#[test]
fn bundle_csv_reexport_replaces_readonly_section_atomically() {
    // A read-only previous section cannot be truncated in place, so
    // in-place writing failed partway (marker already removed,
    // earlier sections already replaced). Staging elsewhere and
    // swapping installs the complete new bundle instead: the result
    // is never a partial mix of old and new.
    use std::os::unix::fs::PermissionsExt;
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-readonly");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("metadata.json"), b"sentinel-metadata").unwrap();
    std::fs::write(dest.join("daily_revenue.csv"), b"sentinel-daily").unwrap();
    std::fs::write(dest.join("weekly_revenue.csv"), b"sentinel-weekly").unwrap();
    std::fs::set_permissions(
        dest.join("weekly_revenue.csv"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    let files = write_analytics_bundle_csv(&full_bundle(), dest.to_str().unwrap())
        .expect("staged swap must install the complete new bundle");
    assert_eq!(files.len(), 11);
    assert!(
        read_exported(&files, "weekly_revenue.csv").contains("2025-12-29,70000"),
        "weekly section must be the new bundle's"
    );
    assert!(
        read_exported(&files, "daily_revenue.csv").contains("2026-01-02,15000"),
        "daily section must be the new bundle's"
    );
    assert!(
        read_exported(&files, "metadata.json").contains("\"tenant_id\": \"t1\""),
        "metadata must be the new bundle's"
    );
    let mut parent_entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    parent_entries.sort();
    assert_eq!(parent_entries, vec!["bundle".to_string()]);
}

#[cfg(unix)]
#[test]
fn bundle_staging_write_refuses_planted_symlink_instead_of_clobbering_target() {
    // The staging directory sits beside the destination (or inside
    // it on the in-place path), where another process sharing the
    // export folder can see it appear. A symlink planted in staging
    // under a bundle file name must not be followed: a truncating
    // create would overwrite whatever file the link names, outside
    // the export directory, and still report a complete bundle.
    // Staged files are created exclusively, so a pre-existing entry
    // of any kind refuses the export with the target untouched.
    // This calls the private staging seam directly, which is the
    // state the public entry point is in once staging exists.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-staging-symlink");
    for (label, bundle, planted) in [
        ("section", full_bundle(), "daily_revenue.csv"),
        ("marker", empty_bundle(), "metadata.json"),
    ] {
        let staging = scratch.path().join(format!("staging-{label}"));
        std::fs::create_dir_all(&staging).unwrap();
        let victim = scratch.path().join(format!("victim-{label}.txt"));
        std::fs::write(&victim, b"sentinel-victim").unwrap();
        std::os::unix::fs::symlink(&victim, staging.join(planted)).unwrap();

        let err = write_bundle_into(&bundle, &staging)
            .expect_err("a planted symlink in staging must refuse the export");

        assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"sentinel-victim",
            "staged {planted} write followed the planted symlink and clobbered its target"
        );
        assert!(
            std::fs::symlink_metadata(staging.join(planted))
                .unwrap()
                .file_type()
                .is_symlink(),
            "the planted symlink itself must be left as found"
        );
    }
}

#[test]
fn bundle_csv_reexport_preserves_unrelated_files() {
    // The destination may hold files that are not part of the bundle;
    // a directory swap must carry them over, not delete them, while
    // stale bundle sections still disappear.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-unrelated");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(dest.join("notes")).unwrap();
    std::fs::write(dest.join("keep.txt"), b"keep").unwrap();
    std::fs::write(dest.join("notes/note.txt"), b"note").unwrap();
    std::fs::write(dest.join("daily_revenue.csv"), b"sentinel-daily").unwrap();
    let files = write_analytics_bundle_csv(&empty_bundle(), dest.to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(dest.join("keep.txt")).unwrap(), b"keep");
    assert_eq!(std::fs::read(dest.join("notes/note.txt")).unwrap(), b"note");
    assert!(
        !dest.join("daily_revenue.csv").exists(),
        "stale section must not survive the swap"
    );
    assert!(dest.join("metadata.json").exists());
    let mut parent_entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    parent_entries.sort();
    assert_eq!(parent_entries, vec!["bundle".to_string()]);
}

#[test]
fn bundle_csv_refuses_case_variant_of_bundle_file_name() {
    // A case variant of a bundle file name (Metadata.json,
    // Daily_Revenue.csv) is not a bundle file, so the unrelated-file
    // promise says it must survive. On a case-insensitive filesystem
    // (default macOS/Windows) it is the SAME directory entry as the
    // bundle file: the swap path installed the new bundle and then
    // failed carry-over with the previous directory stranded aside,
    // and a section the new bundle leaves empty would have its
    // case variant deleted as stale. Refuse before touching
    // anything, on every filesystem, so the bundle also stays safe
    // to copy onto a case-insensitive one.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-casevariant");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("Metadata.json"), b"sentinel-metadata").unwrap();
    std::fs::write(dest.join("Daily_Revenue.csv"), b"sentinel-daily").unwrap();
    std::fs::write(dest.join("keep.txt"), b"keep").unwrap();
    let err = write_analytics_bundle_csv(&full_bundle(), dest.to_str().unwrap())
        .expect_err("a case variant of a bundle file name must refuse");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    assert_eq!(
        std::fs::read(dest.join("Metadata.json")).unwrap(),
        b"sentinel-metadata",
        "refused export must leave the case variant untouched"
    );
    assert_eq!(
        std::fs::read(dest.join("Daily_Revenue.csv")).unwrap(),
        b"sentinel-daily"
    );
    assert_eq!(std::fs::read(dest.join("keep.txt")).unwrap(), b"keep");
    let mut entries: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        vec![
            "Daily_Revenue.csv".to_string(),
            "Metadata.json".to_string(),
            "keep.txt".to_string()
        ],
        "refused export must install nothing"
    );
    let mut parent_entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    parent_entries.sort();
    assert_eq!(
        parent_entries,
        vec!["bundle".to_string()],
        "no staging/aside directories may be left behind"
    );
}

#[cfg(unix)]
#[test]
fn bundle_csv_symlinked_destination_refuses_case_variant() {
    // The in-place install (symlinked destination) renames each
    // staged file over the destination name, so on a
    // case-insensitive filesystem it silently replaced the user's
    // Metadata.json with the bundle marker and reported success.
    // The same preflight refusal must cover this path.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-casevariant-link");
    let real = scratch.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("Metadata.json"), b"sentinel-metadata").unwrap();
    let link = scratch.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let err = write_analytics_bundle_csv(&empty_bundle(), link.to_str().unwrap())
        .expect_err("a case variant behind a symlinked destination must refuse");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    assert_eq!(
        std::fs::read(real.join("Metadata.json")).unwrap(),
        b"sentinel-metadata",
        "refused export must not clobber the case variant"
    );
    let mut entries: Vec<_> = std::fs::read_dir(&real)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    entries.sort();
    assert_eq!(entries, vec!["Metadata.json".to_string()]);
}

#[test]
fn bundle_csv_refuses_unicode_case_fold_variant_of_bundle_file_name() {
    // ASCII case is not the whole collision class: U+017F (long s)
    // case-folds to `s` and U+212A (Kelvin sign) case-folds to `k`,
    // so `metadata.jſon` and `low_stocK_alerts.csv` are the SAME
    // directory entries as the bundle files on a case-insensitive
    // filesystem (probed on APFS: creating either beside the bundle
    // name fails with EEXIST). The ASCII-only fold let both through:
    // the swap then stranded the previous directory at carry-over,
    // and the in-place install renamed over the unrelated file.
    // Each variant gets its own destination so a fold that handles
    // only one of them cannot pass on the other's refusal.
    for (label, variant) in [
        ("long-s", "metadata.j\u{17f}on"),
        ("kelvin", "low_stoc\u{212a}_alerts.csv"),
    ] {
        let scratch =
            kasirmu_test_support::ScratchDir::new(&format!("export-lib-foldvariant-{label}"));
        let dest = scratch.path().join("bundle");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join(variant), b"sentinel-variant").unwrap();
        let err = write_analytics_bundle_csv(&full_bundle(), dest.to_str().unwrap())
            .expect_err("a Unicode case-fold variant of a bundle file name must refuse");
        assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
        assert_eq!(
            std::fs::read(dest.join(variant)).unwrap(),
            b"sentinel-variant",
            "refused export must leave {variant} untouched"
        );
        let entries: Vec<_> = std::fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            entries,
            vec![variant.to_string()],
            "refused export must install nothing beside {variant}"
        );
    }
}

#[cfg(unix)]
#[test]
fn bundle_csv_symlinked_destination_refuses_unicode_case_fold_variant() {
    // The in-place install behind a symlinked destination is the
    // data-loss path for a fold variant: renaming the staged
    // `metadata.json` over `metadata.jſon` replaces the unrelated
    // file on a case-insensitive filesystem and reports success.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-foldvariant-link");
    let real = scratch.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("metadata.j\u{17f}on"), b"sentinel-variant").unwrap();
    let link = scratch.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let err = write_analytics_bundle_csv(&empty_bundle(), link.to_str().unwrap())
        .expect_err("a fold variant behind a symlinked destination must refuse");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    assert_eq!(
        std::fs::read(real.join("metadata.j\u{17f}on")).unwrap(),
        b"sentinel-variant",
        "refused export must not clobber the fold variant"
    );
    let entries: Vec<_> = std::fs::read_dir(&real)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["metadata.j\u{17f}on".to_string()]);
}

#[test]
fn bundle_csv_preserves_non_colliding_unicode_lookalike() {
    // The fold refusal must stay narrow: U+0131 (dotless i) does
    // not case-fold to `i`, and `daıly_revenue.csv` is a distinct
    // directory entry from `daily_revenue.csv` even on APFS
    // (probed: both coexist). It is an unrelated file and must
    // survive a re-export, not be refused as a variant.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-lookalike");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("da\u{131}ly_revenue.csv"), b"sentinel-lookalike").unwrap();
    let files = write_analytics_bundle_csv(&full_bundle(), dest.to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 11);
    assert_eq!(
        std::fs::read(dest.join("da\u{131}ly_revenue.csv")).unwrap(),
        b"sentinel-lookalike"
    );
    assert!(dest.join("daily_revenue.csv").exists());
}

#[cfg(unix)]
#[test]
fn bundle_csv_symlinked_destination_writes_through_link() {
    // A symlinked destination keeps its link: the bundle lands in the
    // target directory instead of the link being replaced by a real
    // directory.
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-symlink");
    let real = scratch.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("keep.txt"), b"keep").unwrap();
    let link = scratch.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let files = write_analytics_bundle_csv(&full_bundle(), link.to_str().unwrap()).unwrap();
    assert_eq!(files.len(), 11);
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "destination symlink must not be replaced"
    );
    assert!(real.join("metadata.json").exists());
    assert!(real.join("daily_revenue.csv").exists());
    assert_eq!(std::fs::read(real.join("keep.txt")).unwrap(), b"keep");
    let mut real_entries: Vec<_> = std::fs::read_dir(&real)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    real_entries.sort();
    assert_eq!(
        real_entries.len(),
        12,
        "11 bundle files + keep.txt: {real_entries:?}"
    );
}

#[test]
fn bundle_csv_trailing_slash_destination_reexports() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-slash");
    let dest = scratch.path().join("bundle");
    let dest_slash = format!("{}/", dest.display());
    let files = write_analytics_bundle_csv(&full_bundle(), &dest_slash).unwrap();
    assert_eq!(files.len(), 11);
    let again = write_analytics_bundle_csv(&empty_bundle(), &dest_slash).unwrap();
    assert_eq!(again.len(), 1);
    assert!(dest.join("metadata.json").exists());
    assert!(!dest.join("daily_revenue.csv").exists());
    let mut parent_entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    parent_entries.sort();
    assert_eq!(parent_entries, vec!["bundle".to_string()]);
}

#[cfg(unix)]
#[test]
fn bundle_csv_readonly_destination_dir_reexports_and_keeps_permissions() {
    // The swap only needs a writable parent, so a read-only
    // destination directory re-exports successfully, unrelated files
    // are carried over, and the directory permissions are restored.
    use std::os::unix::fs::PermissionsExt;
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-rodir");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("keep.txt"), b"keep").unwrap();
    std::fs::write(dest.join("daily_revenue.csv"), b"sentinel-daily").unwrap();
    std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = write_analytics_bundle_csv(&full_bundle(), dest.to_str().unwrap());
    let mode = std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
    let keep = std::fs::read(dest.join("keep.txt")).unwrap_or_default();
    let daily = std::fs::read_to_string(dest.join("daily_revenue.csv")).unwrap_or_default();
    // Restore writability so the scratch guard can clean up.
    let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
    let files = result.expect("read-only destination dir must re-export via swap");
    assert_eq!(files.len(), 11);
    assert_eq!(keep, b"keep");
    assert!(daily.contains("2026-01-02,15000"), "daily: {daily}");
    assert_eq!(mode, 0o555, "destination permissions must be restored");
    let mut parent_entries: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    parent_entries.sort();
    assert_eq!(parent_entries, vec!["bundle".to_string()]);
}

// ── Bundle CSV: destination changed after preflight ────────────
//
// Preflight runs before staging, and staging a large bundle takes
// time. If the destination changes in between — another process, a
// sync folder, the operator — the install step must re-check rather
// than act on the stale verdict: the swap must not delete a file or
// a directory tree that appeared at the destination, and the
// in-place install must not clobber a case variant or drop the old
// completeness marker before failing on a squatting directory.
// These call the private install seams directly, which is the state
// the public entry point is in once staging completes.

#[test]
fn swap_refuses_destination_that_became_a_file_after_preflight() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-swap-became-file");
    let dest = scratch.path().join("bundle");
    std::fs::write(&dest, b"sentinel-file").unwrap();
    let staging = scratch.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("metadata.json"), b"{}").unwrap();

    let result = swap_staged_bundle(&staging, &dest, scratch.path(), "bundle");

    assert!(result.is_err(), "swap over a file must refuse: {result:?}");
    assert_eq!(
        std::fs::read(&dest).unwrap(),
        b"sentinel-file",
        "the file that appeared at the destination must survive"
    );
    assert!(!staging.exists(), "staging must be cleaned on refusal");
}

#[test]
fn swap_refuses_section_directory_that_appeared_after_preflight() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-swap-section-dir");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(dest.join("daily_revenue.csv")).unwrap();
    std::fs::write(dest.join("daily_revenue.csv/keep.txt"), b"keep").unwrap();
    let staging = scratch.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("metadata.json"), b"{}").unwrap();

    let result = swap_staged_bundle(&staging, &dest, scratch.path(), "bundle");

    assert!(
        result.is_err(),
        "swap must refuse a squatting section directory: {result:?}"
    );
    assert_eq!(
        std::fs::read(dest.join("daily_revenue.csv/keep.txt")).unwrap(),
        b"keep",
        "the squatting directory tree must survive"
    );
    assert!(!staging.exists(), "staging must be cleaned on refusal");
}

#[test]
fn in_place_install_refuses_case_variant_that_appeared_after_preflight() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-inplace-variant");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("Metadata.json"), b"sentinel-variant").unwrap();

    let result = install_bundle_in_place(&full_bundle(), &dest, dest.to_str().unwrap());

    assert!(
        result.is_err(),
        "in-place install must refuse a case variant: {result:?}"
    );
    assert_eq!(
        std::fs::read(dest.join("Metadata.json")).unwrap(),
        b"sentinel-variant",
        "the case variant must survive untouched"
    );
    assert!(
        !dest.join("daily_revenue.csv").exists(),
        "no section may be installed past the refusal"
    );
    let entries: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["Metadata.json".to_string()]);
}

#[test]
fn in_place_install_refuses_section_directory_and_keeps_old_marker() {
    let scratch = kasirmu_test_support::ScratchDir::new("export-inplace-section-dir");
    let dest = scratch.path().join("bundle");
    std::fs::create_dir_all(dest.join("daily_revenue.csv")).unwrap();
    std::fs::write(dest.join("daily_revenue.csv/keep.txt"), b"keep").unwrap();
    std::fs::write(dest.join("metadata.json"), b"old-marker").unwrap();

    let result = install_bundle_in_place(&full_bundle(), &dest, dest.to_str().unwrap());

    assert!(
        result.is_err(),
        "in-place install must refuse a squatting section directory: {result:?}"
    );
    assert_eq!(
        std::fs::read(dest.join("metadata.json")).unwrap(),
        b"old-marker",
        "the previous completeness marker must survive a refused install"
    );
    assert_eq!(
        std::fs::read(dest.join("daily_revenue.csv/keep.txt")).unwrap(),
        b"keep"
    );
}

// ── Custom report builder ──────────────────────────────────────

/// Recording [`CustomReportStore`] double: captures the constructed
/// SQL/params and the date-bound checks, serves canned rows, and can
/// be told to refuse a date bound or fail the query.
#[derive(Default)]
struct FakeReportStore {
    rows: std::cell::RefCell<Vec<Vec<String>>>,
    queries: std::cell::RefCell<Vec<(String, Vec<String>)>>,
    date_checks: std::cell::RefCell<Vec<(&'static str, String)>>,
    refuse_dates: bool,
    fail_query: bool,
}

impl CustomReportStore for FakeReportStore {
    type Error = ExportError;

    fn tz_modifier(&self) -> String {
        "+07:00".to_string()
    }

    fn check_date_bound(&self, field: &'static str, value: &str) -> Result<(), ExportError> {
        self.date_checks
            .borrow_mut()
            .push((field, value.to_string()));
        if self.refuse_dates {
            return Err(ExportError::Validation {
                field,
                message: "not a YYYY-MM-DD date".to_string(),
            });
        }
        Ok(())
    }

    fn query_custom_report(
        &self,
        sql: &str,
        params: &[String],
    ) -> Result<Vec<Vec<String>>, ExportError> {
        self.queries
            .borrow_mut()
            .push((sql.to_string(), params.to_vec()));
        if self.fail_query {
            return Err(ExportError::Internal("database unavailable".to_string()));
        }
        Ok(self.rows.borrow().clone())
    }
}

fn report_req(dataset: &str, columns: &[&str]) -> CustomReportRequest {
    CustomReportRequest {
        dataset: dataset.to_string(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    }
}

#[test]
fn custom_report_every_dataset_accepts_its_full_whitelist() {
    // (dataset, table, every whitelisted column, date column if any)
    let cases: &[(&str, &str, &[&str], Option<&str>)] = &[
        (
            "sales",
            "sales",
            &[
                "id",
                "total_minor",
                "currency",
                "created_at",
                "status",
                "customer_id",
            ],
            Some("created_at"),
        ),
        (
            "inventory",
            "products",
            &[
                "sku",
                "name",
                "price_minor",
                "currency",
                "category_id",
                "barcode",
                "product_type",
            ],
            None,
        ),
        (
            "customers",
            "customers",
            &[
                "id",
                "name",
                "email",
                "phone",
                "loyalty_points",
                "total_spent_minor",
                "currency",
                "created_at",
            ],
            Some("created_at"),
        ),
        (
            "staff",
            "users",
            &["id", "username", "display_name", "is_active", "created_at"],
            None,
        ),
        (
            "tax_rates",
            "tax_rates",
            &["id", "name", "rate_bps", "is_default", "created_at"],
            None,
        ),
        (
            "shifts",
            "shifts",
            &[
                "id",
                "user_id",
                "opened_at",
                "closed_at",
                "status",
                "total_sales_minor",
                "opening_balance_minor",
                "closing_balance_minor",
            ],
            Some("opened_at"),
        ),
    ];
    for (dataset, table, columns, date_col) in cases {
        let store = FakeReportStore::default();
        let resp = build_custom_report(&store, report_req(dataset, columns)).unwrap();
        assert_eq!(resp.columns, *columns, "{dataset} columns echo");
        assert!(resp.rows.is_empty() && !resp.truncated);
        let queries = store.queries.borrow();
        assert_eq!(queries.len(), 1, "{dataset} runs exactly one query");
        let (sql, params) = &queries[0];
        assert!(
            sql.starts_with(&format!("SELECT {} FROM {table}", columns.join(", "))),
            "{dataset} sql: {sql}"
        );
        assert!(
            sql.ends_with("ORDER BY id LIMIT 1001 OFFSET 0"),
            "{dataset} total order + default page: {sql}"
        );
        match date_col {
            Some(col) => {
                assert!(
                    sql.contains(&format!("WHERE DATE({col}, ?1) BETWEEN ?2 AND ?3")),
                    "{dataset} store-local date filter: {sql}"
                );
                assert_eq!(
                    params,
                    &vec![
                        "+07:00".to_string(),
                        "0000-01-01".to_string(),
                        "9999-12-31".to_string()
                    ],
                    "{dataset} open-ended defaults travel as params"
                );
            }
            None => {
                assert!(!sql.contains("WHERE"), "{dataset} has no filter: {sql}");
                assert!(params.is_empty(), "{dataset} binds nothing");
            }
        }
    }
}

#[test]
fn custom_report_sales_currency_denominates_total() {
    // Sales rows are per-currency (REP-06: revenue reports group by
    // `sales.currency`), so a custom report selecting `total_minor`
    // without its currency mixes denominations: 5,000 USD and 5,000
    // IDR read as the same money. The currency column must be
    // selectable beside the total it denominates.
    let store = FakeReportStore::default();
    *store.rows.borrow_mut() = vec![
        vec!["s1".into(), "5000".into(), "USD".into()],
        vec!["s2".into(), "5000".into(), "IDR".into()],
    ];
    let resp = build_custom_report(
        &store,
        report_req("sales", &["id", "total_minor", "currency"]),
    )
    .unwrap();
    assert_eq!(resp.columns, vec!["id", "total_minor", "currency"]);
    assert_eq!(
        resp.rows,
        vec![
            vec!["s1".to_string(), "5000".to_string(), "USD".to_string()],
            vec!["s2".to_string(), "5000".to_string(), "IDR".to_string()],
        ]
    );
    let queries = store.queries.borrow();
    assert_eq!(queries.len(), 1);
    assert!(
        queries[0]
            .0
            .starts_with("SELECT id, total_minor, currency FROM sales"),
        "{}",
        queries[0].0
    );
}

#[test]
fn custom_report_inventory_and_customers_currency_denominates_money() {
    // Twin of the sales fix: products.price_minor is denominated by
    // products.currency (NOT NULL; the low-stock CSV already pairs
    // them) and customers.total_spent_minor by customers.currency
    // (NOT NULL). Without a selectable currency, 5,000 USD and 5,000
    // IDR read as the same money in these datasets too.
    for (dataset, money, table) in [
        ("inventory", "price_minor", "products"),
        ("customers", "total_spent_minor", "customers"),
    ] {
        let store = FakeReportStore::default();
        *store.rows.borrow_mut() = vec![
            vec!["5000".into(), "USD".into()],
            vec!["5000".into(), "IDR".into()],
        ];
        let resp = build_custom_report(&store, report_req(dataset, &[money, "currency"]))
            .unwrap_or_else(|e| panic!("{dataset} currency must be selectable: {e:?}"));
        assert_eq!(resp.columns, vec![money, "currency"], "{dataset}");
        assert_eq!(resp.rows[0][1], "USD", "{dataset}");
        assert_eq!(resp.rows[1][1], "IDR", "{dataset}");
        let queries = store.queries.borrow();
        assert!(
            queries[0]
                .0
                .starts_with(&format!("SELECT {money}, currency FROM {table}")),
            "{dataset}: {}",
            queries[0].0
        );
    }
}

#[test]
fn custom_report_refuses_unknown_dataset() {
    for key in ["orders", "Sales", "SALES", "", "sales; DROP TABLE sales"] {
        let store = FakeReportStore::default();
        let err = build_custom_report(&store, report_req(key, &["id"]))
            .expect_err("unknown dataset must refuse");
        assert!(
            matches!(
                err,
                ExportError::Validation {
                    field: "dataset",
                    ..
                }
            ),
            "{key:?}: expected dataset validation, got {err:?}"
        );
        assert!(store.queries.borrow().is_empty(), "{key:?} must not query");
    }
}

#[test]
fn custom_report_refuses_unknown_columns_by_name() {
    let store = FakeReportStore::default();
    // A name the dataset lacks — the silent-drop shape
    // COLUMN-WHITELIST-SILENT-DROP-01 removed. (`currency` used to be
    // the example here; it is supported now, beside total_minor.)
    let err = build_custom_report(&store, report_req("sales", &["id", "currencies", "nope"]))
        .expect_err("unknown columns must refuse, not vanish");
    match err {
        ExportError::Validation { field, message } => {
            assert_eq!(field, "columns");
            assert!(message.contains("currencies"), "{message}");
            assert!(message.contains("nope"), "{message}");
            assert!(message.contains("currency"), "supported list: {message}");
        }
        other => panic!("expected columns validation, got {other:?}"),
    }
    assert!(store.queries.borrow().is_empty());
}

#[test]
fn custom_report_column_order_and_dedup() {
    let store = FakeReportStore::default();
    let resp = build_custom_report(
        &store,
        report_req("sales", &["status", "id", "status", "total_minor", "id"]),
    )
    .unwrap();
    assert_eq!(resp.columns, vec!["status", "id", "total_minor"]);
    let queries = store.queries.borrow();
    assert!(
        queries[0]
            .0
            .starts_with("SELECT status, id, total_minor FROM sales"),
        "{}",
        queries[0].0
    );
}

#[test]
fn custom_report_empty_columns_short_circuits() {
    let store = FakeReportStore {
        refuse_dates: true,
        ..Default::default()
    };
    let mut req = report_req("sales", &[]);
    req.start_date = Some("not-a-date".to_string());
    let resp = build_custom_report(&store, req).unwrap();
    assert!(resp.columns.is_empty() && resp.rows.is_empty() && !resp.truncated);
    assert!(store.queries.borrow().is_empty(), "no query for no columns");
    assert!(
        store.date_checks.borrow().is_empty(),
        "the empty-columns return precedes date validation"
    );
}

#[test]
fn custom_report_date_bounds_are_checked_and_bound() {
    let store = FakeReportStore::default();
    let mut req = report_req("shifts", &["id"]);
    req.start_date = Some("2026-01-01".to_string());
    req.end_date = Some("2026-01-31".to_string());
    build_custom_report(&store, req).unwrap();
    assert_eq!(
        *store.date_checks.borrow(),
        vec![
            ("start_date", "2026-01-01".to_string()),
            ("end_date", "2026-01-31".to_string())
        ]
    );
    let queries = store.queries.borrow();
    assert!(
        queries[0].0.contains("DATE(opened_at, ?1)"),
        "{}",
        queries[0].0
    );
    assert_eq!(
        queries[0].1,
        vec![
            "+07:00".to_string(),
            "2026-01-01".to_string(),
            "2026-01-31".to_string()
        ]
    );
}

#[test]
fn custom_report_one_sided_date_bound_widens_the_other_end() {
    for (start, end, expected) in [
        (
            Some("2026-02-01"),
            None,
            ["+07:00", "2026-02-01", "9999-12-31"],
        ),
        (
            None,
            Some("2026-02-28"),
            ["+07:00", "0000-01-01", "2026-02-28"],
        ),
    ] {
        let store = FakeReportStore::default();
        let mut req = report_req("customers", &["id"]);
        req.start_date = start.map(str::to_string);
        req.end_date = end.map(str::to_string);
        build_custom_report(&store, req).unwrap();
        assert_eq!(
            store.date_checks.borrow().len(),
            1,
            "only the given bound is checked"
        );
        assert_eq!(
            store.queries.borrow()[0].1,
            expected.map(str::to_string).to_vec()
        );
    }
}

#[test]
fn custom_report_date_refusal_propagates_without_querying() {
    let store = FakeReportStore {
        refuse_dates: true,
        ..Default::default()
    };
    let mut req = report_req("sales", &["id"]);
    req.start_date = Some("2026-13-40".to_string());
    let err = build_custom_report(&store, req).expect_err("bad bound must refuse at the door");
    assert!(
        matches!(
            err,
            ExportError::Validation {
                field: "start_date",
                ..
            }
        ),
        "got {err:?}"
    );
    assert!(store.queries.borrow().is_empty());
}

#[test]
fn custom_report_inverted_date_range_refuses_without_querying() {
    // Twin parity: the CLI report and the API daily-summary doors refuse
    // an inverted range; this door ran `BETWEEN start AND end` with
    // start after end and returned an empty report that reads as
    // "no sales in range" instead of naming the caller's typo.
    let store = FakeReportStore::default();
    let mut req = report_req("sales", &["id", "total_minor"]);
    req.start_date = Some("2026-02-01".to_string());
    req.end_date = Some("2026-01-01".to_string());
    let err = build_custom_report(&store, req).expect_err("inverted range must refuse");
    assert!(
        matches!(
            err,
            ExportError::Validation {
                field: "start_date",
                ..
            }
        ),
        "got {err:?}"
    );
    assert!(store.queries.borrow().is_empty());

    // Equal bounds are a legitimate single-day report, not inverted.
    let store = FakeReportStore::default();
    let mut req = report_req("sales", &["id"]);
    req.start_date = Some("2026-01-15".to_string());
    req.end_date = Some("2026-01-15".to_string());
    build_custom_report(&store, req).unwrap();
    assert_eq!(store.queries.borrow().len(), 1);
}

#[test]
fn custom_report_non_date_dataset_refuses_date_bounds() {
    // inventory/staff/tax_rates have no date filter, so a supplied bound
    // cannot be honoured. Silently ignoring it returned the WHOLE table
    // under a request that reads as date-scoped -- the same silent-widening
    // shape as an ignored export window (BR-C3) and the opposite of the
    // unknown-column refusal above. Refuse, naming the bound, and do not
    // query. The UI already sends null bounds for these datasets.
    for (dataset, column) in [
        ("inventory", "sku"),
        ("staff", "username"),
        ("tax_rates", "name"),
    ] {
        for (start, end, field) in [
            (Some("2026-01-01"), None, "start_date"),
            (None, Some("2026-01-31"), "end_date"),
            (Some("2026-01-01"), Some("2026-01-31"), "start_date"),
        ] {
            let store = FakeReportStore::default();
            let mut req = report_req(dataset, &[column]);
            req.start_date = start.map(str::to_string);
            req.end_date = end.map(str::to_string);
            let err = build_custom_report(&store, req)
                .expect_err("a bound the dataset cannot apply must refuse");
            assert!(
                matches!(
                    err,
                    ExportError::Validation { field: f, .. } if f == field
                ),
                "{dataset} start={start:?} end={end:?}: got {err:?}"
            );
            assert!(
                store.queries.borrow().is_empty(),
                "{dataset} must not query"
            );
        }

        // No bounds is still the legitimate unfiltered report.
        let store = FakeReportStore::default();
        build_custom_report(&store, report_req(dataset, &[column])).unwrap();
        assert_eq!(store.queries.borrow().len(), 1, "{dataset}");
        assert!(
            !store.queries.borrow()[0].0.contains("WHERE"),
            "{dataset}: {}",
            store.queries.borrow()[0].0
        );
    }
}

#[test]
fn custom_report_limit_clamp_offset_and_truncation() {
    // Limit above the cap clamps to 1000 (fetching one extra row).
    let store = FakeReportStore::default();
    let mut req = report_req("inventory", &["sku"]);
    req.limit = Some(u32::MAX);
    req.offset = Some(40);
    build_custom_report(&store, req).unwrap();
    assert!(
        store.queries.borrow()[0]
            .0
            .ends_with("ORDER BY id LIMIT 1001 OFFSET 40"),
        "{}",
        store.queries.borrow()[0].0
    );

    // Exactly `limit` rows back: nothing withheld, not truncated.
    let store = FakeReportStore::default();
    *store.rows.borrow_mut() = vec![vec!["a".into()], vec!["b".into()]];
    let mut req = report_req("inventory", &["sku"]);
    req.limit = Some(2);
    let resp = build_custom_report(&store, req).unwrap();
    assert_eq!(resp.rows.len(), 2);
    assert!(!resp.truncated);
    assert!(store.queries.borrow()[0].0.ends_with("LIMIT 3 OFFSET 0"));

    // The extra probe row answers the flag and is trimmed from the page.
    let store = FakeReportStore::default();
    *store.rows.borrow_mut() = vec![vec!["a".into()], vec!["b".into()], vec!["c".into()]];
    let mut req = report_req("inventory", &["sku"]);
    req.limit = Some(2);
    let resp = build_custom_report(&store, req).unwrap();
    assert_eq!(
        resp.rows,
        vec![vec!["a".to_string()], vec!["b".to_string()]]
    );
    assert!(resp.truncated);

    // Limit zero: an empty page that still reports withheld rows.
    let store = FakeReportStore::default();
    *store.rows.borrow_mut() = vec![vec!["a".into()]];
    let mut req = report_req("inventory", &["sku"]);
    req.limit = Some(0);
    let resp = build_custom_report(&store, req).unwrap();
    assert!(resp.rows.is_empty());
    assert!(resp.truncated);
    assert!(store.queries.borrow()[0].0.ends_with("LIMIT 1 OFFSET 0"));
}

#[test]
fn custom_report_limit_boundary_and_refusal_precedence() {
    // A limit exactly at the cap and one past it both fetch cap+1:
    // the clamp boundary itself, not only the far side of it.
    for limit in [1000, 1001] {
        let store = FakeReportStore::default();
        let mut req = report_req("inventory", &["sku"]);
        req.limit = Some(limit);
        build_custom_report(&store, req).unwrap();
        assert!(
            store.queries.borrow()[0]
                .0
                .ends_with("ORDER BY id LIMIT 1001 OFFSET 0"),
            "limit {limit}: {}",
            store.queries.borrow()[0].0
        );
    }

    // A store over-returning past the probe row still yields exactly
    // the page plus the flag (mutation survivor: truncated decided by
    // equality with the fetch size instead of exceeding the limit).
    let store = FakeReportStore::default();
    *store.rows.borrow_mut() = (0..5).map(|i| vec![format!("r{i}")]).collect();
    let mut req = report_req("inventory", &["sku"]);
    req.limit = Some(2);
    let resp = build_custom_report(&store, req).unwrap();
    assert_eq!(
        resp.rows,
        vec![vec!["r0".to_string()], vec!["r1".to_string()]]
    );
    assert!(resp.truncated);

    // Only-unknown columns refuse; they do not read as the empty
    // request. Whitespace-padded names are not trimmed into the
    // whitelist (mutation survivor: trimming requested names).
    for columns in [&["currencies"][..], &[" id"][..], &["id "][..]] {
        let store = FakeReportStore::default();
        let err = build_custom_report(&store, report_req("sales", columns))
            .expect_err("unknown-only columns must refuse");
        assert!(
            matches!(
                err,
                ExportError::Validation {
                    field: "columns",
                    ..
                }
            ),
            "{columns:?}: got {err:?}"
        );
        assert!(
            store.queries.borrow().is_empty(),
            "{columns:?} must not query"
        );
    }

    // The dataset key is not trimmed either, and it is validated
    // before the empty-columns short-circuit (mutation survivor:
    // trimming the dataset key).
    for key in [" sales", "sales "] {
        let store = FakeReportStore::default();
        let err = build_custom_report(&store, report_req(key, &[]))
            .expect_err("padded dataset key must refuse");
        assert!(
            matches!(
                err,
                ExportError::Validation {
                    field: "dataset",
                    ..
                }
            ),
            "{key:?}: got {err:?}"
        );
        assert!(store.queries.borrow().is_empty(), "{key:?} must not query");
    }
}

#[test]
fn custom_report_query_failure_propagates() {
    let store = FakeReportStore {
        fail_query: true,
        ..Default::default()
    };
    let err = build_custom_report(&store, report_req("sales", &["id"]))
        .expect_err("a store failure must surface, not read as an empty report");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
}

// ── Report schedule: corrupt stored value + store failures ─────

/// Settings store whose every operation fails, for propagation pins.
struct FailingSettings;

impl SettingsStore for FailingSettings {
    type Error = ExportError;

    fn get_setting(&self, _key: &str) -> Result<Option<String>, ExportError> {
        Err(ExportError::Internal("settings unavailable".to_string()))
    }

    fn set_setting(&self, _key: &str, _value: &str) -> Result<(), ExportError> {
        Err(ExportError::Internal("settings unavailable".to_string()))
    }

    fn delete_settings_with_prefix_except(
        &self,
        _prefix: &str,
        _keep_prefix: &str,
    ) -> Result<usize, ExportError> {
        Err(ExportError::Internal("settings unavailable".to_string()))
    }
}

#[test]
fn schedule_corrupt_stored_value_refuses_instead_of_defaulting() {
    // A stored-but-unreadable schedule must surface as an error: reading
    // it as "no schedule" would silently stop scheduled delivery, and
    // reading it as the default would send on a cadence nobody chose.
    for raw in [
        "",
        "not json",
        "[]",
        "\"daily\"",
        "null",
        "{\"enabled\":true}",
        "{\"enabled\":\"yes\",\"cadence\":\"daily\",\"report_types\":[],\
         \"recipients\":[],\"send_at_time\":\"08:00\",\"timezone\":\"UTC\",\
         \"lookback_days\":1}",
        "{\"enabled\":true,\"cadence\":\"daily\",\"report_types\":[],\
         \"recipients\":[],\"send_at_time\":\"08:00\",\"timezone\":\"UTC\",\
         \"lookback_days\":-1}",
    ] {
        let s = FakeSettings::default();
        s.set_setting(REPORT_SCHEDULE_SETTINGS_KEY, raw).unwrap();
        let err = get_report_schedule(&s).expect_err("corrupt stored schedule must refuse");
        assert!(
            matches!(err, ExportError::Internal(_)),
            "{raw:?}: expected Internal, got {err:?}"
        );
    }
}

#[test]
fn schedule_stored_value_tolerates_unknown_fields() {
    // Forward compatibility: a newer writer's extra field must not make
    // the schedule unreadable to this build.
    let s = FakeSettings::default();
    s.set_setting(
        REPORT_SCHEDULE_SETTINGS_KEY,
        "{\"enabled\":true,\"cadence\":\"weekly\",\"report_types\":[\"daily_revenue\"],\
         \"recipients\":[\"a@b.com\"],\"send_at_time\":\"06:30\",\
         \"timezone\":\"Asia/Jakarta\",\"lookback_days\":7,\"future_field\":42}",
    )
    .unwrap();
    let loaded = get_report_schedule(&s).unwrap().unwrap();
    assert!(loaded.enabled);
    assert_eq!(loaded.cadence, "weekly");
    assert_eq!(loaded.lookback_days, 7);
}

#[test]
fn schedule_save_writes_the_well_known_key_and_overwrites() {
    let s = FakeSettings::default();
    save_report_schedule(&s, &ReportScheduleConfig::default()).unwrap();
    assert_eq!(s.keys(), vec![REPORT_SCHEDULE_SETTINGS_KEY.to_string()]);
    let raw = s
        .get_setting(REPORT_SCHEDULE_SETTINGS_KEY)
        .unwrap()
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["enabled"].as_bool(), Some(false));
    assert_eq!(parsed["cadence"], "daily");
    assert_eq!(parsed["timezone"], "UTC");

    let updated = ReportScheduleConfig {
        enabled: true,
        cadence: "monthly".to_string(),
        ..Default::default()
    };
    save_report_schedule(&s, &updated).unwrap();
    assert_eq!(s.keys().len(), 1, "overwrite, not a second key");
    let loaded = get_report_schedule(&s).unwrap().unwrap();
    assert!(loaded.enabled);
    assert_eq!(loaded.cadence, "monthly");
}

#[test]
fn schedule_store_failures_propagate() {
    let err = save_report_schedule(&FailingSettings, &ReportScheduleConfig::default())
        .expect_err("a failed write must surface");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    let err = get_report_schedule(&FailingSettings)
        .expect_err("a failed read must surface, not read as no schedule");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
}

// ── CSV writer failure propagation ───────────────────────────────
//
// The bundle writer maps every section write/flush error to
// `ExportError::Internal`; that only holds if the streaming cell/row
// writers surface a failed write instead of swallowing it. A writer
// that accepts `budget` bytes and then fails (disk full mid-export)
// must produce an error at every stage — opening quote, formula
// prefix, doubled quote, plain byte, closing quote, comma separator
// and trailing newline — never an `Ok` over a truncated cell, which
// the bundle writer would list as a complete file.

struct FailingWriter {
    budget: usize,
    written: Vec<u8>,
}

impl std::io::Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written.len() >= self.budget {
            return Err(std::io::Error::other("disk full"));
        }
        let take = buf.len().min(self.budget - self.written.len());
        self.written.extend_from_slice(&buf[..take]);
        Ok(take)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn write_csv_cell_surfaces_a_failure_at_every_stage() {
    // Quoted formula cell (quote, prefix, doubled quote stages),
    // prefixed unquoted cell, and a plain cell.
    for value in ["=a,\"b\"", "-5", "plain", "\t=2+5"] {
        let expected = csv_cell(value);
        for budget in 0..expected.len() {
            let mut w = FailingWriter {
                budget,
                written: Vec::new(),
            };
            let err = write_csv_cell(&mut w, value)
                .expect_err("a failed write must surface, not truncate silently");
            assert!(
                err.to_string().contains("disk full"),
                "value {value:?} budget {budget}: got {err}"
            );
            assert_eq!(
                w.written,
                expected.as_bytes()[..budget],
                "value {value:?} budget {budget}: partial output is a prefix"
            );
        }
        // Exactly enough room succeeds and matches the string escaper.
        let mut w = FailingWriter {
            budget: expected.len(),
            written: Vec::new(),
        };
        write_csv_cell(&mut w, value).unwrap();
        assert_eq!(w.written, expected.as_bytes());
    }
}

#[test]
fn write_csv_row_surfaces_a_failure_at_every_stage() {
    let cells = ["a,b", "=x", "plain"];
    let expected = format!("{}\n", csv_row(cells.iter().map(|c| c.to_string())));
    for budget in 0..expected.len() {
        let mut w = FailingWriter {
            budget,
            written: Vec::new(),
        };
        let err = write_csv_row(&mut w, cells)
            .expect_err("a failed row write must surface, not truncate silently");
        assert!(
            err.to_string().contains("disk full"),
            "budget {budget}: got {err}"
        );
        assert_eq!(
            w.written,
            expected.as_bytes()[..budget],
            "budget {budget}: partial output is a prefix"
        );
    }
}

#[test]
fn custom_report_end_date_refusal_propagates_without_querying() {
    // The end bound is checked in its own right, not only when it is
    // the start bound that is malformed: a bad end refuses naming
    // `end_date`, and no query runs.
    let store = FakeReportStore {
        refuse_dates: true,
        ..Default::default()
    };
    // Start bound absent, so the end check is the one that fires.
    let mut req = report_req("sales", &["id"]);
    req.end_date = Some("2026-13-40".to_string());
    let err = build_custom_report(&store, req).expect_err("bad end bound must refuse");
    assert!(
        matches!(
            err,
            ExportError::Validation {
                field: "end_date",
                ..
            }
        ),
        "got {err:?}"
    );
    assert_eq!(
        *store.date_checks.borrow(),
        vec![("end_date", "2026-13-40".to_string())]
    );
    assert!(store.queries.borrow().is_empty());
}

#[test]
fn write_csv_section_surfaces_header_row_and_flush_failures() {
    // The bundle writer's sections all go through this helper; a
    // failure at the header, a row, or the final flush must refuse
    // the export, never list a truncated section file as complete.
    let header: &[u8] = b"sku,name\n";
    let rows = vec![
        vec!["SKU-1".to_string(), "Widget".to_string()],
        vec!["=cmd".to_string(), "a,b".to_string()],
    ];
    let expected = "sku,name\nSKU-1,Widget\n'=cmd,\"a,b\"\n";
    for budget in 0..expected.len() {
        let mut w = FailingWriter {
            budget,
            written: Vec::new(),
        };
        let err = write_csv_section(&mut w, header, rows.clone())
            .expect_err("a failed section write must surface");
        assert!(
            matches!(err, ExportError::Internal(_)),
            "budget {budget}: got {err:?}"
        );
        assert!(
            err.to_string().contains("disk full"),
            "budget {budget}: got {err}"
        );
        assert_eq!(w.written, expected.as_bytes()[..budget]);
    }

    // Writes all land but the flush fails: still a refusal.
    struct FlushFailWriter(Vec<u8>);
    impl std::io::Write for FlushFailWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("disk full on flush"))
        }
    }
    let mut w = FlushFailWriter(Vec::new());
    let err =
        write_csv_section(&mut w, header, rows.clone()).expect_err("a failed flush must surface");
    assert!(err.to_string().contains("disk full on flush"), "got {err}");
    assert_eq!(w.0, expected.as_bytes());

    // Success writes the exact section bytes.
    let mut buf: Vec<u8> = Vec::new();
    write_csv_section(&mut buf, header, rows).unwrap();
    assert_eq!(buf, expected.as_bytes());
}

#[test]
fn bundle_csv_revenue_rows_carry_refund_cogs_and_net_for_conservation() {
    // The bundle rows carry cogs/gross/refund/net (rows.rs), but the CSV
    // writer emitted only gross total_minor: a refund-heavy day exported
    // as positive revenue with the refund and the negative net invisible,
    // so an accounting reader summing the CSV overstates revenue.
    let cases: [(i64, i64, i64); 4] = [
        (15_000, 9_000, 0),
        (10_000, 4_000, 25_000),
        (0, 0, 7_500),
        (9_000_000_000, 1, 2),
    ];
    let mut bundle = empty_bundle();
    for (i, (total, cogs, refund)) in cases.iter().enumerate() {
        bundle.daily_revenue.push(DailyRevenueRow {
            date: format!("2026-01-{:02}", i + 1),
            total_minor: *total,
            currency: "IDR".to_string(),
            sale_count: 1,
            cogs_minor: *cogs,
            gross_profit_minor: total - cogs,
            gross_margin_percent: 0.0,
            refund_minor: *refund,
            net_revenue_minor: total - refund,
        });
    }
    let scratch = kasirmu_test_support::ScratchDir::new("export-lib-conservation");
    let files = write_analytics_bundle_csv(&bundle, scratch.path().to_str().unwrap()).unwrap();
    let csv = read_exported(&files, "daily_revenue.csv");
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    assert_eq!(
        header,
        [
            "date",
            "total_minor",
            "currency",
            "sale_count",
            "cogs_minor",
            "gross_profit_minor",
            "gross_margin_percent",
            "refund_minor",
            "net_revenue_minor",
        ],
        "csv: {csv}"
    );
    // Round-trip: parse the exported cells back (stripping the deliberate
    // formula-neutralising quote on negative numbers) and check money
    // conservation from the file alone.
    let cell = |cells: &[&str], name: &str| -> i64 {
        let idx = header.iter().position(|h| *h == name).unwrap();
        cells[idx].trim_start_matches('\'').parse().unwrap()
    };
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect()).collect();
    assert_eq!(rows.len(), cases.len());
    for (cells, (total, cogs, refund)) in rows.iter().zip(cases.iter()) {
        assert_eq!(cells.len(), header.len(), "row: {cells:?}");
        assert_eq!(cell(cells, "total_minor"), *total);
        assert_eq!(cell(cells, "cogs_minor"), *cogs);
        assert_eq!(cell(cells, "refund_minor"), *refund);
        assert_eq!(cell(cells, "gross_profit_minor"), total - cogs);
        assert_eq!(cell(cells, "net_revenue_minor"), total - refund);
    }
}
