use super::*;
use crate::db::Store;
use crate::migrations;
use crate::{Cart, CartLine, Money, Sale, SaleStatus, Sku};

fn usd() -> crate::Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn seed_sale(conn: &rusqlite::Connection, sku: &str, qty: i64, unit_minor: i64) {
    let s = Store::new(conn);
    s.create_product(sku, sku, price(unit_minor), None, None, 100, None)
        .unwrap();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit_minor)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at = now.clone();
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
}

#[test]
fn analytics_bundle_empty_db() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let bundle = s
        .export_analytics_bundle(ExportConfig::default(), "test-tenant", "Test Store")
        .unwrap();
    assert_eq!(bundle.metadata.tenant_id, "test-tenant");
    assert_eq!(bundle.metadata.store_name, "Test Store");
    assert!(!bundle.metadata.exported_at.is_empty());
    assert!(!bundle.metadata.version.is_empty());
    assert!(bundle.daily_revenue.is_empty());
    assert!(bundle.weekly_revenue.is_empty());
    assert!(bundle.monthly_revenue.is_empty());
    assert!(bundle.top_products.is_empty());
    assert!(bundle.hourly_heatmap.is_empty());
    assert!(bundle.category_breakdown.is_empty());
    assert!(bundle.low_stock_alerts.is_empty());
    assert!(bundle.active_stock_alerts.is_empty());
    assert!(bundle.category_popularity.is_empty());
    assert!(bundle.category_forecast.is_empty());
}

#[test]
fn analytics_bundle_with_data() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "COFFEE", 2, 350);
    seed_sale(&conn, "BAGEL", 1, 450);

    let s = Store::new(&conn);
    let bundle = s
        .export_analytics_bundle(ExportConfig::default(), "", "My Store")
        .unwrap();

    assert_eq!(bundle.metadata.store_name, "My Store");
    assert_eq!(bundle.daily_revenue.len(), 1);
    assert_eq!(bundle.daily_revenue[0].total_minor, 1150);
    assert_eq!(bundle.daily_revenue[0].sale_count, 2);
    assert!(!bundle.weekly_revenue.is_empty());
    assert!(!bundle.monthly_revenue.is_empty());
    assert_eq!(bundle.top_products.len(), 2);
    assert!(!bundle.hourly_heatmap.is_empty());
    assert!(!bundle.category_breakdown.is_empty());
    // Both products land in the uncategorized bucket; the export must
    // carry the standings and a weekly forecast derived from the sales.
    assert_eq!(bundle.category_popularity.len(), 1);
    assert_eq!(bundle.category_popularity[0].product_count, 2);
    assert_eq!(bundle.category_popularity[0].top_products.len(), 2);
    assert_eq!(bundle.category_forecast.len(), 1);
    assert!(bundle.category_forecast[0].forecast_units > 0);
}

#[test]
fn analytics_bundle_serializable() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "TEA", 1, 200);

    let s = Store::new(&conn);
    let bundle = s
        .export_analytics_bundle(ExportConfig::default(), "t1", "S1")
        .unwrap();

    let json = serde_json::to_string_pretty(&bundle).unwrap();
    assert!(json.contains("\"tenant_id\": \"t1\""));
    assert!(json.contains("\"store_name\": \"S1\""));
    assert!(json.contains("\"daily_revenue\""));
    assert!(json.contains("\"top_products\""));
    assert!(json.contains("\"hourly_heatmap\""));
    assert!(json.contains("\"category_breakdown\""));
    assert!(json.contains("\"low_stock_alerts\""));
    assert!(json.contains("\"active_stock_alerts\""));
    assert!(json.contains("\"category_popularity\""));
    assert!(json.contains("\"category_forecast\""));
    assert!(json.contains("\"exported_at\""));
    assert!(json.contains("\"version\""));
}

#[test]
fn analytics_bundle_respects_date_range() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "LATTE", 1, 400);

    let s = Store::new(&conn);
    let bundle = s
        .export_analytics_bundle(
            ExportConfig {
                start_date: "2000-01-01".into(),
                end_date: "2000-01-31".into(),
                ..ExportConfig::default()
            },
            "",
            "",
        )
        .unwrap();

    // The sale was created today, which is outside the 2000 date range.
    assert!(bundle.daily_revenue.is_empty());
}

#[test]
fn analytics_bundle_respects_top_product_limit() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "A", 1, 100);
    seed_sale(&conn, "B", 1, 200);
    seed_sale(&conn, "C", 1, 300);

    let s = Store::new(&conn);
    let config = ExportConfig {
        top_product_limit: 2,
        ..ExportConfig::default()
    };
    let bundle = s.export_analytics_bundle(config, "", "").unwrap();

    assert_eq!(bundle.top_products.len(), 2);
    assert_eq!(bundle.top_products[0].sku, "C");
    assert_eq!(bundle.top_products[1].sku, "B");
}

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
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);

    // Initially no schedule
    let loaded = s.get_report_schedule().unwrap();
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
    s.save_report_schedule(&cfg).unwrap();

    // Load and verify
    let loaded = s.get_report_schedule().unwrap().unwrap();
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

// ── Custom report builder ──────────────────────────────────────

#[test]
fn custom_report_customers_dataset() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "customers".to_string(),
        columns: vec!["id".to_string(), "name".to_string(), "email".to_string()],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 3);
    assert_eq!(resp.columns[0], "id");
    assert_eq!(resp.columns[1], "name");
    assert_eq!(resp.columns[2], "email");
}

#[test]
fn custom_report_staff_dataset() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "staff".to_string(),
        columns: vec![
            "username".to_string(),
            "display_name".to_string(),
            "is_active".to_string(),
        ],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 3);
    assert_eq!(resp.columns[0], "username");
    assert_eq!(resp.columns[1], "display_name");
    assert_eq!(resp.columns[2], "is_active");
}

#[test]
fn custom_report_tax_rates_dataset() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "tax_rates".to_string(),
        columns: vec!["name".to_string(), "rate_bps".to_string()],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 2);
    assert_eq!(resp.columns[0], "name");
    assert_eq!(resp.columns[1], "rate_bps");
}

#[test]
fn custom_report_rejects_a_malformed_date_bound() {
    // Every other date-bounded report validates its bounds with
    // `check_date_bound` before the query runs, because SQLite compares a
    // garbage boundary as a plain string: it matches no row and the report
    // comes back EMPTY with no error at all — the failure shape this repo
    // treats as the worst kind, since nothing errors and the numbers just read
    // zero. This builder is the IPC door for a user-typed range
    // (`build_custom_report_scoped`), and it forwarded the bounds unvalidated.
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "sales".to_string(),
        columns: vec!["id".to_string()],
        start_date: Some("2026-13-45".to_string()),
        end_date: Some("2026-12-31".to_string()),
        limit: None,
        offset: None,
    };
    let err = s
        .build_custom_report(req)
        .expect_err("a malformed start_date must be rejected, not silently empty the report");
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "expected a validation error naming the bad bound, got {err:?}"
    );
}

#[test]
fn custom_report_shifts_dataset() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "shifts".to_string(),
        columns: vec![
            "id".to_string(),
            "status".to_string(),
            "total_sales_minor".to_string(),
        ],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 3);
    assert_eq!(resp.columns[0], "id");
    assert_eq!(resp.columns[1], "status");
    assert_eq!(resp.columns[2], "total_sales_minor");
}

#[test]
fn custom_report_shifts_date_filter_uses_opened_at() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    // Date-filtered query on shifts should use opened_at, not created_at.
    let req = CustomReportRequest {
        dataset: "shifts".to_string(),
        columns: vec!["id".to_string(), "status".to_string()],
        start_date: Some("2026-01-01".to_string()),
        end_date: Some("2026-12-31".to_string()),
        limit: None,
        offset: None,
    };
    // Should not error — if it used created_at against shifts table, the
    // SQL would be invalid since shifts has opened_at, not created_at.
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 2);
    assert!(resp.rows.is_empty(), "shifts table empty at test time");
}

#[test]
fn custom_report_unknown_dataset() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "nonexistent".to_string(),
        columns: vec!["id".to_string()],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let err = s.build_custom_report(req).unwrap_err();
    assert!(
        format!("{err}").contains("unknown dataset")
            || format!("{err}").contains("validation error"),
        "got: {err}"
    );
}

#[test]
fn custom_report_invalid_columns_are_refused() {
    // THIS TEST USED TO PIN THE BUG. It was `custom_report_invalid_columns_filtered`
    // and asserted that an unknown column came back dropped
    // (`resp.columns == vec!["id"]`) — so the silent-narrowing behaviour had a
    // green test standing behind it, which is why
    // `COLUMN-WHITELIST-SILENT-DROP-01` survived. The contract is now the
    // opposite: a name the dataset lacks is a caller error, refused with the
    // supported list, because a silently dropped column produces a report that
    // looks complete and is not (`password_hash` here is a *security* column a
    // caller might believe was exported).
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "sales".to_string(),
        columns: vec!["id".to_string(), "password_hash".to_string()],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let err = s.build_custom_report(req).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "columns");
            assert!(
                message.contains("password_hash"),
                "unhelpful message: {message}"
            );
            assert!(
                message.contains("total_minor"),
                "must list what IS supported: {message}"
            );
        }
        other => panic!("expected a Validation on `columns`, got {other:?}"),
    }
}

#[test]
fn custom_report_truncated_means_rows_were_withheld() {
    // `truncated` answers "is there more than you asked for". Asking for
    // exactly the number of rows that exist must say no: with the query
    // fetching only `limit` rows, "everything was returned" and "there is
    // more" are literally the same observation, so the flag has to be decided
    // by asking for one row past the page.
    let conn = migrations::fresh_db();
    seed_sale(&conn, "A", 1, 100);
    seed_sale(&conn, "B", 1, 100);
    seed_sale(&conn, "C", 1, 100);
    let s = Store::new(&conn);

    let req = |limit: u32| CustomReportRequest {
        dataset: "sales".to_string(),
        columns: vec!["id".to_string()],
        start_date: None,
        end_date: None,
        limit: Some(limit),
        offset: None,
    };

    let exact = s.build_custom_report(req(3)).unwrap();
    assert_eq!(exact.rows.len(), 3);
    assert!(
        !exact.truncated,
        "a page that exactly fills the limit withheld nothing"
    );

    // The genuine truncation case must still report it, and still cap the page.
    let capped = s.build_custom_report(req(2)).unwrap();
    assert_eq!(
        capped.rows.len(),
        2,
        "the page must stay capped at the limit"
    );
    assert!(capped.truncated, "a third row existed and was withheld");
}

#[test]
fn custom_report_sales_basic() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "A", 1, 100);
    seed_sale(&conn, "B", 2, 200);

    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "sales".to_string(),
        columns: vec![
            "id".to_string(),
            "total_minor".to_string(),
            "status".to_string(),
        ],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 3);
    assert_eq!(resp.rows.len(), 2);
    // Each row has 3 columns
    assert!(resp.rows.iter().all(|r| r.len() == 3));
}

#[test]
fn custom_report_inventory_columns() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "inventory".to_string(),
        columns: vec![
            "sku".to_string(),
            "name".to_string(),
            "price_minor".to_string(),
        ],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 3);
    // All three columns must be present header order
    assert_eq!(resp.columns[0], "sku");
    assert_eq!(resp.columns[1], "name");
    assert_eq!(resp.columns[2], "price_minor");
}

#[test]
fn custom_report_empty_columns_returns_empty() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "X", 1, 50);
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "sales".to_string(),
        columns: vec![],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert!(resp.columns.is_empty());
    assert!(resp.rows.is_empty());
}

// ── CSV export ─────────────────────────────────────────────────

#[test]
fn csv_export_creates_files() {
    let conn = migrations::fresh_db();
    seed_sale(&conn, "LATTE", 1, 400);

    let s = Store::new(&conn);
    let bundle = s
        .export_analytics_bundle(ExportConfig::default(), "t1", "S1")
        .unwrap();

    // The guard owns the directory and deletes it on drop; it stays alive
    // until after the writes and the assertions below.
    let scratch = kasirmu_test_support::ScratchDir::new("oz-pos-test-csv");
    let tmp = scratch.path();
    let files = write_analytics_bundle_csv(&bundle, tmp.to_str().unwrap()).unwrap();

    // Should have created at least metadata.json + daily_revenue.csv + top_products.csv + heatmap + categories
    assert!(files.iter().any(|f| f.ends_with("metadata.json")));
    assert!(files.iter().any(|f| f.ends_with("daily_revenue.csv")));
    assert!(files.iter().any(|f| f.ends_with("top_products.csv")));
    // The popularity standings + forecast ride the export too.
    assert!(files.iter().any(|f| f.ends_with("category_popularity.csv")));
    assert!(files.iter().any(|f| f.ends_with("category_forecast.csv")));
}

#[test]
fn csv_export_empty_bundle_writes_metadata_only() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let bundle = s
        .export_analytics_bundle(ExportConfig::default(), "", "")
        .unwrap();

    // The guard owns the directory and deletes it on drop, after the write.
    let scratch = kasirmu_test_support::ScratchDir::new("oz-pos-test-csv-empty");
    let tmp = scratch.path();
    let files = write_analytics_bundle_csv(&bundle, tmp.to_str().unwrap()).unwrap();

    // Only metadata.json should be written (bundle is empty)
    assert_eq!(files.len(), 1);
    assert!(files[0].ends_with("metadata.json"));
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

// ── REP-07: Custom report pagination ──────────────────────────────

#[test]
fn custom_report_unbounded_without_limit() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);

    // Create 150 products to test unbounded results
    for i in 0..150 {
        let sku = format!("PROD{i:03}");
        s.create_product(&sku, &sku, price(100), None, None, 100, None)
            .unwrap();
    }

    // Request without limit should return all rows (current behavior - unbounded)
    let req = CustomReportRequest {
        dataset: "inventory".to_string(),
        columns: vec!["sku".to_string(), "name".to_string()],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 2);
    assert_eq!(resp.rows.len(), 150); // All 150 products returned
    assert!(!resp.truncated, "without limit, should not be truncated");
}

#[test]
fn custom_report_respects_limit() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);

    // Create 150 products
    for i in 0..150 {
        let sku = format!("PROD{i:03}");
        s.create_product(&sku, &sku, price(100), None, None, 100, None)
            .unwrap();
    }

    // Request with limit=50 should return only 50 rows
    let req = CustomReportRequest {
        dataset: "inventory".to_string(),
        columns: vec!["sku".to_string(), "name".to_string()],
        start_date: None,
        end_date: None,
        limit: Some(50),
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 2);
    assert_eq!(resp.rows.len(), 50);
    assert!(
        resp.truncated,
        "with limit < total rows, should be truncated"
    );
}

#[test]
fn custom_report_respects_offset_and_limit() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);

    // Create 150 products
    for i in 0..150 {
        let sku = format!("PROD{i:03}");
        s.create_product(&sku, &sku, price(100), None, None, 100, None)
            .unwrap();
    }

    // Request with offset=50, limit=50 should return rows 51-100
    let req = CustomReportRequest {
        dataset: "inventory".to_string(),
        columns: vec!["sku".to_string(), "name".to_string()],
        start_date: None,
        end_date: None,
        limit: Some(50),
        offset: Some(50),
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 2);
    assert_eq!(resp.rows.len(), 50);
    assert!(resp.truncated);
    // First row should be PROD050 (0-indexed)
    assert_eq!(resp.rows[0][0], "PROD050");
}

#[test]
fn custom_report_limit_clamped_to_max() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);

    // Create 150 products
    for i in 0..150 {
        let sku = format!("PROD{i:03}");
        s.create_product(&sku, &sku, price(100), None, None, 100, None)
            .unwrap();
    }

    // Request with limit=10000 (exceeds max) should be clamped to 1000
    // But we only have 150 products, so we get all 150 (not truncated)
    let req = CustomReportRequest {
        dataset: "inventory".to_string(),
        columns: vec!["sku".to_string(), "name".to_string()],
        start_date: None,
        end_date: None,
        limit: Some(10000),
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert_eq!(resp.columns.len(), 2);
    // Should be clamped to MAX_LIMIT (1000) but we only have 150 products
    assert_eq!(resp.rows.len(), 150);
    assert!(
        !resp.truncated,
        "should not be truncated when total < clamped limit"
    );
}

#[test]
fn csv_cell_escaping() {
    assert_eq!(csv_cell("hello"), "hello");
    assert_eq!(csv_cell("hello, world"), "\"hello, world\"");
    assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
}

/// The end-date bound must not drop the END DATE'S OWN rows.
///
/// The bound is a TEXT comparison against `sales.created_at`, which defaults to
/// `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')` — a `T` at index 10. The bound used to
/// be `"{date} 23:59:59"`, whose index 10 is a SPACE, and `' '` (0x20) sorts
/// below `'T'` (0x54): every row stamped on the end date compared GREATER than
/// the bound and was silently dropped. A one-day custom report therefore came
/// back empty while the row plainly existed — the worst shape of false negative
/// in a report, because nothing errors and the totals just read zero.
///
/// The raw-SQL control is the point of the second assertion: it runs the exact
/// old predicate and shows zero, so the test distinguishes the fixed code from
/// the comparison that was actually wrong rather than from a broken fixture.
#[test]
fn a_custom_report_includes_rows_from_its_own_end_date() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    seed_sale(&conn, "sku-1", 1, 1000);
    conn.execute(
        "UPDATE sales SET created_at = '2026-06-15T10:00:00.000Z'",
        [],
    )
    .unwrap();

    let req = |start: Option<&str>, end: Option<&str>| CustomReportRequest {
        dataset: "sales".into(),
        columns: vec!["id".into()],
        start_date: start.map(str::to_string),
        end_date: end.map(str::to_string),
        limit: None,
        offset: None,
    };

    // The regression: the end date IS the row's own day.
    let same_day = s
        .build_custom_report(req(Some("2026-06-15"), Some("2026-06-15")))
        .unwrap();
    assert_eq!(
        same_day.rows.len(),
        1,
        "a report ending on the row's own day must include it"
    );

    // A wider window still includes it, and a window AFTER the day still excludes it.
    let month = s
        .build_custom_report(req(Some("2026-06-01"), Some("2026-06-30")))
        .unwrap();
    assert_eq!(month.rows.len(), 1);

    // The exclusive bound must not over-include: a row at midnight of the day
    // AFTER the end date belongs to that next day, not to this range.
    conn.execute(
        "UPDATE sales SET created_at = '2026-06-16T00:00:00.000Z'",
        [],
    )
    .unwrap();
    let still_same_day = s
        .build_custom_report(req(Some("2026-06-15"), Some("2026-06-15")))
        .unwrap();
    assert_eq!(
        still_same_day.rows.len(),
        0,
        "the next day's midnight is outside a range ending 2026-06-15"
    );
    // Restore the stamp for the control below.
    conn.execute(
        "UPDATE sales SET created_at = '2026-06-15T10:00:00.000Z'",
        [],
    )
    .unwrap();
    let later = s
        .build_custom_report(req(Some("2026-07-01"), Some("2026-07-31")))
        .unwrap();
    assert_eq!(later.rows.len(), 0, "a later window must not match");

    // The old bound, verbatim, is what dropped the row — so this pins the
    // MECHANISM and not merely the outcome.
    let old_bound: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sales
              WHERE created_at >= '2026-06-15' AND created_at <= '2026-06-15 23:59:59'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        old_bound, 0,
        "the space-separated bound is what excluded the row"
    );
}

/// The export range is in STORE-LOCAL days, and agrees with the report screens.
///
/// REP-03: every date-bucketed report resolves the store's timezone and buckets
/// on the LOCAL calendar day. This filter used to compare the raw UTC column
/// against the operator's date, so an `Asia/Jakarta` (UTC+7) store disagreed
/// with its own report screens about which day a late-evening sale belongs to:
/// a sale at `2026-07-31T20:00:00.000Z` is 1 August locally, the reports path
/// said August, and this filter said July.
///
/// The fix adopts the reports idiom — `DATE(col, tz) BETWEEN start AND end` — so
/// the test asserts BOTH halves: the local day is right, and the two surfaces
/// give the same answer. The second half matters on its own, because a future
/// change could fix this filter into a third idiom that is locally correct and
/// still inconsistent with the reports a user reads beside it.
#[test]
fn a_custom_report_filters_in_store_local_days() {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    let s = Store::new(&conn);
    // Configure a non-UTC store the way the setup wizard does.
    conn.execute(
        "UPDATE locations SET timezone = 'Asia/Jakarta' WHERE is_primary = 1",
        [],
    )
    .unwrap();
    assert_eq!(s.tz_modifier(), "+07:00", "the fixture store is UTC+7");

    seed_sale(&conn, "sku-tz", 1, 1000);
    // 20:00Z is 03:00 on 1 August in WIB, so the LOCAL day is 1 August.
    conn.execute(
        "UPDATE sales SET created_at = '2026-07-31T20:00:00.000Z'",
        [],
    )
    .unwrap();

    let req = |start: &str, end: &str| CustomReportRequest {
        dataset: "sales".into(),
        columns: vec!["id".into()],
        start_date: Some(start.into()),
        end_date: Some(end.into()),
        limit: None,
        offset: None,
    };

    let july = s
        .build_custom_report(req("2026-07-01", "2026-07-31"))
        .unwrap();
    let august = s
        .build_custom_report(req("2026-08-01", "2026-08-31"))
        .unwrap();
    assert_eq!(
        (july.rows.len(), august.rows.len()),
        (0, 1),
        "the sale belongs to the LOCAL August, not to UTC July"
    );

    // And the report screens answer the same way for the same store and day.
    assert_eq!(
        (
            s.payment_method_breakdown("2026-07-01", "2026-07-31")
                .unwrap()
                .len(),
            s.payment_method_breakdown("2026-08-01", "2026-08-31")
                .unwrap()
                .len(),
        ),
        (0, 1),
        "the export filter and the report screens must not disagree"
    );
}

#[test]
fn custom_report_refuses_an_unknown_column_instead_of_dropping_it() {
    // The column whitelist filtered with `filter_map` and simply DROPPED
    // anything it did not recognise. A caller asking for `currency` on the
    // `sales` dataset therefore got a successful response with the column
    // silently gone — the export reads as complete while missing the very
    // field a money column needs to be interpretable, which is how
    // `CSV-EXPORT-SUMS-MIXED-CURRENCIES-01` produced a currency-less file. A
    // request naming a column the dataset does not have is a caller error and
    // must be refused, not quietly narrowed.
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "sales".to_string(),
        columns: vec!["id".to_string(), "currency".to_string()],
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let err = s.build_custom_report(req).unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "columns"),
        "expected a Validation on `columns`, got {err:?}"
    );
}

#[test]
fn custom_report_with_no_columns_is_still_an_empty_response() {
    // The refusal above must not swallow the legitimate "ask for nothing"
    // shape: an empty column list answers with no columns and no rows.
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let req = CustomReportRequest {
        dataset: "sales".to_string(),
        columns: Vec::new(),
        start_date: None,
        end_date: None,
        limit: None,
        offset: None,
    };
    let resp = s.build_custom_report(req).unwrap();
    assert!(resp.columns.is_empty());
    assert!(resp.rows.is_empty());
    assert!(!resp.truncated);
}

#[test]
fn custom_report_pages_have_a_total_order() {
    // REPORT-PAGINATOR-NO-ORDER-01: the custom-report query appended
    // `LIMIT ? OFFSET ?` with NO `ORDER BY`, so a page was whatever order the
    // planner happened to emit — insertion order here, index order if a filter
    // makes the planner choose one. Offset paging over an unordered query is
    // not a partition: two pages can overlap or skip rows once the underlying
    // scan order differs from the previous call's.
    //
    // The ids are forced to sort OPPOSITE to insertion order so the two orders
    // cannot coincide: insertion is z, m, a.
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    for name in ["Zed", "Mid", "Alf"] {
        s.create_customer(name, None, None, None).unwrap();
    }
    conn.execute("UPDATE customers SET id = 'c-zzz' WHERE name = 'Zed'", [])
        .unwrap();
    conn.execute("UPDATE customers SET id = 'c-mmm' WHERE name = 'Mid'", [])
        .unwrap();
    conn.execute("UPDATE customers SET id = 'c-aaa' WHERE name = 'Alf'", [])
        .unwrap();

    let req = |offset: u32| CustomReportRequest {
        dataset: "customers".to_string(),
        columns: vec!["id".to_string(), "name".to_string()],
        start_date: None,
        end_date: None,
        limit: Some(2),
        offset: Some(offset),
    };
    let page1 = s.build_custom_report(req(0)).unwrap();
    let page2 = s.build_custom_report(req(2)).unwrap();
    assert_eq!(page1.rows.len(), 2);
    assert_eq!(page2.rows.len(), 1);
    let names: Vec<&str> = page1
        .rows
        .iter()
        .chain(page2.rows.iter())
        .map(|r| r[1].as_str())
        .collect();
    assert_eq!(
        names,
        vec!["Alf", "Mid", "Zed"],
        "pages must be ordered by the dataset key, so page 2 continues where page 1 stopped"
    );
}
