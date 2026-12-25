//! Coverage pins for the pre-network halves of `cloud_destination`:
//! NDJSON shaping, identifier boundaries, seal/unseal refusal paths and
//! corrupt stored configs. The warehouse HTTP shells themselves need a
//! live endpoint and stay uncovered; everything that can refuse or
//! transform before a socket opens is pinned here.

use super::*;
use crate::test_support::FakeSettings;
use crate::{
    AnalyticsBundle, CategoryBreakdownRow, CategoryForecastRow, CategoryPopularityRow,
    CategoryTopProduct, DailyRevenueRow, ExportMetadata, HourlyHeatmapRow, LowStockAlert,
    MonthlyRevenueRow, SettingsStore, StockAlertEvent, TopProductRow, WeeklyRevenueRow,
};

fn full_bundle() -> AnalyticsBundle {
    AnalyticsBundle {
        metadata: ExportMetadata {
            exported_at: "2026-12-26T00:00:00.000Z".to_string(),
            tenant_id: "tenant-1".to_string(),
            store_name: "Toko Uji".to_string(),
            version: "0.0.43".to_string(),
        },
        daily_revenue: vec![DailyRevenueRow {
            date: "2026-12-25".into(),
            total_minor: 150_000,
            currency: "IDR".into(),
            sale_count: 3,
            cogs_minor: 90_000,
            gross_profit_minor: 60_000,
            gross_margin_percent: 40.0,
            refund_minor: 0,
            net_revenue_minor: 150_000,
        }],
        weekly_revenue: vec![WeeklyRevenueRow {
            week_start: "2026-12-21".into(),
            total_minor: 900_000,
            currency: "IDR".into(),
            sale_count: 20,
            cogs_minor: 500_000,
            gross_profit_minor: 400_000,
            gross_margin_percent: 44.4,
            refund_minor: 10_000,
            net_revenue_minor: 890_000,
        }],
        monthly_revenue: vec![MonthlyRevenueRow {
            month: "2026-12".into(),
            total_minor: 3_000_000,
            currency: "IDR".into(),
            sale_count: 80,
            cogs_minor: 1_800_000,
            gross_profit_minor: 1_200_000,
            gross_margin_percent: 40.0,
            refund_minor: 0,
            net_revenue_minor: 3_000_000,
        }],
        top_products: vec![TopProductRow {
            currency: "IDR".into(),
            product_id: "p1".into(),
            sku: "SKU-1".into(),
            name: "Kopi".into(),
            total_qty: 12,
            total_minor: 240_000,
            cogs_minor: 120_000,
            gross_profit_minor: 120_000,
            gross_margin_percent: 50.0,
        }],
        hourly_heatmap: vec![HourlyHeatmapRow {
            currency: "IDR".into(),
            day_of_week: 5,
            hour: 9,
            total_minor: 75_000,
            sale_count: 2,
        }],
        category_breakdown: vec![CategoryBreakdownRow {
            currency: "IDR".into(),
            category_id: Some("cat-1".into()),
            category_name: "Minuman".into(),
            total_minor: 240_000,
            sale_count: 12,
            percentage: 16.0,
        }],
        low_stock_alerts: vec![LowStockAlert {
            product_id: "p2".into(),
            sku: "SKU-2".into(),
            name: "Gula".into(),
            current_qty: 2,
            threshold: 5,
            currency: "IDR".into(),
            price_minor: 15_000,
            cost_minor: 10_000,
        }],
        active_stock_alerts: vec![StockAlertEvent {
            id: "evt-1".into(),
            threshold_id: "th-1".into(),
            product_id: "p2".into(),
            location_id: "loc-1".into(),
            current_qty: 2,
            threshold: 5,
            status: "active".into(),
            triggered_at: "2026-12-25T01:00:00Z".into(),
            acknowledged_at: None,
            resolved_at: None,
            acknowledged_by: None,
            product_sku: "SKU-2".into(),
            product_name: "Gula".into(),
        }],
        category_popularity: vec![CategoryPopularityRow {
            category_id: "cat-1".into(),
            category_name: Some("Minuman".into()),
            product_count: 4,
            mean_score: 0.75,
            catalog_ratio: 1.5,
            top_products: vec![CategoryTopProduct {
                sku: "SKU-1".into(),
                name: "Kopi".into(),
                popularity_score: 0.9,
                rank: 1,
                percentile: 1.0,
            }],
        }],
        category_forecast: vec![CategoryForecastRow {
            category_id: "cat-1".into(),
            category_name: None,
            forecast_units: 30,
            trend_per_period: 1.25,
            recent_avg_units: 25.0,
        }],
    }
}

#[test]
fn bundle_to_ndjson_emits_one_stamped_row_per_report_type() {
    let rows = bundle_to_ndjson(&full_bundle());
    let types: Vec<&str> = rows
        .iter()
        .map(|r| r["report_type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        [
            "daily_revenue",
            "weekly_revenue",
            "monthly_revenue",
            "top_products",
            "hourly_heatmap",
            "category_breakdown",
            "low_stock_alerts",
            "active_stock_alerts",
            "category_popularity",
            "category_forecast",
        ]
    );
    for row in &rows {
        assert_eq!(row["exported_at"], "2026-12-26T00:00:00.000Z");
        assert_eq!(row["tenant_id"], "tenant-1");
        assert_eq!(row["store_name"], "Toko Uji");
        assert_eq!(row["version"], "0.0.43");
        assert!(row["data"].is_object(), "row payload missing: {row}");
    }
    // Spot-check payloads survive verbatim, money as integer minor units.
    assert_eq!(rows[0]["data"]["total_minor"], 150_000);
    assert_eq!(rows[0]["data"]["date"], "2026-12-25");
    assert_eq!(rows[3]["data"]["sku"], "SKU-1");
    assert_eq!(rows[8]["data"]["top_products"][0]["rank"], 1);
    assert_eq!(rows[9]["data"]["forecast_units"], 30);
}

#[test]
fn bundle_to_ndjson_keeps_every_row_of_a_multi_row_report() {
    let mut bundle = full_bundle();
    bundle.daily_revenue.push(bundle.daily_revenue[0].clone());
    bundle.daily_revenue.push(bundle.daily_revenue[0].clone());
    let rows = bundle_to_ndjson(&bundle);
    assert_eq!(rows.len(), 12);
    assert_eq!(
        rows.iter()
            .filter(|r| r["report_type"] == "daily_revenue")
            .count(),
        3
    );
}

// ── Identifier boundaries ────────────────────────────────────────────────

#[test]
fn sql_identifier_length_and_leading_character_boundaries() {
    let max = "a".repeat(255);
    assert!(snowflake_insert_statement(&max, "SC", "T", 1).is_ok());
    let over = "a".repeat(256);
    let err = snowflake_insert_statement(&over, "SC", "T", 1).unwrap_err();
    assert!(matches!(
        err,
        ExportError::Validation {
            field: "database",
            ..
        }
    ));
    for bad in ["1TABLE", "-TABLE", "TAB LE", "TAB\tLE", "TÄBLE", ""] {
        assert!(
            snowflake_insert_statement("DB", "SC", bad, 1).is_err(),
            "{bad:?} must be refused"
        );
    }
    // Zero rows is a shape the caller never sends (empty bundles return
    // early); pin what it produces rather than leave it undefined.
    let sql = snowflake_insert_statement("DB", "SC", "T", 0).unwrap();
    assert!(sql.ends_with("VALUES ;"), "got: {sql}");
}

#[test]
fn gcp_project_id_length_and_character_boundaries() {
    let max = "a".repeat(63);
    assert!(bigquery_insert_url(&max, "ds", "tb").is_ok());
    let over = "a".repeat(64);
    let err = bigquery_insert_url(&over, "ds", "tb").unwrap_err();
    assert!(matches!(
        err,
        ExportError::Validation {
            field: "project_id",
            ..
        }
    ));
    for bad in ["1proj", "proj$", "proj.", "proj:eu", "pröj", "-proj"] {
        assert!(
            bigquery_insert_url(bad, "ds", "tb").is_err(),
            "{bad:?} must be refused"
        );
    }
    // Hyphens are project-only: dataset/table keep the SQL grammar.
    let err = bigquery_insert_url("proj", "my-dataset", "tb").unwrap_err();
    assert!(matches!(
        err,
        ExportError::Validation {
            field: "dataset",
            ..
        }
    ));
    let err = bigquery_insert_url("proj", "ds", "my-table").unwrap_err();
    assert!(matches!(
        err,
        ExportError::Validation { field: "table", .. }
    ));
}

// ── Seal / unseal refusal paths ──────────────────────────────────────────

fn bq_config(key: &str) -> CloudExportConfig {
    CloudExportConfig {
        enabled: true,
        destination: ExportDestination::BigQuery(BigQueryConfig::new(
            "proj", "ds", "tbl", key, "US",
        )),
        include_all_reports: true,
        report_types: Vec::new(),
    }
}

fn sf_config(password: &str) -> CloudExportConfig {
    CloudExportConfig {
        enabled: true,
        destination: ExportDestination::Snowflake(SnowflakeConfig::new(
            "https://acct.snowflakecomputing.com",
            "WH",
            "DB",
            "SCHEMA",
            "TABLE",
            "svc_user",
            password,
        )),
        include_all_reports: true,
        report_types: Vec::new(),
    }
}

fn tamper(sealed: &str) -> String {
    let mut bytes: Vec<u8> = sealed.bytes().collect();
    let i = bytes.len() - 5;
    bytes[i] = if bytes[i] == b'A' { b'B' } else { b'A' };
    String::from_utf8(bytes).unwrap()
}

#[test]
fn seal_unseal_round_trip_preserves_every_field() {
    for cfg in [bq_config("a2V5LWJ5dGVz"), sf_config("hunter2")] {
        let sealed = seal_cloud_export_credentials(&cfg).unwrap();
        let back = unseal_cloud_export_credentials(sealed).unwrap();
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            serde_json::to_string(&cfg).unwrap()
        );
    }
    // Empty credentials seal and return empty, not an error: the
    // refusal for a blank credential belongs to export validation.
    let sealed = seal_cloud_export_credentials(&sf_config("")).unwrap();
    let back = unseal_cloud_export_credentials(sealed).unwrap();
    match back.destination {
        ExportDestination::Snowflake(cfg) => assert_eq!(cfg.password, ""),
        _ => panic!("expected Snowflake"),
    }
}

#[test]
fn tampered_ciphertext_is_refused_for_both_destinations() {
    let sealed = seal_cloud_export_credentials(&bq_config("c2VjcmV0")).unwrap();
    let ExportDestination::BigQuery(mut inner) = sealed.destination.clone() else {
        panic!("expected BigQuery")
    };
    inner.service_account_key_b64 = tamper(&inner.service_account_key_b64);
    let mut cfg = sealed.clone();
    cfg.destination = ExportDestination::BigQuery(inner);
    let err = unseal_cloud_export_credentials(cfg).unwrap_err();
    assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
    assert!(err.to_string().contains("BigQuery"), "got: {err}");

    let sealed = seal_cloud_export_credentials(&sf_config("hunter2")).unwrap();
    let ExportDestination::Snowflake(mut inner) = sealed.destination.clone() else {
        panic!("expected Snowflake")
    };
    inner.password = tamper(&inner.password);
    let mut cfg = sealed;
    cfg.destination = ExportDestination::Snowflake(inner);
    let err = unseal_cloud_export_credentials(cfg).unwrap_err();
    assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
    assert!(err.to_string().contains("Snowflake"), "got: {err}");
}

#[test]
fn a_credential_sealed_under_another_family_is_refused() {
    // Wrong key, honestly constructed: a real ciphertext from the SMTP
    // at-rest family must not unseal as a cloud-export credential.
    let foreign = kasirmu_crypto::encrypt_smtp_at_rest("hunter2").unwrap();
    let err = unseal_cloud_export_credentials(sf_config(&foreign)).unwrap_err();
    assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
}

#[test]
fn legacy_plaintext_bigquery_key_passes_through_unseal() {
    let back = unseal_cloud_export_credentials(bq_config("legacy-plain-key")).unwrap();
    match back.destination {
        ExportDestination::BigQuery(cfg) => {
            assert_eq!(cfg.service_account_key_b64, "legacy-plain-key")
        }
        _ => panic!("expected BigQuery"),
    }
}

// ── Save / get against corrupt stored values ─────────────────────────────

#[test]
fn get_with_nothing_stored_is_none_not_an_error() {
    let s = FakeSettings::default();
    assert!(get_cloud_export_config(&s).unwrap().is_none());
}

#[test]
fn get_refuses_corrupt_stored_values() {
    for raw in [
        "not json at all",
        "",
        "{\"enabled\":true}",
        "{\"enabled\":\"yes\",\"destination\":{},\"include_all_reports\":true,\"report_types\":[]}",
        "[1,2,3]",
        "null",
    ] {
        let s = FakeSettings::default();
        s.set_setting(CLOUD_EXPORT_SETTINGS_KEY, raw).unwrap();
        let err = get_cloud_export_config(&s)
            .err()
            .unwrap_or_else(|| panic!("{raw:?} must be refused"));
        assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
    }
}

#[test]
fn get_refuses_a_stored_config_whose_credential_was_tampered() {
    let s = FakeSettings::default();
    save_cloud_export_config(&s, &sf_config("hunter2")).unwrap();
    let raw = s.get_setting(CLOUD_EXPORT_SETTINGS_KEY).unwrap().unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let sealed = value["destination"]["Snowflake"]["password"]
        .as_str()
        .unwrap()
        .to_string();
    value["destination"]["Snowflake"]["password"] = serde_json::Value::String(tamper(&sealed));
    s.set_setting(CLOUD_EXPORT_SETTINGS_KEY, &value.to_string())
        .unwrap();
    assert!(get_cloud_export_config(&s).is_err());
}

#[test]
fn save_then_get_preserves_non_credential_fields() {
    let s = FakeSettings::default();
    let mut cfg = sf_config("hunter2");
    cfg.include_all_reports = false;
    cfg.report_types = vec!["daily_revenue".into()];
    save_cloud_export_config(&s, &cfg).unwrap();
    let back = get_cloud_export_config(&s).unwrap().unwrap();
    assert!(back.enabled);
    assert!(!back.include_all_reports);
    assert_eq!(back.report_types, ["daily_revenue"]);
    // Only the cloud-export key was written.
    assert_eq!(s.keys(), [CLOUD_EXPORT_SETTINGS_KEY.to_string()]);
}
