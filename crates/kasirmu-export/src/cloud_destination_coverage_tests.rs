//! Coverage pins for cloud_destination: NDJSON shaping, identifier
//! boundaries, seal/unseal refusal paths, corrupt stored configs, and
//! the warehouse login/batch/classify orchestration over a scripted
//! transport, and the reqwest socket shell over a loopback server.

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
    let rows = bundle_to_ndjson(&full_bundle()).unwrap();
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
    let rows = bundle_to_ndjson(&bundle).unwrap();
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

// ── Extracted request/response shaping ───────────────────────────────────

/// Throwaway RSA key generated for these tests only; it protects nothing.
const TEST_RSA_PEM: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCju0D5WxI+Afst\nqqIOIKQk5Wt1vSzV+7uAQWNWZNrmimgW5UTx6WF6UlnH0Jq2DY44PfGEMEbFlFF7\nXxS6MXWIbsFFRk9SxGXqgENKjLm0Cwf98eZO/9f3AxGk6RH8MvWNQIka6cvHNAeo\nHtAPUUUvGzkI5OGjuvdLfi5A2NRrV29H6scJgEenQxlihJPAtG2n2406Ri068LDv\n79qbp/dvE7+h7r37e50vzT4DRNfrDfvvNWsDai8F16rE4TisgHANpP5NafgMKyAq\nuQFvSaYBTV2DPSkQo1uRRaE7LK5GWAO/vVKJfuqcfyJPntsTsY+B0WDv5LYLgW8q\nORNBjfovAgMBAAECggEAAQ/fXMt+XNHj779tH0+22FB3Nz0RZgbPdwCXtUTLOUTg\n9KD5RhCwJz2ms+soOacB97+k+a7m7KjBvCTseKv98a7Y5IYSSu8eySJFUE+cEz18\nrVyIVgG7T7Nz81WM7JpR4bsXDY0gIm0y4WHF3yIkD4RncR/h3f41J1C2uCJtEVGy\nQNmc4XaS4m3bPf8hF4E2LTvKBZRAtOyC8JufSf4N3miNRcJAsji1dqCXJ6NBXlGs\njt9j7f90HxD2+6aR8UVJX26nO+Xk8mdySr+LJJPyf8OZc+VYjP2onqUCPfVXgSBL\nRTAv2C6hgxyq8IRqkLEBJZnbICmhOB9Rx7fGdcnViQKBgQDUJWMwsjNE31IXpkCd\nkkD3dV1AIgXKxdkR7fFdDKmII3tsCSPPRc7HKHrGP6X+9b4pJl8HprNljigIDQmW\nfXhAzPkFSdzsJdOKe1EYoFoPrEaBcv/8qQl+3v+7rpwYLDCtkzs3av+T3zDyIgZJ\nVhoJN8Z7MVp4pBLfNwpx6Y/ldQKBgQDFk81afMeyKUG6qt8iwKZLTgrat60inzy4\nViQvXgiYegjM89q0V7YZb6mPg9vNc3kMrxfbAv4E1BUueqF6NiJV0Tei2C4mC0hg\no43ZLzKhAvG0ZJQNrPjOjjPbpvcnlgaobb3oT1AN1mWeBRzgMVhEhdJpnu4L5y5b\nUc/rfjlYkwKBgDfZQ9yc/RxDglQRg284Anxi3FK24jl4jmXG80SgwbzCQoq1eUTm\nxsHtaSzpsqSFQzOIE3prK00v+F/uNrj0fQTqMSBwSoWsi50oS7gk9rCrlMAda0Cz\nq3lH8aESHavLbmEzomI7e98M4dDMnkUOMrp8gXcLDhs2bnVvAwPsDeLFAoGAF00M\nDdzjbDaDYvFd6WpQ8lac3xiEWa3v6kl2cQOk/d5+hTVJGLWzayKJG7zQQlWY9A7+\nQD0FGiqs6NNbkd8qg3ZuGk1me+QewA7p3rA7R1Pij4TBFS/OFAYfRYtWYJvH4zs2\nB1y7MzaSu2Uc96+6GjKyEvTEXDECfZCTddFoD/MCgYEAvJ5K705SHzTTVA0WRQj9\nUiSOdRAMWuEny1mFd+LLBZemluhP6sdIcMf+pxPF8RcSY02NGbJfZtjB2aDFw8Hq\nZeecsuWXOypDu7Wqjs6bOOWCrYlTPhJOJSSL5M1L9OXx01P2CRHq4NfJGeFxJHye\nLuXqA5kyuHIUp1cskpFCsLU=\n-----END PRIVATE KEY-----\n";

fn b64_of(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s)
}

#[test]
fn decode_service_account_key_refuses_each_malformed_shape() {
    // Not base64 at all.
    assert!(decode_service_account_key("!!!not-base64!!!").is_err());
    // Base64 of non-UTF-8 bytes.
    assert!(decode_service_account_key("/w==").is_err());
    // UTF-8 but not JSON.
    assert!(decode_service_account_key(&b64_of("hello")).is_err());
    // Empty decodes to empty, which is not JSON.
    assert!(decode_service_account_key("").is_err());
    // A JSON object round-trips.
    let json = "{\"client_email\":\"a@b.iam\"}";
    assert_eq!(decode_service_account_key(&b64_of(json)).unwrap(), json);
}

#[test]
fn bigquery_payload_wraps_each_row_as_json() {
    let rows = bundle_to_ndjson(&full_bundle()).unwrap();
    let payload = bigquery_insert_payload(&rows, 0);
    assert_eq!(payload["kind"], "bigquery#tableDataInsertAllRequest");
    assert_eq!(payload["rows"].as_array().unwrap().len(), rows.len());
    assert_eq!(payload["rows"][0]["json"]["report_type"], "daily_revenue");
    let empty = bigquery_insert_payload(&[], 0);
    assert_eq!(empty["rows"].as_array().unwrap().len(), 0);
}

#[test]
fn bigquery_payload_insert_ids_are_deterministic_per_row() {
    // insertAll deduplicates on insertId, so a retry of the same
    // bundle (the unknown-outcome case above) must resend the same
    // ids or every row lands twice. The id is derived from the row
    // content and its position: identical rows in one bundle stay
    // distinct, a changed row gets a new id, and key order in the
    // row object must not change it.
    let row = serde_json::json!({
        "exported_at": "2026-12-27T00:00:00.000Z",
        "tenant_id": "tenant-1",
        "report_type": "daily_revenue",
        "data": { "seq": 1, "total": 42 },
    });
    let reordered = serde_json::json!({
        "data": { "total": 42, "seq": 1 },
        "report_type": "daily_revenue",
        "tenant_id": "tenant-1",
        "exported_at": "2026-12-27T00:00:00.000Z",
    });
    let changed = serde_json::json!({
        "exported_at": "2026-12-27T00:00:00.000Z",
        "tenant_id": "tenant-1",
        "report_type": "daily_revenue",
        "data": { "seq": 1, "total": 43 },
    });

    let first = bigquery_insert_payload(&[row.clone(), row.clone(), changed], 0);
    let retry = bigquery_insert_payload(&[reordered, row, first["rows"][2]["json"].clone()], 0);

    let ids: Vec<&str> = first["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            r["insertId"]
                .as_str()
                .expect("every row carries an insertId")
        })
        .collect();
    assert!(ids.iter().all(|id| !id.is_empty()));
    let retry_ids: Vec<&str> = retry["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            r["insertId"]
                .as_str()
                .expect("every row carries an insertId")
        })
        .collect();
    assert_eq!(ids, retry_ids, "a retry must resend identical insertIds");
    assert_ne!(ids[0], ids[1], "identical rows in one bundle stay distinct");
    assert_ne!(ids[0], ids[2], "a changed row gets a new insertId");
}

#[test]
fn bigquery_result_classifies_success_and_failure_bodies() {
    let cfg = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    let ok = bigquery_export_result(true, "200 OK", &serde_json::json!({}), &cfg, 7);
    assert!(ok.success);
    assert_eq!(ok.rows_exported, 7);
    assert!(ok.message.contains("ds.tbl"), "got: {}", ok.message);

    let body = serde_json::json!({"error": {"message": "table not found"}});
    let bad = bigquery_export_result(false, "404 Not Found", &body, &cfg, 7);
    assert!(!bad.success);
    assert_eq!(bad.rows_exported, 0);
    assert!(bad.message.contains("404"), "got: {}", bad.message);
    assert!(
        bad.message.contains("table not found"),
        "got: {}",
        bad.message
    );

    // A failure body with no error message still reports, not panics.
    let bare = bigquery_export_result(false, "500", &serde_json::Value::Null, &cfg, 1);
    assert!(
        bare.message.contains("unknown error"),
        "got: {}",
        bare.message
    );
}

#[test]
fn bigquery_insert_errors_on_a_200_are_not_a_full_success() {
    // insertAll answers HTTP 200 even when individual rows were
    // rejected; the rejected rows are named in insertErrors. Reporting
    // the whole bundle exported would silently lose those rows.
    let cfg = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    let body = serde_json::json!({
        "insertErrors": [
            {"index": 1, "errors": [{"reason": "invalid", "message": "row secret-data"}]},
            {"index": 1, "errors": [{"reason": "invalid"}]},
            {"index": 4, "errors": [{"reason": "stopped"}]},
        ]
    });
    let partial = bigquery_export_result(true, "200 OK", &body, &cfg, 7);
    assert!(!partial.success, "got: {}", partial.message);
    // Two distinct in-range rows rejected (duplicate index counts once).
    assert_eq!(partial.rows_exported, 5);
    assert!(
        partial.message.contains("2 of 7"),
        "got: {}",
        partial.message
    );
    // The warehouse error message can carry row content; only the
    // code-shaped reason is republished.
    assert!(
        partial.message.contains("invalid"),
        "got: {}",
        partial.message
    );
    assert!(
        !partial.message.contains("secret-data"),
        "got: {}",
        partial.message
    );

    // An empty insertErrors array is a clean insert.
    let clean = bigquery_export_result(
        true,
        "200 OK",
        &serde_json::json!({"insertErrors": []}),
        &cfg,
        7,
    );
    assert!(clean.success);
    assert_eq!(clean.rows_exported, 7);

    // A malformed insertErrors value cannot be read as "no rows
    // rejected": refuse the success claim rather than guessing.
    for body in [
        serde_json::json!({"insertErrors": "boom"}),
        serde_json::json!({"insertErrors": [{"errors": []}]}),
        serde_json::json!({"insertErrors": [{"index": 99, "errors": []}]}),
    ] {
        let malformed = bigquery_export_result(true, "200 OK", &body, &cfg, 7);
        assert!(!malformed.success, "{body} must not read as success");
        assert_eq!(malformed.rows_exported, 0, "{body}");
    }
}

#[test]
fn snowflake_urls_tolerate_a_trailing_slash() {
    let (login, stmt) = snowflake_urls("https://acct.snowflakecomputing.com/");
    assert_eq!(
        login,
        "https://acct.snowflakecomputing.com/session/v1/login-request"
    );
    assert_eq!(
        stmt,
        "https://acct.snowflakecomputing.com/api/v2/statements"
    );
    let (login, _) = snowflake_urls("https://acct.snowflakecomputing.com");
    assert!(!login.contains("//session"));
}

#[test]
fn snowflake_login_body_and_token_parsing() {
    let ExportDestination::Snowflake(cfg) = sf_config("hunter2").destination else {
        panic!("expected Snowflake")
    };
    let body = snowflake_login_body(&cfg);
    assert_eq!(body["data"]["LOGIN_NAME"], "svc_user");
    assert_eq!(body["data"]["PASSWORD"], "hunter2");

    assert_eq!(
        snowflake_session_token(&serde_json::json!({"data": {"token": "tok-1"}})).unwrap(),
        "tok-1"
    );
    for bad in [
        serde_json::json!({}),
        serde_json::json!({"data": {}}),
        serde_json::json!({"data": {"token": 42}}),
        serde_json::json!({"data": {"token": ""}}),
        serde_json::json!({"data": {"token": " \t\n"}}),
        serde_json::Value::Null,
    ] {
        assert!(snowflake_session_token(&bad).is_err(), "{bad} must refuse");
    }
}

#[test]
fn snowflake_bindings_are_one_based_in_column_order() {
    let rows = bundle_to_ndjson(&full_bundle()).unwrap();
    let bindings = snowflake_bindings(&rows[..2]);
    assert_eq!(bindings.len(), 10);
    assert_eq!(bindings["1"]["value"], "2026-12-26T00:00:00.000Z");
    assert_eq!(bindings["2"]["value"], "tenant-1");
    assert_eq!(bindings["3"]["value"], "Toko Uji");
    assert_eq!(bindings["4"]["value"], "daily_revenue");
    assert_eq!(bindings["1"]["type"], "TEXT");
    // report_data carries the whole row as JSON text.
    let data: serde_json::Value =
        serde_json::from_str(bindings["5"]["value"].as_str().unwrap()).unwrap();
    assert_eq!(data["report_type"], "daily_revenue");
    assert_eq!(bindings["9"]["value"], "weekly_revenue");

    // A row missing stamp fields binds empty strings, report_type
    // "unknown" — never a panic mid-batch.
    let sparse = snowflake_bindings(&[serde_json::json!({"x": 1})]);
    assert_eq!(sparse["1"]["value"], "");
    assert_eq!(sparse["4"]["value"], "unknown");
}

#[test]
fn snowflake_statement_body_carries_context_and_timeout() {
    let ExportDestination::Snowflake(cfg) = sf_config("hunter2").destination else {
        panic!("expected Snowflake")
    };
    let body = snowflake_statement_body("INSERT ...;", snowflake_bindings(&[]), &cfg);
    assert_eq!(body["statement"], "INSERT ...;");
    assert_eq!(body["timeout"], SNOWFLAKE_STATEMENT_TIMEOUT_SECS);
    assert_eq!(body["database"], "DB");
    assert_eq!(body["schema"], "SCHEMA");
    assert_eq!(body["warehouse"], "WH");

    let failure = snowflake_insert_failure(
        "422 Unprocessable Entity",
        &serde_json::json!({"message": "bad bind"}),
        0,
    );
    assert!(!failure.success);
    assert_eq!(failure.rows_exported, 0);
    assert!(failure.message.contains("bad bind"));
    let bare = snowflake_insert_failure("500", &serde_json::Value::Null, 0);
    assert!(bare.message.contains("unknown error"));
}

#[test]
fn gcp_jwt_assertion_is_signed_and_scoped() {
    let key = serde_json::json!({
        "client_email": "svc@proj.iam.gserviceaccount.com",
        "private_key": TEST_RSA_PEM,
        "private_key_id": "kid-1",
    });
    let assertion = build_gcp_jwt_assertion(&key, 1_700_000_000).unwrap();
    let parts: Vec<&str> = assertion.split('.').collect();
    assert_eq!(parts.len(), 3);
    use base64::Engine;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header: serde_json::Value =
        serde_json::from_slice(&engine.decode(parts[0]).unwrap()).unwrap();
    assert_eq!(header["alg"], "RS256");
    assert_eq!(header["kid"], "kid-1");
    let claims: serde_json::Value =
        serde_json::from_slice(&engine.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["iss"], "svc@proj.iam.gserviceaccount.com");
    assert_eq!(claims["iat"], 1_700_000_000);
    assert_eq!(claims["exp"], 1_700_000_000 + 3600);
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/bigquery.insertdata"
    );
    // RS256 signature over a 2048-bit key is 256 bytes.
    assert_eq!(engine.decode(parts[2]).unwrap().len(), 256);
}

#[test]
fn gcp_jwt_assertion_refuses_incomplete_or_bad_keys() {
    assert!(build_gcp_jwt_assertion(&serde_json::json!({}), 0).is_err());
    assert!(build_gcp_jwt_assertion(&serde_json::json!({"client_email": "a@b"}), 0).is_err());
    let bad_pem = serde_json::json!({
        "client_email": "a@b",
        "private_key": "not a pem",
    });
    assert!(build_gcp_jwt_assertion(&bad_pem, 0).is_err());
}

#[test]
fn gcp_jwt_assertion_refuses_blank_email_and_omits_unusable_kid() {
    // A blank issuer signs happily and is refused by Google; refuse
    // locally, where the operator can see which field is wrong.
    for email in ["", "   "] {
        let key = serde_json::json!({
            "client_email": email,
            "private_key": TEST_RSA_PEM,
        });
        let err = build_gcp_jwt_assertion(&key, 0).unwrap_err();
        assert!(err.contains("client_email"), "got: {err}");
    }

    // kid is optional in a JWT header; "kid": null is not a kid. A
    // key without a usable private_key_id must omit the field rather
    // than send a null or a non-string the endpoint may reject.
    use base64::Engine;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    for kid in [
        serde_json::Value::Null,
        serde_json::json!(""),
        serde_json::json!("  "),
        serde_json::json!(7),
    ] {
        let key = serde_json::json!({
            "client_email": "svc@proj.iam.gserviceaccount.com",
            "private_key": TEST_RSA_PEM,
            "private_key_id": kid,
        });
        let assertion = build_gcp_jwt_assertion(&key, 1_700_000_000).unwrap();
        let header: serde_json::Value =
            serde_json::from_slice(&engine.decode(assertion.split('.').next().unwrap()).unwrap())
                .unwrap();
        assert_eq!(header["alg"], "RS256");
        assert!(
            header.get("kid").is_none(),
            "kid {kid} must be omitted, header: {header}"
        );
    }
}

#[test]
fn sign_rsa256_signs_and_refuses_garbage() {
    let sig = sign_rsa256("header.claims", TEST_RSA_PEM).unwrap();
    assert_eq!(sig.len(), 256);
    // PKCS#1 v1.5 is deterministic: same input, same signature.
    assert_eq!(sig, sign_rsa256("header.claims", TEST_RSA_PEM).unwrap());
    assert!(sign_rsa256("m", "").is_err());
    assert!(
        sign_rsa256(
            "m",
            "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----"
        )
        .is_err()
    );
}

#[test]
fn parse_gcp_access_token_shapes() {
    assert_eq!(
        parse_gcp_access_token(&serde_json::json!({"access_token": "ya29.x"})).unwrap(),
        "ya29.x"
    );
    for bad in [
        serde_json::json!({}),
        serde_json::json!({"access_token": 7}),
        serde_json::json!({"error": "invalid_grant"}),
    ] {
        assert!(parse_gcp_access_token(&bad).is_err(), "{bad} must refuse");
    }
}

#[test]
fn parse_gcp_access_token_refuses_blank_and_never_echoes_the_body() {
    // A blank token is not a token: proceeding would send an empty
    // bearer to BigQuery and report the warehouse's refusal instead of
    // the real fault. Whitespace is blank too.
    for bad in [
        serde_json::json!({ "access_token": "" }),
        serde_json::json!({ "access_token": "   " }),
    ] {
        assert!(parse_gcp_access_token(&bad).is_err(), "{bad} must refuse");
    }

    // The error reaches operator logs. It must name the OAuth error
    // code for diagnosability without echoing the response body, whose
    // other fields are not ours to republish.
    let err = parse_gcp_access_token(&serde_json::json!({
        "error": "invalid_grant",
        "error_description": "assertion carried MARKER-SECRET-VALUE",
    }))
    .unwrap_err();
    assert!(err.contains("invalid_grant"), "got: {err}");
    assert!(!err.contains("MARKER-SECRET-VALUE"), "got: {err}");

    // A non-code-shaped error value is not echoed either.
    let err = parse_gcp_access_token(&serde_json::json!({
        "error": "MARKER SECRET VALUE with spaces and length beyond a code",
    }))
    .unwrap_err();
    assert!(!err.contains("MARKER"), "got: {err}");
}

#[test]
fn base64_decode_round_trip_and_refusal() {
    assert_eq!(base64_decode(&b64_of("kasir")).unwrap(), b"kasir");
    assert_eq!(base64_decode("").unwrap(), Vec::<u8>::new());
    assert!(base64_decode("a b c").is_err());
    assert!(base64_decode("====").is_err());
}

// ── Exporter pre-network refusals ────────────────────────────────────────

/// Poll a future that must complete without a runtime: every path
/// exercised here refuses (or no-ops) before a socket opens. A future
/// that pends would need the network, which is exactly the bug these
/// pins exist to catch.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut future = std::pin::pin!(future);
    for _ in 0..1000 {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
    panic!("export future pended: it reached for the network instead of refusing");
}

fn empty_bundle() -> AnalyticsBundle {
    let mut bundle = full_bundle();
    bundle.daily_revenue.clear();
    bundle.weekly_revenue.clear();
    bundle.monthly_revenue.clear();
    bundle.top_products.clear();
    bundle.hourly_heatmap.clear();
    bundle.category_breakdown.clear();
    bundle.low_stock_alerts.clear();
    bundle.active_stock_alerts.clear();
    bundle.category_popularity.clear();
    bundle.category_forecast.clear();
    bundle
}

fn validation_field(err: &ExportError) -> &'static str {
    match err {
        ExportError::Validation { field, .. } => field,
        other => panic!("expected a validation refusal, got: {other}"),
    }
}

#[test]
fn a_disabled_config_refuses_to_export() {
    let mut cfg = bq_config("!!!not-base64!!!");
    cfg.enabled = false;
    let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
    assert_eq!(validation_field(&err), "enabled");

    // Disabled wins even over an empty bundle: the operator turned
    // cloud export off, so silence would hide a misconfiguration.
    let mut cfg = sf_config("hunter2");
    cfg.enabled = false;
    let err = block_on(CloudExporter::export(&empty_bundle(), &cfg)).unwrap_err();
    assert_eq!(validation_field(&err), "enabled");
}

#[test]
fn an_empty_bundle_is_a_no_op_for_both_destinations() {
    for cfg in [sf_config("hunter2"), bq_config("!!!not-base64!!!")] {
        let result = block_on(CloudExporter::export(&empty_bundle(), &cfg)).unwrap();
        assert!(result.success);
        assert_eq!(result.rows_exported, 0);
    }
}

#[tokio::test]
async fn unselected_reports_are_never_sent_to_the_warehouse() {
    // include_all_reports=false with only daily_revenue selected: a
    // bundle carrying every OTHER report (top products, low-stock cost
    // rows, category margins) has nothing the operator agreed to send,
    // so the export is a no-op and must not even attempt the login
    // that carries the Snowflake password.
    let mut bundle = full_bundle();
    bundle.daily_revenue.clear();
    let mut cfg = sf_config("hunter2");
    cfg.include_all_reports = false;
    cfg.report_types = vec!["daily_revenue".to_string()];
    let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
        panic!("expected Snowflake")
    };
    inner.account_url = closed_loopback_url().replacen("http://", "https://", 1);
    let result = CloudExporter::export(&bundle, &cfg).await.unwrap();
    assert!(result.success);
    assert_eq!(result.rows_exported, 0);
}

#[tokio::test]
async fn an_empty_or_unknown_report_selection_refuses_before_login() {
    // A selection that names nothing, or a report that does not exist,
    // is a misconfiguration: refusing names the field instead of
    // silently exporting everything or nothing.
    for report_types in [
        Vec::new(),
        vec!["daily_revenue".to_string(), "bogus_report".to_string()],
        vec!["Daily_Revenue".to_string()],
    ] {
        let mut cfg = sf_config("hunter2");
        cfg.include_all_reports = false;
        cfg.report_types = report_types;
        let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
            panic!("expected Snowflake")
        };
        inner.account_url = closed_loopback_url().replacen("http://", "https://", 1);
        let err = CloudExporter::export(&full_bundle(), &cfg)
            .await
            .unwrap_err();
        assert_eq!(validation_field(&err), "report_types", "got: {err}");
    }
}

#[test]
fn selected_report_rows_carry_only_the_selected_reports() {
    let mut cfg = sf_config("hunter2");
    cfg.include_all_reports = false;
    // Out of bundle order, with a duplicate: rows come back in bundle
    // order, once each, and nothing unselected rides along.
    cfg.report_types = vec![
        "low_stock_alerts".to_string(),
        "daily_revenue".to_string(),
        "daily_revenue".to_string(),
    ];
    let rows = selected_report_rows(&full_bundle(), &cfg).unwrap();
    let types: Vec<&str> = rows
        .iter()
        .map(|row| row["report_type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["daily_revenue", "low_stock_alerts"]);

    // include_all_reports carries every report and report_types is
    // inert, even when it names nothing recognisable.
    cfg.include_all_reports = true;
    cfg.report_types = vec!["bogus_report".to_string()];
    let rows = selected_report_rows(&full_bundle(), &cfg).unwrap();
    assert_eq!(rows.len(), CLOUD_REPORT_TYPES.len());
}

#[test]
fn blank_bigquery_credential_refuses_before_decoding() {
    for key in ["", "   "] {
        let err = block_on(CloudExporter::export(&full_bundle(), &bq_config(key))).unwrap_err();
        assert_eq!(validation_field(&err), "service_account_key_b64");
    }
}

#[test]
fn blank_snowflake_fields_refuse_before_login() {
    type SnowflakeFieldMutation = fn(&mut SnowflakeConfig);
    let cases: [(SnowflakeFieldMutation, &str); 4] = [
        (|c| c.password = String::default(), "password"),
        (|c| c.password = "  ".into(), "password"),
        (|c| c.username = String::default(), "username"),
        (|c| c.warehouse = String::default(), "warehouse"),
    ];
    for (mutate, field) in cases {
        let mut cfg = sf_config("hunter2");
        let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
            panic!("expected Snowflake")
        };
        mutate(inner);
        let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
        assert_eq!(validation_field(&err), field);
    }
}

#[test]
fn a_non_https_snowflake_account_url_refuses() {
    // The login POST carries the password; an http:// (or userinfo, or
    // query-bearing) account URL from settings must never receive it.
    for url in [
        "http://acct.snowflakecomputing.com",
        "acct.snowflakecomputing.com",
        "https://user:pass@acct.snowflakecomputing.com",
        "https://acct.snowflakecomputing.com?x=1",
        "https://acct.snowflakecomputing.com#frag",
        "https://",
        "",
        "https://acct .snowflakecomputing.com",
    ] {
        let mut cfg = sf_config("hunter2");
        let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
            panic!("expected Snowflake")
        };
        inner.account_url = url.to_string();
        let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
        assert_eq!(validation_field(&err), "account_url", "url: {url:?}");
    }
}

#[test]
fn a_refused_snowflake_account_url_is_not_echoed_back() {
    // The refused forms are exactly the ones that can carry a secret:
    // userinfo passwords and query tokens. The refusal reaches operator
    // logs, so it must name the field, never republish the value.
    for url in [
        "https://svc:s3cr3t-pass@acct.snowflakecomputing.com",
        "https://acct.snowflakecomputing.com?token=s3cr3t-token",
        "https://acct.snowflakecomputing.com#s3cr3t-frag",
    ] {
        let mut cfg = sf_config("hunter2");
        let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
            panic!("expected Snowflake")
        };
        inner.account_url = url.to_string();
        let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
        assert_eq!(validation_field(&err), "account_url", "url: {url:?}");
        assert!(
            !err.to_string().contains("s3cr3t"),
            "refusal echoed the refused URL: {err}"
        );
    }
}

#[test]
fn hostile_snowflake_identifiers_refuse_before_login() {
    // Identifiers used to be checked only inside the batch loop, after
    // the password had already been POSTed to the account URL.
    let mut cfg = sf_config("hunter2");
    let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
        panic!("expected Snowflake")
    };
    inner.table = "T; DROP TABLE users".into();
    let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
    assert_eq!(validation_field(&err), "table");
}

#[test]
fn bigquery_key_refusals_happen_before_the_token_request() {
    // Valid base64 JSON, but no client_email.
    let cfg = bq_config(&b64_of("{}"));
    let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
    assert!(err.to_string().contains("client_email"), "got: {err}");

    // client_email present, private_key missing.
    let cfg = bq_config(&b64_of("{\"client_email\":\"a@b\"}"));
    let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
    assert!(err.to_string().contains("private_key"), "got: {err}");

    // Both present, private key unparseable: signing refuses locally.
    let cfg = bq_config(&b64_of(
        "{\"client_email\":\"a@b\",\"private_key\":\"not a pem\"}",
    ));
    let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
    assert!(matches!(err, ExportError::Internal(_)), "got: {err}");

    // Hostile dataset refuses as validation, before any token work.
    let mut cfg = bq_config(&b64_of("{}"));
    let ExportDestination::BigQuery(inner) = &mut cfg.destination else {
        panic!("expected BigQuery")
    };
    inner.dataset = "ds;DROP".into();
    let err = block_on(CloudExporter::export(&full_bundle(), &cfg)).unwrap_err();
    assert_eq!(validation_field(&err), "dataset");
}

// ── Warehouse orchestration over a scripted transport ────────────────────

/// Scripted [`WarehouseHttp`]: replays queued responses in order and
/// records every request, so login/batch/classify behaviour is pinned
/// without a live warehouse or a runtime.
struct ScriptedHttp {
    responses:
        std::sync::Mutex<std::collections::VecDeque<Result<(u16, serde_json::Value), String>>>,
    requests: std::sync::Mutex<Vec<(String, Option<String>, serde_json::Value)>>,
}

impl ScriptedHttp {
    fn new(responses: Vec<Result<(u16, serde_json::Value), String>>) -> Self {
        Self {
            responses: std::sync::Mutex::new(responses.into()),
            requests: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<(String, Option<String>, serde_json::Value)> {
        self.requests.lock().unwrap().clone()
    }
}

impl WarehouseHttp for ScriptedHttp {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        bearer: Option<&'a str>,
        body: &'a serde_json::Value,
    ) -> WarehousePostFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push((
                url.to_string(),
                bearer.map(str::to_string),
                body.clone(),
            ));
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("scripted transport ran out of responses")
        })
    }
}

fn ndjson_rows(count: usize) -> Vec<serde_json::Value> {
    (0..count)
        .map(|i| {
            serde_json::json!({
                "exported_at": "2026-12-27T00:00:00.000Z",
                "tenant_id": "tenant-1",
                "store_name": "Toko Uji",
                "report_type": "daily_revenue",
                "data": { "seq": i },
            })
        })
        .collect()
}

fn snowflake_inner(cfg: &CloudExportConfig) -> SnowflakeConfig {
    match &cfg.destination {
        ExportDestination::Snowflake(inner) => inner.clone(),
        _ => panic!("expected Snowflake"),
    }
}

fn login_ok() -> Result<(u16, serde_json::Value), String> {
    Ok((200, serde_json::json!({ "data": { "token": "sess-123" } })))
}

#[test]
fn snowflake_export_logs_in_then_inserts_in_batches_of_fifty() {
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((200, serde_json::json!({}))),
        Ok((200, serde_json::json!({}))),
    ]);
    let config = snowflake_inner(&sf_config("hunter2"));
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(51),
        &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 51);
    assert!(
        result.message.contains("DB.SCHEMA.TABLE"),
        "got: {}",
        result.message
    );

    let requests = http.requests();
    assert_eq!(requests.len(), 3, "login plus two batches");
    // Login carries the credentials and no bearer; statements carry the
    // session token, never the password.
    assert!(requests[0].0.ends_with("/session/v1/login-request"));
    assert_eq!(requests[0].1, None);
    assert_eq!(requests[0].2["data"]["LOGIN_NAME"], "svc_user");
    assert_eq!(requests[0].2["data"]["PASSWORD"], "hunter2");
    for (url, bearer, body) in &requests[1..] {
        assert!(url.ends_with("/api/v2/statements"));
        assert_eq!(bearer.as_deref(), Some("sess-123"));
        assert!(
            !body.to_string().contains("hunter2"),
            "password leaked into statement body"
        );
    }
    // 50 rows x 5 bindings, then the 1-row remainder.
    assert_eq!(requests[1].2["bindings"].as_object().unwrap().len(), 250);
    assert_eq!(requests[2].2["bindings"].as_object().unwrap().len(), 5);
}

#[test]
fn snowflake_export_without_a_session_token_inserts_nothing() {
    // A login response with no token (wrong password, locked account)
    // must refuse before any INSERT is attempted.
    let http = ScriptedHttp::new(vec![Ok((
        401,
        serde_json::json!({ "message": "Incorrect username or password" }),
    ))]);
    let config = snowflake_inner(&sf_config("hunter2"));
    let err = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(3),
        &config,
    ))
    .unwrap_err();
    assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
    // The refusal names the login status and the warehouse's own
    // message, so the operator sees why authentication failed.
    assert!(err.to_string().contains("401"), "got: {err}");
    assert!(
        err.to_string().contains("Incorrect username or password"),
        "got: {err}"
    );
    assert_eq!(http.requests().len(), 1, "login only, no statement");
}

#[test]
fn snowflake_export_with_a_blank_session_token_inserts_nothing() {
    // A login body carrying a blank/whitespace token is no session at
    // all: it must refuse like a missing token, before any INSERT is
    // sent with an empty bearer (the GCP access-token parser already
    // refuses this shape; Snowflake must not be the fail-open twin).
    for blank in ["", " \t\n"] {
        let http = ScriptedHttp::new(vec![
            Ok((200, serde_json::json!({ "data": { "token": blank } }))),
            Ok((200, serde_json::json!({}))),
        ]);
        let config = snowflake_inner(&sf_config("hunter2"));
        let err = block_on(CloudExporter::export_to_snowflake_with(
            &http,
            &ndjson_rows(3),
            &config,
        ))
        .unwrap_err();
        assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
        assert!(err.to_string().contains("no token"), "got: {err}");
        assert_eq!(http.requests().len(), 1, "login only, no statement");
    }
}

#[test]
fn snowflake_export_refuses_a_non_2xx_login_even_when_the_body_carries_a_token() {
    // The login HTTP status is the authentication verdict: a refusal
    // (401/403) or a server/proxy failure (500, a redirect to an SSO
    // portal) whose body happens to carry a token-shaped field must
    // not be treated as a session. Proceeding would send INSERTs
    // bearing a token the warehouse never granted for this login.
    for status in [302u16, 401, 403, 500] {
        let http = ScriptedHttp::new(vec![
            Ok((
                status,
                serde_json::json!({
                    "data": { "token": "sess-not-granted" },
                    "message": "login refused",
                }),
            )),
            Ok((200, serde_json::json!({}))),
        ]);
        let config = snowflake_inner(&sf_config("hunter2"));
        let err = block_on(CloudExporter::export_to_snowflake_with(
            &http,
            &ndjson_rows(3),
            &config,
        ))
        .unwrap_err();
        assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
        assert!(
            err.to_string().contains(&status.to_string()),
            "status {status} must be named, got: {err}"
        );
        assert!(
            !err.to_string().contains("sess-not-granted"),
            "the ungranted token must not leak into the error, got: {err}"
        );
        assert_eq!(
            http.requests().len(),
            1,
            "status {status}: login only, no statement"
        );
    }
}

#[test]
fn snowflake_export_stops_at_the_first_failed_batch() {
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((500, serde_json::json!({ "message": "warehouse suspended" }))),
        Ok((200, serde_json::json!({}))),
    ]);
    let config = snowflake_inner(&sf_config("hunter2"));
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(51),
        &config,
    ))
    .unwrap();
    assert!(!result.success);
    assert_eq!(result.rows_exported, 0);
    assert!(result.message.contains("500"), "got: {}", result.message);
    assert!(
        result.message.contains("warehouse suspended"),
        "got: {}",
        result.message
    );
    assert_eq!(
        http.requests().len(),
        2,
        "second batch must not be sent past the failure"
    );
}

#[test]
fn snowflake_export_202_batch_is_not_reported_as_exported() {
    // The SQL API answers 202 when a statement is still executing
    // after its synchronous window; only 200 means the INSERT
    // completed. Treating every 2xx as inserted claimed rows the
    // warehouse might still reject, and sent later batches past an
    // outcome nobody had seen.
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((
            202,
            serde_json::json!({
                "code": "333334",
                "message": "Asynchronous execution in progress.",
            }),
        )),
        Ok((200, serde_json::json!({}))),
    ]);
    let config = snowflake_inner(&sf_config("hunter2"));
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(51),
        &config,
    ))
    .unwrap();
    assert!(
        !result.success,
        "202 must not read as success: {}",
        result.message
    );
    assert_eq!(result.rows_exported, 0);
    assert!(result.message.contains("202"), "got: {}", result.message);
    assert_eq!(
        http.requests().len(),
        2,
        "later batches must not be sent past an unfinished batch"
    );
}

#[test]
fn snowflake_export_partial_batch_failure_reports_rows_already_inserted() {
    // A failure after earlier batches landed must say how many rows
    // are already in the warehouse: reporting 0 invites a whole-bundle
    // retry that duplicates the inserted prefix.
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((200, serde_json::json!({}))),
        Ok((500, serde_json::json!({ "message": "warehouse suspended" }))),
    ]);
    let config = snowflake_inner(&sf_config("hunter2"));
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(51),
        &config,
    ))
    .unwrap();
    assert!(!result.success);
    assert_eq!(result.rows_exported, 50);
    assert!(result.message.contains("500"), "got: {}", result.message);
}

#[test]
fn snowflake_export_transport_error_reports_rows_already_inserted() {
    // A transport error on a later batch is not a clean failure: the
    // earlier batches are confirmed in the warehouse and the failed
    // batch may have landed before the connection dropped. Returning
    // a bare error discards the confirmed count and invites a
    // whole-bundle retry that duplicates the inserted prefix.
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((200, serde_json::json!({}))),
        Err("connection reset".to_string()),
        Ok((200, serde_json::json!({}))),
    ]);
    let config = snowflake_inner(&sf_config("hunter2"));
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(101),
        &config,
    ))
    .unwrap();
    assert!(!result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 50);
    assert!(
        result.message.contains("Snowflake INSERT request failed"),
        "got: {}",
        result.message
    );
    assert!(
        result.message.contains("connection reset"),
        "got: {}",
        result.message
    );
    assert!(
        result.message.contains("unknown"),
        "the failed batch outcome must be named unknown, got: {}",
        result.message
    );
    assert_eq!(
        http.requests().len(),
        3,
        "later batches must not be sent past a transport error"
    );
}

#[test]
fn snowflake_transport_errors_name_the_phase_that_failed() {
    let config = snowflake_inner(&sf_config("hunter2"));

    let http = ScriptedHttp::new(vec![Err("connection refused".to_string())]);
    let err = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(1),
        &config,
    ))
    .unwrap_err();
    assert!(
        err.to_string().contains("Snowflake auth request failed"),
        "got: {err}"
    );

    // An INSERT transport error is a failed result, not an error:
    // the batch was dispatched, so its outcome is unknown even when
    // no earlier batch confirmed any rows.
    let http = ScriptedHttp::new(vec![login_ok(), Err("connection reset".to_string())]);
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http,
        &ndjson_rows(1),
        &config,
    ))
    .unwrap();
    assert!(!result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 0);
    assert!(
        result.message.contains("Snowflake INSERT request failed"),
        "got: {}",
        result.message
    );
    assert!(
        result.message.contains("unknown"),
        "got: {}",
        result.message
    );
}

#[test]
fn snowflake_export_splits_an_oversized_statement_body_by_bytes() {
    // Row count alone does not bound a statement body: each row's
    // whole JSON travels again as the report_data binding, so two
    // large rows in one 50-row batch build a body far past any
    // bounded request the warehouse will accept, and the batch
    // fails whole -- every retry rebuilds the same oversized body.
    // Batches must also split by estimated body bytes (the BigQuery
    // twin's contract), while a single oversized row still travels
    // alone for the warehouse to classify, never dropped.
    let big_row = |seq: u64, bytes: usize| {
        serde_json::json!({
            "exported_at": "2026-12-27T00:00:00.000Z",
            "tenant_id": "tenant-1",
            "store_name": "Toko Uji",
            "report_type": "daily_revenue",
            "data": { "seq": seq, "blob": "x".repeat(bytes) },
        })
    };
    let config = snowflake_inner(&sf_config("hunter2"));

    let rows = vec![big_row(0, 6_000_000), big_row(1, 6_000_000)];
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((200, serde_json::json!({}))),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http, &rows, &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 2);
    let requests = http.requests();
    assert_eq!(requests.len(), 3, "login plus two statements");
    for (_, _, body) in &requests[1..] {
        assert_eq!(
            body["bindings"].as_object().unwrap().len(),
            5,
            "each oversized row travels in its own statement"
        );
    }

    // A failure on a byte-split batch reports the confirmed prefix
    // and sends nothing past it, like a row-count batch failure.
    let rows = vec![
        big_row(0, 6_000_000),
        big_row(1, 6_000_000),
        big_row(2, 6_000_000),
    ];
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((200, serde_json::json!({}))),
        Ok((500, serde_json::json!({ "message": "warehouse suspended" }))),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http, &rows, &config,
    ))
    .unwrap();
    assert!(!result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 1);
    assert_eq!(
        http.requests().len(),
        3,
        "later batches must not be sent past the failure"
    );

    // The estimate must count JSON escaping: report_data is a JSON
    // text carried inside the body JSON, so quote-heavy rows expand
    // well past their serialized length. Two rows whose serialized
    // forms fit the budget together must still split once escaping
    // is counted.
    let rows = vec![
        serde_json::json!({ "data": { "blob": "\"".repeat(1_200_000) } }),
        serde_json::json!({ "data": { "blob": "\"".repeat(1_200_000) } }),
    ];
    let http = ScriptedHttp::new(vec![
        login_ok(),
        Ok((200, serde_json::json!({}))),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http, &rows, &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 2);
    assert_eq!(
        http.requests().len(),
        3,
        "login plus two statements once escaping is counted"
    );

    // One row over the byte budget alone is still sent, alone.
    let rows = vec![big_row(0, 9_500_000)];
    let http = ScriptedHttp::new(vec![login_ok(), Ok((200, serde_json::json!({})))]);
    let result = block_on(CloudExporter::export_to_snowflake_with(
        &http, &rows, &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 1);
    assert_eq!(http.requests().len(), 2, "login plus one statement");
}

#[test]
fn bigquery_insert_sends_bearer_and_classifies_the_response() {
    let config = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    let url = "https://bigquery.googleapis.com/bigquery/v2/projects/proj/datasets/ds/tables/tbl/insertAll";

    let http = ScriptedHttp::new(vec![Ok((200, serde_json::json!({})))]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &ndjson_rows(2),
        &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 2);
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, url);
    assert_eq!(requests[0].1.as_deref(), Some("ya29.token"));
    assert_eq!(requests[0].2["rows"].as_array().unwrap().len(), 2);

    // A warehouse refusal is a failed result the operator reads, with
    // the warehouse's own message, not a swallowed success.
    let http = ScriptedHttp::new(vec![Ok((
        403,
        serde_json::json!({ "error": { "message": "permission denied" } }),
    ))]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &ndjson_rows(2),
        &config,
    ))
    .unwrap();
    assert!(!result.success);
    assert_eq!(result.rows_exported, 0);
    assert!(result.message.contains("403"), "got: {}", result.message);
    assert!(
        result.message.contains("permission denied"),
        "got: {}",
        result.message
    );

    // A transport error after dispatch is an unknown outcome, not a
    // bare error: the single insertAll request may have landed before
    // the connection dropped, so reporting an error (read as "nothing
    // was exported, retry the bundle") invites duplicate rows. Like
    // the Snowflake INSERT path, it is a failed result carrying the
    // confirmed count (zero: no response confirmed any row) and
    // naming the unknown outcome.
    let http = ScriptedHttp::new(vec![Err("connection reset".to_string())]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &ndjson_rows(2),
        &config,
    ))
    .unwrap();
    assert!(!result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 0);
    assert!(
        result.message.contains("BigQuery request failed"),
        "got: {}",
        result.message
    );
    assert!(
        result.message.contains("unknown"),
        "got: {}",
        result.message
    );
    assert!(result.message.contains("2 rows"), "got: {}", result.message);
}

#[test]
fn bigquery_export_chunks_at_500_rows_and_keeps_global_insert_ids() {
    // insertAll is a bounded request (Google recommends 500 rows and
    // rejects payloads over 10 MB), so a bundle past one chunk must
    // travel as several requests -- the Snowflake twin already batches
    // at 50. The insertId index must stay global across chunks: if it
    // restarted per chunk, a row identical to one in an earlier chunk
    // would reuse its insertId and BigQuery deduplication could drop
    // it as a retry of the earlier row.
    let config = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    let url = "https://bigquery.googleapis.com/bigquery/v2/projects/proj/datasets/ds/tables/tbl/insertAll";
    let mut rows = ndjson_rows(501);
    rows[500] = rows[0].clone();

    let http = ScriptedHttp::new(vec![
        Ok((200, serde_json::json!({}))),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &rows,
        &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 501);
    let requests = http.requests();
    assert_eq!(requests.len(), 2, "501 rows must not travel in one request");
    assert_eq!(requests[0].2["rows"].as_array().unwrap().len(), 500);
    assert_eq!(requests[1].2["rows"].as_array().unwrap().len(), 1);
    assert_eq!(requests[1].2["rows"][0]["json"], rows[500]);
    assert_ne!(
        requests[0].2["rows"][0]["insertId"], requests[1].2["rows"][0]["insertId"],
        "identical rows in different chunks must keep distinct insertIds"
    );

    // An empty bundle sends nothing at all, like the Snowflake loop.
    let http = ScriptedHttp::new(vec![]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &[],
        &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 0);
    assert_eq!(http.requests().len(), 0);
}

#[test]
fn bigquery_export_stops_at_a_failed_chunk_and_reports_the_confirmed_prefix() {
    // Once chunking exists, a mid-export failure must report the rows
    // earlier chunks confirmed and must not send later chunks past an
    // outcome the operator has not seen -- the Snowflake contract.
    // Reporting 0 would invite a whole-bundle retry duplicating the
    // confirmed prefix.
    let config = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    let url = "https://bigquery.googleapis.com/bigquery/v2/projects/proj/datasets/ds/tables/tbl/insertAll";
    let rows = ndjson_rows(1001);

    // Transport error on the second chunk: its outcome is unknown,
    // the first 500 are confirmed, the third chunk is never sent.
    let http = ScriptedHttp::new(vec![
        Ok((200, serde_json::json!({}))),
        Err("connection reset".to_string()),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &rows,
        &config,
    ))
    .unwrap();
    assert!(!result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 500);
    assert!(
        result.message.contains("unknown"),
        "got: {}",
        result.message
    );
    assert_eq!(
        http.requests().len(),
        2,
        "later chunks must not be sent past a transport error"
    );

    // A 200 whose insertErrors reject one row of the second chunk is
    // a partial chunk: 500 + 499 confirmed, still no third chunk.
    let http = ScriptedHttp::new(vec![
        Ok((200, serde_json::json!({}))),
        Ok((
            200,
            serde_json::json!({
                "insertErrors": [{
                    "index": 0,
                    "errors": [{ "reason": "invalid", "message": "bad row" }],
                }],
            }),
        )),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &rows,
        &config,
    ))
    .unwrap();
    assert!(!result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 999);
    assert_eq!(
        http.requests().len(),
        2,
        "later chunks must not be sent past a partial chunk"
    );
}

#[test]
fn bigquery_export_splits_an_oversized_payload_by_bytes() {
    // Row count alone does not bound an insertAll request: two large
    // rows can exceed the 10 MB payload limit together while each
    // fits alone, and one oversized row must still be sent alone
    // (BigQuery classifies it) rather than dropped or looping.
    let config = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    let url = "https://bigquery.googleapis.com/bigquery/v2/projects/proj/datasets/ds/tables/tbl/insertAll";
    let big_row = |seq: u64, bytes: usize| {
        serde_json::json!({
            "exported_at": "2026-12-27T00:00:00.000Z",
            "tenant_id": "tenant-1",
            "report_type": "daily_revenue",
            "data": { "seq": seq, "blob": "x".repeat(bytes) },
        })
    };

    let rows = vec![big_row(0, 6_000_000), big_row(1, 6_000_000)];
    let http = ScriptedHttp::new(vec![
        Ok((200, serde_json::json!({}))),
        Ok((200, serde_json::json!({}))),
    ]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &rows,
        &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 2);
    let requests = http.requests();
    assert_eq!(requests.len(), 2, "a >10 MB payload must be split");
    assert_eq!(requests[0].2["rows"].as_array().unwrap().len(), 1);
    assert_eq!(requests[1].2["rows"].as_array().unwrap().len(), 1);

    let rows = vec![big_row(0, 9_500_000)];
    let http = ScriptedHttp::new(vec![Ok((200, serde_json::json!({})))]);
    let result = block_on(CloudExporter::export_to_bigquery_with(
        &http,
        url,
        "ya29.token",
        &rows,
        &config,
    ))
    .unwrap();
    assert!(result.success, "got: {}", result.message);
    assert_eq!(result.rows_exported, 1);
    assert_eq!(http.requests().len(), 1);
}

// ── GCP token exchange over a scripted transport ─────────────────────────

/// Recorded form POSTs: `(url, fields)` pairs in call order.
type RecordedFormPosts = Vec<(String, Vec<(String, String)>)>;

/// Scripted [`GcpTokenHttp`]: replays queued bodies and records every
/// form POST, so the exchange is pinned without Google or a runtime.
struct ScriptedTokenHttp {
    responses:
        std::sync::Mutex<std::collections::VecDeque<Result<(u16, serde_json::Value), String>>>,
    requests: std::sync::Mutex<RecordedFormPosts>,
}

impl ScriptedTokenHttp {
    fn new(responses: Vec<Result<(u16, serde_json::Value), String>>) -> Self {
        Self {
            responses: std::sync::Mutex::new(responses.into()),
            requests: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> RecordedFormPosts {
        self.requests.lock().unwrap().clone()
    }
}

impl GcpTokenHttp for ScriptedTokenHttp {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        fields: &'a [(&'a str, &'a str)],
    ) -> GcpTokenPostFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push((
                url.to_string(),
                fields
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
            ));
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("scripted token transport ran out of responses")
        })
    }
}

fn service_account_key_json() -> String {
    serde_json::json!({
        "client_email": "svc@proj.iam.gserviceaccount.com",
        "private_key": TEST_RSA_PEM,
        "private_key_id": "kid-1",
    })
    .to_string()
}

#[test]
fn gcp_token_exchange_sends_the_assertion_only_to_the_token_endpoint() {
    let http = ScriptedTokenHttp::new(vec![Ok((
        200,
        serde_json::json!({
            "access_token": "ya29.fake-token",
            "expires_in": 3600,
            "token_type": "Bearer",
        }),
    ))]);
    let token = block_on(get_gcp_access_token_with(
        &http,
        &service_account_key_json(),
    ))
    .unwrap();
    assert_eq!(token, "ya29.fake-token");

    let requests = http.requests();
    assert_eq!(requests.len(), 1, "exactly one exchange POST");
    let (url, fields) = &requests[0];
    // The signed assertion is a credential: it goes only to the token
    // endpoint its aud claim names, never anywhere else.
    assert_eq!(url, "https://oauth2.googleapis.com/token");
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].0, "grant_type");
    assert_eq!(fields[0].1, "urn:ietf:params:oauth:grant-type:jwt-bearer");
    assert_eq!(fields[1].0, "assertion");
    let assertion = &fields[1].1;
    assert!(
        !assertion.contains("PRIVATE KEY"),
        "the private key itself must never be sent"
    );
    let parts: Vec<&str> = assertion.split('.').collect();
    assert_eq!(parts.len(), 3, "header.claims.signature");
    use base64::Engine;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let claims: serde_json::Value =
        serde_json::from_slice(&engine.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["iss"], "svc@proj.iam.gserviceaccount.com");
    assert_eq!(claims["aud"], url.as_str(), "aud names the POST target");
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/bigquery.insertdata"
    );
    assert_eq!(
        claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(),
        3600
    );
}

#[test]
fn gcp_token_exchange_refusals_stay_local_or_name_the_failure() {
    // A key that cannot sign refuses before any request is made.
    for key_json in [
        "not json".to_string(),
        "{}".to_string(),
        serde_json::json!({ "client_email": "a@b" }).to_string(),
        serde_json::json!({
            "client_email": "a@b",
            "private_key": "not a pem",
        })
        .to_string(),
    ] {
        let http = ScriptedTokenHttp::new(vec![]);
        let err = block_on(get_gcp_access_token_with(&http, &key_json)).unwrap_err();
        assert!(
            http.requests().is_empty(),
            "key {key_json} reached the token endpoint: {err}"
        );
    }

    // A transport failure propagates; it is never read as a token.
    let http = ScriptedTokenHttp::new(vec![Err("token request: connection refused".to_string())]);
    let err = block_on(get_gcp_access_token_with(
        &http,
        &service_account_key_json(),
    ))
    .unwrap_err();
    assert!(err.contains("connection refused"), "got: {err}");
    assert_eq!(http.requests().len(), 1);

    // An OAuth error body refuses, naming the code without echoing
    // the body or the assertion that was sent.
    let http = ScriptedTokenHttp::new(vec![Ok((
        400,
        serde_json::json!({
            "error": "invalid_grant",
            "error_description": "MARKER-SECRET-VALUE",
        }),
    ))]);
    let err = block_on(get_gcp_access_token_with(
        &http,
        &service_account_key_json(),
    ))
    .unwrap_err();
    assert!(err.contains("invalid_grant"), "got: {err}");
    assert!(!err.contains("MARKER-SECRET-VALUE"), "got: {err}");
    let assertion = http.requests()[0].1[1].1.clone();
    assert!(!err.contains(&assertion), "assertion leaked into error");

    // A blank token in a 200 body is still not a token.
    let http = ScriptedTokenHttp::new(vec![Ok((
        200,
        serde_json::json!({
            "access_token": "",
        }),
    ))]);
    let err = block_on(get_gcp_access_token_with(
        &http,
        &service_account_key_json(),
    ))
    .unwrap_err();
    assert!(err.contains("no access_token"), "got: {err}");
}

#[test]
fn gcp_token_exchange_refuses_a_non_2xx_response_even_when_the_body_carries_a_token() {
    // The token endpoint's HTTP status is the grant verdict: a refusal
    // (400/401/403) or a server/proxy failure (500, a redirect to an
    // SSO portal) whose body happens to carry an access_token-shaped
    // field must not be treated as a grant. Proceeding would send
    // BigQuery inserts bearing a token Google never granted for this
    // assertion.
    for status in [302u16, 400, 401, 403, 500] {
        let http = ScriptedTokenHttp::new(vec![Ok((
            status,
            serde_json::json!({
                "access_token": "ya29.not-granted",
                "error": "invalid_grant",
            }),
        ))]);
        let err = block_on(get_gcp_access_token_with(
            &http,
            &service_account_key_json(),
        ))
        .unwrap_err();
        assert!(
            err.contains(&status.to_string()),
            "status {status} must be named, got: {err}"
        );
        assert!(
            !err.contains("ya29.not-granted"),
            "the ungranted token must not leak into the error, got: {err}"
        );
        assert_eq!(
            http.requests().len(),
            1,
            "status {status}: one exchange POST"
        );
    }
}

#[test]
fn bigquery_debug_output_redacts_the_service_account_key() {
    // Same rule as the Snowflake password below: configs get logged and
    // pasted into bug reports, and the base64 service-account key is the
    // full RSA private key, not an identifier.
    let config = BigQueryConfig::new("proj", "ds", "tbl", "U1VQRVJTRUNSRVRLRVk=", "US");
    let rendered = format!("{config:?}");
    assert!(
        !rendered.contains("U1VQRVJTRUNSRVRLRVk="),
        "got: {rendered}"
    );
    assert!(rendered.contains("<redacted>"), "got: {rendered}");
    assert!(rendered.contains("proj"), "got: {rendered}");
    assert!(rendered.contains("ds"), "got: {rendered}");

    // The redaction holds through the derived Debug of the wrappers.
    let rendered = format!("{:?}", bq_config("U1VQRVJTRUNSRVRLRVk="));
    assert!(
        !rendered.contains("U1VQRVJTRUNSRVRLRVk="),
        "got: {rendered}"
    );
}

#[test]
fn snowflake_debug_output_redacts_the_password() {
    // Configs get logged and pasted into bug reports; the manual Debug
    // impl exists so the password never rides along.
    let config = snowflake_inner(&sf_config("hunter2"));
    let rendered = format!("{config:?}");
    assert!(!rendered.contains("hunter2"), "got: {rendered}");
    assert!(rendered.contains("<redacted>"), "got: {rendered}");
    assert!(rendered.contains("svc_user"), "got: {rendered}");
    assert!(
        rendered.contains("acct.snowflakecomputing.com"),
        "got: {rendered}"
    );

    // The redaction holds through the derived Debug of the wrappers.
    let rendered = format!("{:?}", sf_config("hunter2"));
    assert!(!rendered.contains("hunter2"), "got: {rendered}");
}

#[test]
fn append_report_rows_refuses_a_row_that_cannot_serialize() {
    // A row that fails serialization must refuse the export, not
    // vanish from the NDJSON while the warehouse insert reports
    // success over the remaining rows.
    struct UnserializableRow;
    impl serde::Serialize for UnserializableRow {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("row cannot serialize"))
        }
    }
    let meta = ExportMetadata {
        exported_at: "2026-12-27T00:00:00.000Z".into(),
        tenant_id: "tenant-1".into(),
        store_name: "Toko Uji".into(),
        version: "0.0.44".into(),
    };
    let mut rows = Vec::new();
    let err = append_report_rows(&mut rows, &meta, "daily_revenue", &[UnserializableRow])
        .expect_err("an unserializable row must refuse, not vanish");
    assert!(matches!(err, ExportError::Internal(_)), "got {err:?}");
    assert!(
        err.to_string().contains("daily_revenue"),
        "the refusal names the report section: {err}"
    );
    assert!(rows.is_empty(), "no partial row is stamped");

    // Serializable rows still append, stamped, in order.
    append_report_rows(&mut rows, &meta, "daily_revenue", &[1, 2]).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["data"], 1);
    assert_eq!(rows[1]["data"], 2);
    assert_eq!(rows[0]["report_type"], "daily_revenue");
}

#[test]
fn bigquery_rejected_reason_is_sanitised_before_it_is_republished() {
    // The insertErrors reason comes from the warehouse response body,
    // which can carry row content; only a short code-shaped reason is
    // republished in the operator-facing message. Anything else —
    // empty, overlong, or carrying whitespace/control characters —
    // is dropped, and the message is the plain rejected count.
    let cfg = BigQueryConfig::new("proj", "ds", "tbl", "k", "US");
    for reason in [
        "invalid\nMARKER-SECRET".to_string(),
        "a".repeat(65),
        String::default(),
        "has space".to_string(),
    ] {
        let body = serde_json::json!({
            "insertErrors": [
                {"index": 0, "errors": [{"reason": reason}]},
            ]
        });
        let result = bigquery_export_result(true, "200 OK", &body, &cfg, 3);
        assert!(!result.success);
        assert_eq!(result.rows_exported, 2);
        assert_eq!(
            result.message, "BigQuery rejected 1 of 3 rows",
            "reason {reason:?} must not be republished"
        );
    }

    // Boundary: a 64-character code-shaped reason is republished.
    let reason = "a".repeat(64);
    let body = serde_json::json!({
        "insertErrors": [{"index": 0, "errors": [{"reason": reason}]}]
    });
    let result = bigquery_export_result(true, "200 OK", &body, &cfg, 3);
    assert!(
        result.message.contains(&format!("first error: {reason}")),
        "got: {}",
        result.message
    );

    // Only the FIRST rejected row's reason is the "first error": when
    // that reason is unusable, a later row's reason must not be
    // relabelled as the first.
    let body = serde_json::json!({
        "insertErrors": [
            {"index": 0, "errors": [{"reason": "bad reason\nMARKER"}]},
            {"index": 1, "errors": [{"reason": "stopped"}]},
        ]
    });
    let result = bigquery_export_result(true, "200 OK", &body, &cfg, 3);
    assert_eq!(result.message, "BigQuery rejected 2 of 3 rows");
}

#[test]
fn status_label_names_known_codes_and_falls_back_to_the_number() {
    assert_eq!(status_label(200), "200 OK");
    assert_eq!(status_label(503), "503 Service Unavailable");
    // A status outside the HTTP range (only a scripted transport can
    // produce one) still renders as its number, never a panic.
    assert_eq!(status_label(0), "0");
    assert_eq!(status_label(1000), "1000");
}

#[test]
fn gcp_token_non_2xx_without_an_error_code_names_only_the_status() {
    // A proxy/SSO/server failure body with no OAuth error code: the
    // refusal names the status and echoes nothing from the body.
    let http = ScriptedTokenHttp::new(vec![Ok((
        503,
        serde_json::json!({ "detail": "MARKER-SECRET-VALUE" }),
    ))]);
    let err = block_on(get_gcp_access_token_with(
        &http,
        &service_account_key_json(),
    ))
    .unwrap_err();
    assert_eq!(err, "token endpoint returned 503 Service Unavailable");
}

// ── Seal failure refusal (injectable encryptor seam) ─────────────────────

#[test]
fn a_sealing_failure_refuses_instead_of_returning_plaintext() {
    // The one failure that must never degrade silently: if sealing
    // fails, the credential must not travel onward as plaintext to be
    // persisted by save_cloud_export_config. The real encryptor only
    // fails when key derivation does, which a test cannot force, so
    // the refusal is pinned through the seam.
    for (cfg, secret, destination) in [
        (
            bq_config("c2VjcmV0LWtleQ=="),
            "c2VjcmV0LWtleQ==",
            "BigQuery",
        ),
        (sf_config("hunter2-secret"), "hunter2-secret", "Snowflake"),
    ] {
        let err = seal_cloud_export_credentials_with(&cfg, |_| {
            Err::<String, &str>("key derivation unavailable")
        })
        .unwrap_err();
        assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
        assert!(
            err.to_string().contains(destination),
            "error must name the destination: {err}"
        );
        assert!(
            !err.to_string().contains(secret),
            "error must not echo the credential: {err}"
        );
    }
}

#[test]
fn sealing_transforms_only_the_credential_field() {
    // Identifiers stay legible in the stored JSON; only the secret
    // field passes through the encryptor, exactly once.
    let seen = std::cell::RefCell::new(Vec::new());
    let sealed = seal_cloud_export_credentials_with(&sf_config("hunter2"), |plain| {
        seen.borrow_mut().push(plain.to_string());
        Ok::<String, &str>(format!("sealed:{plain}"))
    })
    .unwrap();
    assert_eq!(seen.borrow().as_slice(), ["hunter2"]);
    match sealed.destination {
        ExportDestination::Snowflake(cfg) => {
            assert_eq!(cfg.password, "sealed:hunter2");
            assert_eq!(cfg.username, "svc_user");
            assert_eq!(cfg.account_url, "https://acct.snowflakecomputing.com");
        }
        _ => panic!("expected Snowflake"),
    }
}

// ── Reqwest socket shell over loopback ───────────────────────────────────
//
// The scripted transports above pin the orchestration; these pin the
// one implementation that opens a socket: the bearer actually travels
// as an Authorization header (and only when a token exists), form
// fields are url-encoded (the GCP assertion is a signed credential and
// must arrive byte-identical after decoding), a non-JSON body reads as
// Null rather than an error, and a transport failure never echoes the
// credential it was carrying.

/// Serve one HTTP response on loopback; returns the URL and a handle
/// yielding the raw captured request.
fn serve_once(
    status_line: &str,
    content_type: &str,
    body: &str,
) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let response = format!(
        "HTTP/1.1 {status_line}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        let mut captured = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            captured.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&captured).to_lowercase();
            if let Some(header_end) = text.find("\r\n\r\n") {
                let content_length: usize = text[..header_end]
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse().ok())
                    .unwrap_or(0);
                if captured.len() >= header_end + 4 + content_length {
                    break;
                }
            }
        }
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&captured).into_owned()
    });
    (format!("http://{addr}/endpoint"), handle)
}

/// A loopback URL nothing listens on: connect is refused immediately.
fn closed_loopback_url() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}/endpoint")
}

#[tokio::test]
async fn reqwest_post_json_sends_bearer_and_parses_the_json_response() {
    let (url, server) = serve_once("201 Created", "application/json", r#"{"ok":true}"#);
    let http = ReqwestWarehouseHttp(http_client().unwrap());
    let (status, body) = http
        .post_json(&url, Some("tok-secret"), &serde_json::json!({"rows": [1]}))
        .await
        .unwrap();
    assert_eq!(status, 201);
    assert_eq!(body, serde_json::json!({"ok": true}));
    let request = server.join().unwrap().to_lowercase();
    assert!(
        request.contains("authorization: bearer tok-secret"),
        "bearer must travel as a header: {request}"
    );
    assert!(request.contains("accept: application/json"), "{request}");
    assert!(request.contains(r#"{"rows":[1]}"#), "{request}");
}

#[tokio::test]
async fn reqwest_post_json_without_a_bearer_sends_no_authorization() {
    // The Snowflake login POST carries the password in the body and
    // must not invent an Authorization header; a non-JSON error body
    // (proxy/SSO page) reads as Null with the status intact, so the
    // caller's status-first refusal still decides.
    let (url, server) = serve_once("502 Bad Gateway", "text/plain", "upstream exploded");
    let http = ReqwestWarehouseHttp(http_client().unwrap());
    let (status, body) = http
        .post_json(&url, None, &serde_json::json!({"data": {}}))
        .await
        .unwrap();
    assert_eq!(status, 502);
    assert_eq!(body, serde_json::Value::Null);
    let request = server.join().unwrap().to_lowercase();
    assert!(!request.contains("authorization:"), "{request}");
}

#[tokio::test]
async fn reqwest_post_json_transport_error_echoes_no_credential() {
    let http = ReqwestWarehouseHttp(http_client().unwrap());
    let err = http
        .post_json(
            &closed_loopback_url(),
            Some("tok-secret-marker"),
            &serde_json::json!({"PASSWORD": "hunter2-marker"}),
        )
        .await
        .unwrap_err();
    assert!(!err.contains("tok-secret-marker"), "{err}");
    assert!(!err.contains("hunter2-marker"), "{err}");
}

#[tokio::test]
async fn reqwest_post_form_url_encodes_the_assertion() {
    let (url, server) = serve_once("200 OK", "application/json", r#"{"access_token":"tok-1"}"#);
    let http = ReqwestWarehouseHttp(http_client().unwrap());
    let fields = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
        ("assertion", "a+b/c=d e"),
    ];
    let (status, body) = http.post_form(&url, &fields).await.unwrap();
    assert_eq!(status, 200);
    assert_eq!(body["access_token"], "tok-1");
    let request = server.join().unwrap().to_lowercase();
    assert!(
        request.contains("content-type: application/x-www-form-urlencoded"),
        "{request}"
    );
    // Every reserved character in the signed assertion is encoded, so
    // the endpoint decodes the exact bytes that were signed.
    assert!(request.contains("assertion=a%2bb%2fc%3dd+e"), "{request}");
}

#[tokio::test]
async fn reqwest_post_form_non_json_body_reads_as_null() {
    let (url, server) = serve_once("503 Service Unavailable", "text/html", "<html>down</html>");
    let http = ReqwestWarehouseHttp(http_client().unwrap());
    let (status, body) = http
        .post_form(&url, &[("grant_type", "jwt-bearer")])
        .await
        .unwrap();
    assert_eq!(status, 503);
    assert_eq!(body, serde_json::Value::Null);
    server.join().unwrap();
}

#[tokio::test]
async fn reqwest_post_form_transport_error_echoes_no_assertion() {
    let http = ReqwestWarehouseHttp(http_client().unwrap());
    let err = http
        .post_form(
            &closed_loopback_url(),
            &[("assertion", "signed-assertion-marker")],
        )
        .await
        .unwrap_err();
    assert!(err.starts_with("token request:"), "{err}");
    assert!(!err.contains("signed-assertion-marker"), "{err}");
}

#[tokio::test]
async fn snowflake_export_to_an_unreachable_account_refuses_without_echoing_the_password() {
    // The production shell end to end — dispatch, client construction,
    // login POST — against an https loopback port nothing listens on.
    // The refusal must name the auth phase and must not carry the
    // password that the login body was transporting.
    let mut cfg = sf_config("hunter2-marker");
    let ExportDestination::Snowflake(inner) = &mut cfg.destination else {
        panic!("expected Snowflake")
    };
    inner.account_url = closed_loopback_url().replacen("http://", "https://", 1);
    let err = CloudExporter::export(&full_bundle(), &cfg)
        .await
        .unwrap_err();
    assert!(matches!(err, ExportError::Internal(_)), "got: {err}");
    assert!(
        err.to_string().contains("Snowflake auth request failed"),
        "got: {err}"
    );
    assert!(!err.to_string().contains("hunter2-marker"), "got: {err}");
}
