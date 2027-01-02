//! Unified analytics export — core shim over `kasirmu-export`.
//!
//! The pure + HTTP + SMTP cluster moved to the leaf `kasirmu-export`
//! crate on 2026-12-25 (core-ceiling policy E, following the licence
//! extraction). This module re-exports it so
//! `kasirmu_core::export::…` call sites are unchanged, wraps the
//! `ExportError`-returning functions back onto the historical
//! `CoreError` surface, and keeps the SQLite-bound halves: bundle
//! assembly from the report queries, the custom-report SQL builder,
//! and the `Store` inherent methods delegating through the
//! `SettingsStore` / `AnalyticsBundleSource` trait seams.

pub use kasirmu_export::*;

use crate::db::Store;
use crate::error::CoreError;

/// Write analytics data as CSV files and a metadata.json to the given
/// directory (core-error surface; see kasirmu-export).
pub fn write_analytics_bundle_csv(
    bundle: &AnalyticsBundle,
    dir: &str,
) -> Result<Vec<String>, CoreError> {
    Ok(kasirmu_export::write_analytics_bundle_csv(bundle, dir)?)
}

/// SMTP configuration and report email generation (core-error surface
/// for the merge; see kasirmu-export).
pub mod email_report {
    pub use kasirmu_export::email_report::*;

    use crate::error::CoreError;

    /// Keep-on-blank merge for a raw `smtp_config` JSON write
    /// (core-error surface; see kasirmu-export).
    pub fn merge_smtp_password_json(
        incoming: &str,
        stored: Option<&str>,
    ) -> Result<String, CoreError> {
        Ok(kasirmu_export::email_report::merge_smtp_password_json(
            incoming, stored,
        )?)
    }
}

/// Cloud warehouse export destinations (core-error surface for the
/// sealing pair; see kasirmu-export).
pub mod cloud_destination {
    pub use kasirmu_export::cloud_destination::*;

    use crate::error::CoreError;

    /// Seal the credential fields of a [`CloudExportConfig`] for
    /// at-rest storage (core-error surface; see kasirmu-export).
    pub fn seal_cloud_export_credentials(
        config: &CloudExportConfig,
    ) -> Result<CloudExportConfig, CoreError> {
        Ok(kasirmu_export::cloud_destination::seal_cloud_export_credentials(config)?)
    }

    /// Reverse of [`seal_cloud_export_credentials`] (core-error
    /// surface; see kasirmu-export).
    pub fn unseal_cloud_export_credentials(
        config: CloudExportConfig,
    ) -> Result<CloudExportConfig, CoreError> {
        Ok(kasirmu_export::cloud_destination::unseal_cloud_export_credentials(config)?)
    }
}

/// Shared email scheduling & sending logic. The wrappers pass core's
/// timezone table (`crate::timezone::resolve_offset`) into the generic
/// kasirmu-export functions, so scheduler and report bucketing keep
/// resolving a saved zone string through the one table.
pub mod email_sender {
    pub use kasirmu_export::email_sender::*;

    use crate::db::Store;
    use crate::error::CoreError;
    use crate::export::{AnalyticsBundle, ReportScheduleConfig};
    use crate::timezone::resolve_offset;

    /// Check whether a scheduled report should be sent now
    /// (core-error surface; see kasirmu-export).
    pub fn should_send_scheduled(
        store: &Store<'_>,
        schedule: &ReportScheduleConfig,
    ) -> Result<bool, CoreError> {
        kasirmu_export::email_sender::should_send_scheduled(store, schedule, resolve_offset)
    }

    /// Store-free variant of [`should_send_scheduled`] (core-error
    /// surface; see kasirmu-export).
    pub fn should_send_scheduled_with_last_sent(
        schedule: &ReportScheduleConfig,
        last_sent: Option<String>,
    ) -> Result<bool, CoreError> {
        Ok(
            kasirmu_export::email_sender::should_send_scheduled_with_last_sent(
                schedule,
                last_sent,
                resolve_offset,
            )?,
        )
    }

    /// Record a successful send timestamp to prevent duplicate sends.
    pub fn record_sent_timestamp(store: &Store<'_>) -> Result<(), CoreError> {
        kasirmu_export::email_sender::record_sent_timestamp(store)
    }

    /// The schedule period a delivery ledger row belongs to, evaluated
    /// now in the schedule timezone.
    #[must_use]
    pub fn delivery_period(schedule: &ReportScheduleConfig) -> String {
        kasirmu_export::email_sender::delivery_period(schedule, resolve_offset)
    }

    /// Whether `recipient` already received the report for `period`.
    pub fn recipient_delivered(
        store: &Store<'_>,
        period: &str,
        recipient: &str,
    ) -> Result<bool, CoreError> {
        kasirmu_export::email_sender::recipient_delivered(store, period, recipient)
    }

    /// Record that `recipient` received the report for `period`.
    pub fn record_recipient_delivered(
        store: &Store<'_>,
        period: &str,
        recipient: &str,
    ) -> Result<(), CoreError> {
        kasirmu_export::email_sender::record_recipient_delivered(store, period, recipient)
    }

    /// Delete ledger rows for every period except `current_period`.
    pub fn prune_stale_deliveries(
        store: &Store<'_>,
        current_period: &str,
    ) -> Result<usize, CoreError> {
        kasirmu_export::email_sender::prune_stale_deliveries(store, current_period)
    }

    /// Load the analytics bundle for a schedule's lookback window
    /// (database phase only; see kasirmu-export).
    pub fn load_analytics_bundle(
        store: &Store<'_>,
        schedule: &ReportScheduleConfig,
        store_name: &str,
    ) -> Result<AnalyticsBundle, CoreError> {
        kasirmu_export::email_sender::load_analytics_bundle(store, schedule, store_name)
    }

    /// Generate a filtered report email for the scheduled period
    /// (core-error surface; see kasirmu-export).
    pub fn generate_filtered_report_email(
        store: &Store<'_>,
        schedule: &ReportScheduleConfig,
        store_name: &str,
    ) -> Result<super::email_report::ReportEmail, CoreError> {
        kasirmu_export::email_sender::generate_filtered_report_email(store, schedule, store_name)
    }

    /// Resolve the current instant in a named IANA timezone (falling
    /// back to UTC when the name is unknown).
    pub fn resolve_now_in_timezone(tz_name: &str) -> chrono::DateTime<chrono::FixedOffset> {
        kasirmu_export::email_sender::resolve_now_in_timezone(tz_name, resolve_offset)
    }
}

impl SettingsStore for Store<'_> {
    type Error = CoreError;

    fn get_setting(&self, key: &str) -> Result<Option<String>, CoreError> {
        Store::get_setting(self, key)
    }

    fn set_setting(&self, key: &str, value: &str) -> Result<(), CoreError> {
        Store::set_setting(self, key, value)
    }

    fn delete_settings_with_prefix_except(
        &self,
        prefix: &str,
        keep_prefix: &str,
    ) -> Result<usize, CoreError> {
        // `prefix` / `keep_prefix` are generated by kasirmu-export's
        // schedule_period (digits, '-', 'W' behind a fixed literal), so
        // neither LIKE pattern can contain a wildcard of its own.
        let deleted = self.conn().execute(
            "DELETE FROM settings WHERE key LIKE ?1 AND key NOT LIKE ?2",
            rusqlite::params![format!("{prefix}%"), format!("{keep_prefix}%")],
        )?;
        Ok(deleted)
    }
}

impl AnalyticsBundleSource for Store<'_> {
    type Error = CoreError;

    fn export_analytics_bundle(
        &self,
        config: ExportConfig,
        tenant_id: &str,
        store_name: &str,
    ) -> Result<AnalyticsBundle, CoreError> {
        Store::export_analytics_bundle(self, config, tenant_id, store_name)
    }
}

/// Convert a rusqlite Value to its string representation.
fn value_to_string(val: rusqlite::types::Value) -> String {
    match val {
        rusqlite::types::Value::Null => String::default(),
        rusqlite::types::Value::Integer(i) => i.to_string(),
        rusqlite::types::Value::Real(f) => f.to_string(),
        rusqlite::types::Value::Text(s) => s,
        rusqlite::types::Value::Blob(b) => format!("<{} bytes>", b.len()),
    }
}

impl Store<'_> {
    /// Export a complete analytics bundle across all report types.
    ///
    /// # Arguments
    ///
    /// * `config` — date range, limit, and threshold knobs.
    /// * `tenant_id` — tenant identifier (empty string for standalone).
    /// * `store_name` — human-readable store name for the metadata header.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if any of the underlying report queries fail.
    pub fn export_analytics_bundle(
        &self,
        config: ExportConfig,
        tenant_id: &str,
        store_name: &str,
    ) -> Result<AnalyticsBundle, CoreError> {
        let daily_revenue = self.daily_revenue(&config.start_date, &config.end_date)?;
        let weekly_revenue = self.weekly_revenue(&config.start_date, &config.end_date)?;
        let monthly_revenue = self.monthly_revenue(&config.start_date, &config.end_date)?;
        let top_products = self.top_products(
            &config.start_date,
            &config.end_date,
            config.top_product_limit,
            "revenue",
        )?;
        let hourly_heatmap = self.hourly_heatmap(&config.start_date, &config.end_date)?;
        let category_breakdown = self.category_breakdown(&config.start_date, &config.end_date)?;
        let low_stock_alerts = self.low_stock_alerts_at_location(
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            config.low_stock_threshold,
        )?;
        let active_stock_alerts =
            self.active_stock_alerts(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID)?;
        let category_popularity = self.category_popularity(3)?;
        let category_forecast =
            self.category_forecast(&config.start_date, &config.end_date, "weekly", 10)?;

        let exported_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        Ok(AnalyticsBundle {
            metadata: ExportMetadata {
                exported_at,
                tenant_id: tenant_id.to_string(),
                store_name: store_name.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            daily_revenue,
            weekly_revenue,
            monthly_revenue,
            top_products,
            hourly_heatmap,
            category_breakdown,
            low_stock_alerts,
            active_stock_alerts,
            category_popularity,
            category_forecast,
        })
    }
}

impl Store<'_> {
    /// Save the report schedule configuration to the settings table.
    pub fn save_report_schedule(&self, config: &ReportScheduleConfig) -> Result<(), CoreError> {
        kasirmu_export::save_report_schedule(self, config)
    }

    /// Load the report schedule configuration from the settings table.
    /// Returns `None` if no schedule has been saved yet.
    pub fn get_report_schedule(&self) -> Result<Option<ReportScheduleConfig>, CoreError> {
        kasirmu_export::get_report_schedule(self)
    }

    /// Save the cloud export configuration to the settings table,
    /// sealing its credential fields at rest (see kasirmu-export).
    pub fn save_cloud_export_config(
        &self,
        config: &cloud_destination::CloudExportConfig,
    ) -> Result<(), CoreError> {
        kasirmu_export::cloud_destination::save_cloud_export_config(self, config)
    }

    /// Load the cloud export configuration from the settings table.
    /// Returns `None` if no config has been saved yet.
    pub fn get_cloud_export_config(
        &self,
    ) -> Result<Option<cloud_destination::CloudExportConfig>, CoreError> {
        kasirmu_export::cloud_destination::get_cloud_export_config(self)
    }

    /// Save the SMTP config to the settings table, sealing the
    /// password at rest (see kasirmu-export).
    pub fn save_smtp_config(&self, config: &email_report::SmtpConfig) -> Result<(), CoreError> {
        kasirmu_export::email_report::save_smtp_config(self, config)
    }

    /// Save an SMTP config given as raw JSON, applying the
    /// keep-on-blank merge (see kasirmu-export).
    pub fn save_smtp_config_json(&self, incoming: &str) -> Result<(), CoreError> {
        kasirmu_export::email_report::save_smtp_config_json(self, incoming)
    }

    /// Merge an incoming `smtp_config` blob with the stored one
    /// WITHOUT writing it (see kasirmu-export).
    pub fn merged_smtp_password_json(&self, incoming: &str) -> Result<String, CoreError> {
        kasirmu_export::email_report::merged_smtp_password_json(self, incoming)
    }

    /// Whether an SMTP password is stored — a boolean, never the secret.
    pub fn smtp_password_configured(&self) -> Result<bool, CoreError> {
        kasirmu_export::email_report::smtp_password_configured(self)
    }

    /// Load the SMTP config from the settings table, decrypting the
    /// password transparently (see kasirmu-export).
    pub fn get_smtp_config(&self) -> Result<Option<email_report::SmtpConfig>, CoreError> {
        kasirmu_export::email_report::get_smtp_config(self)
    }

    /// Build a custom report from user-selected columns and filters.
    ///
    /// Column names are validated against a per-dataset whitelist in
    /// kasirmu-export; this delegates through the `CustomReportStore`
    /// seam so the SQL executes on this store's connection.
    pub fn build_custom_report(
        &self,
        req: CustomReportRequest,
    ) -> Result<CustomReportResponse, CoreError> {
        kasirmu_export::build_custom_report(self, req)
    }
}

impl CustomReportStore for Store<'_> {
    type Error = CoreError;

    fn tz_modifier(&self) -> String {
        Store::tz_modifier(self)
    }

    fn check_date_bound(&self, field: &'static str, value: &str) -> Result<(), CoreError> {
        crate::db::reports::check_date_bound(field, value)
    }

    fn query_custom_report(
        &self,
        sql: &str,
        params: &[String],
    ) -> Result<Vec<Vec<String>>, CoreError> {
        let mut stmt = self.conn().prepare(sql).map_err(|e| {
            CoreError::Internal(format!("failed to prepare custom report query: {e}"))
        })?;
        let col_count = stmt.column_count();
        let param_refs: Vec<&dyn rusqlite::types::ToSql> = params
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();
        let rows = stmt
            .query_map(param_refs.as_slice(), |row| {
                let mut row_data = Vec::with_capacity(col_count);
                for i in 0..col_count {
                    let val: rusqlite::types::Value = row.get(i)?;
                    row_data.push(value_to_string(val));
                }
                Ok(row_data)
            })
            .map_err(|e| CoreError::Internal(format!("failed to query custom report: {e}")))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                CoreError::Internal(format!("failed to collect custom report rows: {e}"))
            })?;
        Ok(rows)
    }
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
