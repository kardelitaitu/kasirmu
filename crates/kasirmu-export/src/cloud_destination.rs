//! Cloud warehouse export destinations for the analytics bundle.
/*
last audited 31-08-26 by TDD-Agent (rounds H+I follow-up to slice D2; identifiers validated, request bounds added)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: COR-35 FIXED 25-07-26 for VALUES only — bind variables take row values out of the SQL text, but database/schema/table were still interpolated into the INSERT verbatim, and project_id/dataset/table into the insertAll URL path. Both closed in round H: snowflake_insert_statement and bigquery_insert_url are pure, tested, and reject anything outside the identifier grammar. The stamp's "eliminating the backslash-escape injection class" read as the class being shut, which is why the other half sat open for a month. COR-31 FIXED HERE in round I: all three request sites now build through http_client(), which bounds connect (10s) and total (120s) time; the total stays above the 60s statement timeout the request itself asks for, and a test pins that relationship. COR-31 repo-wide status, corrected in round L: an earlier version of this stamp claimed "15 untimed Client::new() sites in 10 other files" and that number was WRONG — it was produced by grepping for Client::new() and .build() without checking whether the resulting request carried a request-level .timeout(). It counted doc-comment mentions, MockNotificationClient::new() examples, and code that was already bounded. The measured set was 7 sites in 4 files: whatsapp x2, sync_pull x1, platform/startup/src/rate_sync.rs x1 (all three fixed in round L), plus the three kasirmu-payment drivers (stripe, square, qris), which are genuinely untimed but were deliberately LEFT that way — see the payment note. license_verification x5 and sync_client are already bounded by RequestBuilder::timeout and never needed anything. Lesson recorded where the bad claim was written: an unbounded-request audit has to end at the request, not at the client. Still open, unchanged: service-account key + Snowflake password persisted in settings JSON (base64 != encryption, COR-17/30 family).
next: COR-17/30 FIXED 2026-10-04 — the BigQuery service-account key and the Snowflake password are now sealed at rest by seal_cloud_export_credentials/unseal_cloud_export_credentials (kasirmu-crypto CloudExportAtRest family), so the stored cloud_export_config JSON carries ciphertext for its two secret fields while identifiers stay legible; a pre-sealing plaintext row is still read as legacy and re-sealed on next save. Remaining: wire save/get_cloud_export_config to a caller — neither has one today, which is the only reason the above are latent. The "carry the http_client() pattern to the 15 remaining COR-31 sites" clause is STRUCK 2026-10-04: the findings above already corrected that count to 7 sites in 4 files, all fixed in round L, and the last genuine site (the image-push daemon, platform/sync/src/image_push.rs) was bounded 2026-10-04. The four conflict-list/resolve commands the 2026-10-04 sweep named are now bounded: the tablet pair went through `bounded_conflict_client()` in 1704147fc (apps/mobile-tauri/src/commands/sync.rs:600, :649), and the desktop pair through the same helper added 2026-10-04 (apps/desktop-tauri/src/commands/sync.rs:389, :437). User-initiated UI calls, but a hang there pins the operator's spinner forever, so both shells bound connect (10s) and total (30s). | perf: 50-row batched inserts
*/
//!
//! Defines export targets (`BigQuery`, Snowflake) and their respective
//! connection configurations. The [`crate::cloud_destination::CloudExporter`] trait provides a
//! uniform interface for sending the `AnalyticsBundle` (its sibling in this
//! module) to each destination via REST/HTTP.
//!
//! # Configuration
//!
//! The [`crate::cloud_destination::CloudExportConfig`] is persisted in the `settings` table under
//! key `cloud_export_config` as JSON (same pattern as `ReportScheduleConfig`,
//! the sibling config in this module), reached through
//! kasirmu-core's `Store::get_cloud_export_config`. Destination identifiers
//! (`database`/`schema`/`table`, `project_id`/`dataset`/`table`) are
//! allow-listed before use: bind variables protect values, never
//! identifiers, and identifiers are interpolated verbatim into the SQL
//! statement and the insertAll URL path (B51).
//!
//! # Usage
//!
//! ```rust,ignore
//! let config = store
//!     .get_cloud_export_config()?
//!     .expect("cloud export is not configured");
//! let result = CloudExporter::export(&bundle, &config).await?;
//! ```

use serde::{Deserialize, Serialize};

use crate::{ExportError, SettingsStore};

#[path = "cloud_destination_selection.rs"]
mod selection;

#[cfg(test)]
use selection::CLOUD_REPORT_TYPES;
use selection::selected_report_rows;

/// Supported cloud warehouse destinations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ExportDestination {
    /// Google `BigQuery` — requires a service-account JSON key.
    BigQuery(BigQueryConfig),
    /// Snowflake — requires account URL + user credentials.
    Snowflake(SnowflakeConfig),
}

impl ExportDestination {
    /// Human-readable label for the destination type.
    pub fn label(&self) -> &str {
        match self {
            Self::BigQuery(_) => "BigQuery",
            Self::Snowflake(_) => "Snowflake",
        }
    }
}

/// `BigQuery` connection configuration.
#[derive(Clone, Serialize, Deserialize)]
pub struct BigQueryConfig {
    /// GCP project ID.
    pub project_id: String,
    /// `BigQuery` dataset name.
    pub dataset: String,
    /// `BigQuery` table name.
    pub table: String,
    /// Service-account JSON key (base64-encoded for safe storage).
    pub service_account_key_b64: String,
    /// GCP region for the dataset (e.g. "US", "asia-southeast2").
    pub location: String,
}

impl std::fmt::Debug for BigQueryConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The service-account key is the full RSA private key in base64;
        // a derived Debug would print it into any log line or bug report
        // that renders the config. Identifiers stay legible, as with
        // SnowflakeConfig's password.
        f.debug_struct("BigQueryConfig")
            .field("project_id", &self.project_id)
            .field("dataset", &self.dataset)
            .field("table", &self.table)
            .field("service_account_key_b64", &"<redacted>")
            .field("location", &self.location)
            .finish()
    }
}

impl BigQueryConfig {
    /// Create a new `BigQuery` config.
    pub fn new(
        project_id: impl Into<String>,
        dataset: impl Into<String>,
        table: impl Into<String>,
        service_account_key_b64: impl Into<String>,
        location: impl Into<String>,
    ) -> Self {
        Self {
            project_id: project_id.into(),
            dataset: dataset.into(),
            table: table.into(),
            service_account_key_b64: service_account_key_b64.into(),
            location: location.into(),
        }
    }
}

/// Snowflake connection configuration.
#[derive(Clone, Serialize, Deserialize)]
pub struct SnowflakeConfig {
    /// Snowflake account URL (e.g. `https://xyz12345.us-east-1.snowflakecomputing.com`).
    pub account_url: String,
    /// Snowflake warehouse name.
    pub warehouse: String,
    /// Database name.
    pub database: String,
    /// Schema name.
    pub schema: String,
    /// Table name for ingestion.
    pub table: String,
    /// Username for authentication.
    pub username: String,
    /// Password or private key for authentication.
    pub password: String,
}
impl std::fmt::Debug for SnowflakeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnowflakeConfig")
            .field("account_url", &self.account_url)
            .field("warehouse", &self.warehouse)
            .field("database", &self.database)
            .field("schema", &self.schema)
            .field("table", &self.table)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl SnowflakeConfig {
    /// Create a new Snowflake config.
    pub fn new(
        account_url: impl Into<String>,
        warehouse: impl Into<String>,
        database: impl Into<String>,
        schema: impl Into<String>,
        table: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        Self {
            account_url: account_url.into(),
            warehouse: warehouse.into(),
            database: database.into(),
            schema: schema.into(),
            table: table.into(),
            username: username.into(),
            password: password.into(),
        }
    }
}

/// Persisted configuration for cloud warehouse export.
///
/// Stored in the `settings` table under key `cloud_export_config`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudExportConfig {
    /// Whether cloud export is enabled.
    pub enabled: bool,
    /// Selected destination.
    pub destination: ExportDestination,
    /// Include all report types or only selected ones.
    pub include_all_reports: bool,
    /// Specific report types to include when `include_all_reports` is false.
    pub report_types: Vec<String>,
}

impl Default for CloudExportConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            destination: ExportDestination::BigQuery(BigQueryConfig::new("", "", "", "", "")),
            include_all_reports: true,
            report_types: Vec::new(),
        }
    }
}

/// Settings key used to persist the cloud export config.
pub const CLOUD_EXPORT_SETTINGS_KEY: &str = "cloud_export_config";

/// Seal the credential fields of a [`CloudExportConfig`] for at-rest storage.
///
/// Only two fields are secrets: `BigQueryConfig::service_account_key_b64` and
/// `SnowflakeConfig::password`. Everything else is an identifier and stays
/// legible. The values are sealed with [`kasirmu_crypto`] under the
/// `CloudExportAtRest` family, exactly as `smtp_config` seals its password field.
///
/// Idempotent enough to be safe on an already-sealed config: sealing twice wraps
/// ciphertext in another layer that unsealing still peels, but callers should pass
/// a fresh config from the UI, which they do. The round-trip pin calls save then
/// load and asserts the plaintext returns, so the two halves cannot drift.
pub fn seal_cloud_export_credentials(
    config: &CloudExportConfig,
) -> Result<CloudExportConfig, ExportError> {
    seal_cloud_export_credentials_with(config, kasirmu_crypto::encrypt_cloud_export_secret)
}

/// [`seal_cloud_export_credentials`] with the encryptor injected.
///
/// The seam exists for the failure arm: the real encryptor only fails
/// when key derivation does, which no test can force, and that arm is
/// the one that must never degrade — a sealing failure refuses, it
/// never hands the plaintext credential onward to be persisted.
fn seal_cloud_export_credentials_with<E: std::fmt::Display>(
    config: &CloudExportConfig,
    encrypt: impl Fn(&str) -> Result<String, E>,
) -> Result<CloudExportConfig, ExportError> {
    let mut sealed = config.clone();
    match &mut sealed.destination {
        ExportDestination::BigQuery(cfg) => {
            cfg.service_account_key_b64 = encrypt(&cfg.service_account_key_b64).map_err(|e| {
                ExportError::Internal(format!(
                    "failed to encrypt BigQuery service-account key: {e}"
                ))
            })?;
        }
        ExportDestination::Snowflake(cfg) => {
            cfg.password = encrypt(&cfg.password).map_err(|e| {
                ExportError::Internal(format!("failed to encrypt Snowflake password: {e}"))
            })?;
        }
    }
    Ok(sealed)
}

/// Reverse of [`seal_cloud_export_credentials`].
///
/// A credential that is not in our ciphertext format is a pre-sealing plaintext
/// and is returned unchanged (legacy passthrough), so an install that stored a
/// config before sealing existed keeps working; a value in ciphertext format that
/// fails to authenticate errors rather than being handed back as ciphertext.
pub fn unseal_cloud_export_credentials(
    mut config: CloudExportConfig,
) -> Result<CloudExportConfig, ExportError> {
    match &mut config.destination {
        ExportDestination::BigQuery(cfg) => {
            cfg.service_account_key_b64 = kasirmu_crypto::decrypt_cloud_export_secret(
                &cfg.service_account_key_b64,
            )
            .map_err(|e| {
                ExportError::Internal(format!(
                    "failed to decrypt BigQuery service-account key: {e}"
                ))
            })?;
        }
        ExportDestination::Snowflake(cfg) => {
            cfg.password =
                kasirmu_crypto::decrypt_cloud_export_secret(&cfg.password).map_err(|e| {
                    ExportError::Internal(format!("failed to decrypt Snowflake password: {e}"))
                })?;
        }
    }
    Ok(config)
}

/// Result of a cloud export operation.
#[derive(Debug, Clone, Serialize)]
pub struct CloudExportResult {
    /// Whether the export succeeded.
    pub success: bool,
    /// Number of rows exported.
    pub rows_exported: u64,
    /// Human-readable message (success detail or error).
    pub message: String,
}

/// One JSON POST to a warehouse endpoint, as the export orchestration
/// needs it: HTTP status code plus the parsed JSON body (`Null` when the
/// body is not JSON, matching the shells' previous `unwrap_or_default`).
///
/// The seam exists so the login/batch/classify orchestration — batch
/// boundaries, stopping at the first failed batch, never inserting
/// without a session token — is testable with a scripted transport
/// instead of a live warehouse. Production uses
/// [`ReqwestWarehouseHttp`], the only implementation that opens a socket.
type WarehousePostFuture<'a> = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<(u16, serde_json::Value), String>> + Send + 'a>,
>;

trait WarehouseHttp {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        bearer: Option<&'a str>,
        body: &'a serde_json::Value,
    ) -> WarehousePostFuture<'a>;
}

struct ReqwestWarehouseHttp(reqwest::Client);

impl WarehouseHttp for ReqwestWarehouseHttp {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        bearer: Option<&'a str>,
        body: &'a serde_json::Value,
    ) -> WarehousePostFuture<'a> {
        Box::pin(async move {
            let mut request = self
                .0
                .post(url)
                .header("Accept", "application/json")
                .json(body);
            if let Some(token) = bearer {
                request = request.bearer_auth(token);
            }
            let resp = request.send().await.map_err(|e| e.to_string())?;
            let status = resp.status().as_u16();
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            Ok((status, body))
        })
    }
}

/// The GCP OAuth2 token endpoint. The JWT assertion's `aud` claim and
/// the exchange POST must name the same URL: the assertion is a signed
/// credential, and it must only ever be sent to the endpoint it was
/// minted for.
const GCP_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// One form POST to the GCP token endpoint, returning the HTTP status
/// code plus the parsed JSON body (`Null` when the body is not JSON).
/// The seam exists so the token-exchange orchestration — refuse
/// a bad key before any request, send the assertion only to
/// [`GCP_TOKEN_URL`] with the jwt-bearer grant, refuse a body with no
/// usable token — is testable with a scripted transport instead of
/// Google. Production uses [`ReqwestWarehouseHttp`], the only
/// implementation that opens a socket.
type GcpTokenPostFuture<'a> = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<(u16, serde_json::Value), String>> + Send + 'a>,
>;

trait GcpTokenHttp {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        fields: &'a [(&'a str, &'a str)],
    ) -> GcpTokenPostFuture<'a>;
}

impl GcpTokenHttp for ReqwestWarehouseHttp {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        fields: &'a [(&'a str, &'a str)],
    ) -> GcpTokenPostFuture<'a> {
        Box::pin(async move {
            let resp = self
                .0
                .post(url)
                .form(fields)
                .send()
                .await
                .map_err(|e| format!("token request: {e}"))?;
            let status = resp.status().as_u16();
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            Ok((status, body))
        })
    }
}

/// `200 OK`-style label for a status code, as `StatusCode::to_string`
/// rendered it when the shells held the response directly.
fn status_label(code: u16) -> String {
    reqwest::StatusCode::from_u16(code)
        .map(|status| status.to_string())
        .unwrap_or_else(|_| code.to_string())
}

/// Trait for exporting analytics data to cloud warehouse destinations.
pub struct CloudExporter;

impl CloudExporter {
    /// Export an analytics bundle to the configured cloud destination.
    ///
    /// Dispatches to the appropriate destination-specific implementation
    /// based on the `config.destination` variant.
    pub async fn export(
        bundle: &crate::AnalyticsBundle,
        config: &CloudExportConfig,
    ) -> Result<CloudExportResult, ExportError> {
        // Every refusal that can be decided locally happens here, before
        // a socket opens: a disabled config must not export at all, and
        // blank credentials or hostile identifiers must not be carried
        // to a warehouse login endpoint to be discovered there.
        if !config.enabled {
            return Err(ExportError::Validation {
                field: "enabled",
                message: "cloud export is disabled in the saved configuration".into(),
            });
        }
        validate_destination_config(&config.destination)?;

        // Unselected rows (low-stock cost, gross profit) must not be sent.
        let rows = selected_report_rows(bundle, config)?;
        if rows.is_empty() {
            return Ok(CloudExportResult {
                success: true,
                rows_exported: 0,
                message: "No data to export \u{2014} no rows in the selected reports.".to_string(),
            });
        }

        match &config.destination {
            ExportDestination::BigQuery(bq_config) => {
                Self::export_to_bigquery(&rows, bq_config).await
            }
            ExportDestination::Snowflake(sf_config) => {
                Self::export_to_snowflake(&rows, sf_config).await
            }
        }
    }

    /// Send analytics data to Google `BigQuery` via the Storage Write API
    /// (REST endpoint using service-account authentication).
    async fn export_to_bigquery(
        ndjson: &[serde_json::Value],
        config: &BigQueryConfig,
    ) -> Result<CloudExportResult, ExportError> {
        let key_json = decode_service_account_key(&config.service_account_key_b64)?;

        // Call BigQuery's tabledata.insertAll REST API.
        // This is a streaming insert — suitable for real-time analytics.
        let url = bigquery_insert_url(&config.project_id, &config.dataset, &config.table)?;

        let client = http_client()
            .map_err(|e| ExportError::Internal(format!("failed to build HTTP client: {e}")))?;

        // Obtain an OAuth2 access token from the service-account key.
        let http = ReqwestWarehouseHttp(client);
        let access_token = get_gcp_access_token_with(&http, &key_json)
            .await
            .map_err(|e| ExportError::Internal(format!("failed to get GCP token: {e}")))?;

        Self::export_to_bigquery_with(&http, &url, &access_token, ndjson, config).await
    }

    async fn export_to_bigquery_with(
        http: &dyn WarehouseHttp,
        url: &str,
        access_token: &str,
        ndjson: &[serde_json::Value],
        config: &BigQueryConfig,
    ) -> Result<CloudExportResult, ExportError> {
        let payload = bigquery_insert_payload(ndjson);
        // The whole bundle travels in this one insertAll request, so
        // a transport error after dispatch is an unknown outcome for
        // every row: it may have landed before the connection
        // dropped. Like the Snowflake INSERT path, that is a failed
        // result carrying the confirmed count (zero -- no response
        // confirmed any row), never a bare error an operator reads
        // as "nothing was exported" and retries into duplicates.
        let (status, body) = match http.post_json(url, Some(access_token), &payload).await {
            Ok(response) => response,
            Err(e) => {
                return Ok(CloudExportResult {
                    success: false,
                    rows_exported: 0,
                    message: format!(
                        "BigQuery request failed: {e}; outcome unknown for {} rows \u{2014} check the warehouse before retrying",
                        ndjson.len()
                    ),
                });
            }
        };
        Ok(bigquery_export_result(
            (200..300).contains(&status),
            &status_label(status),
            &body,
            config,
            ndjson.len(),
        ))
    }

    /// Send analytics data to Snowflake via the SQL REST API.
    ///
    /// Uses Snowflake's SQL statement execution endpoint to INSERT rows
    /// into the configured table via bulk INSERT statements (batched
    /// for efficiency).
    async fn export_to_snowflake(
        ndjson: &[serde_json::Value],
        config: &SnowflakeConfig,
    ) -> Result<CloudExportResult, ExportError> {
        let client = http_client()
            .map_err(|e| ExportError::Internal(format!("failed to build HTTP client: {e}")))?;
        Self::export_to_snowflake_with(&ReqwestWarehouseHttp(client), ndjson, config).await
    }

    async fn export_to_snowflake_with(
        http: &dyn WarehouseHttp,
        ndjson: &[serde_json::Value],
        config: &SnowflakeConfig,
    ) -> Result<CloudExportResult, ExportError> {
        let row_count = ndjson.len();
        let (login_url, stmt_url) = snowflake_urls(&config.account_url);

        // Step 1: Authenticate and get a session token. No INSERT is
        // attempted without one: a login body with no token refuses
        // here, before any statement carries the configured identifiers.
        // The HTTP status is checked first and on its own: it is the
        // authentication verdict, so a non-2xx login (refused
        // credentials, a proxy/SSO redirect, a server failure) refuses
        // even when its body carries a token-shaped field — that token
        // was never granted for this login and must not travel to the
        // statements endpoint as a bearer.
        let (auth_status, auth_body) = http
            .post_json(&login_url, None, &snowflake_login_body(config))
            .await
            .map_err(|e| ExportError::Internal(format!("Snowflake auth request failed: {e}")))?;
        if !(200..300).contains(&auth_status) {
            return Err(ExportError::Internal(format!(
                "Snowflake auth failed — login returned {}: {}",
                status_label(auth_status),
                auth_body
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("unknown error")
            )));
        }
        let token = snowflake_session_token(&auth_body)?;

        // Step 2: Build INSERT statements in batches (50 rows per batch),
        // stopping at the first batch that does not complete so later
        // rows are never written past an outcome the operator has not
        // seen. Only HTTP 200 means the statement finished: the SQL
        // API answers 202 while a statement is still executing past
        // its synchronous window, and that batch may yet be rejected,
        // so a 202 is an unknown outcome, never an exported batch.
        // `exported` counts batches the warehouse confirmed, so a
        // mid-export failure reports the inserted prefix instead of
        // inviting a whole-bundle retry that duplicates it. A
        // transport error after dispatch is the same unknown outcome
        // as a 202 -- the batch may have landed before the connection
        // dropped -- so it too is a failed result carrying the
        // confirmed prefix, never a bare error that discards it.
        // (Auth transport errors stay errors: nothing was inserted.)
        let mut exported: u64 = 0;
        for chunk in ndjson.chunks(50) {
            let sql = snowflake_insert_statement(
                &config.database,
                &config.schema,
                &config.table,
                chunk.len(),
            )?;
            let bindings = snowflake_bindings(chunk);
            let (stmt_status, stmt_body) = match http
                .post_json(
                    &stmt_url,
                    Some(token),
                    &snowflake_statement_body(&sql, bindings, config),
                )
                .await
            {
                Ok(response) => response,
                Err(e) => {
                    return Ok(CloudExportResult {
                        success: false,
                        rows_exported: exported,
                        message: format!(
                            "Snowflake INSERT request failed: {e}; outcome unknown after {exported} confirmed rows \u{2014} check the warehouse before retrying"
                        ),
                    });
                }
            };
            if stmt_status != 200 {
                return Ok(snowflake_insert_failure(
                    &status_label(stmt_status),
                    &stmt_body,
                    exported,
                ));
            }
            exported += chunk.len() as u64;
        }

        Ok(CloudExportResult {
            success: true,
            rows_exported: row_count as u64,
            message: format!(
                "Exported {} rows to Snowflake {}.{}.{}",
                row_count, config.database, config.schema, config.table
            ),
        })
    }
}

/// Refuse a destination config that cannot or must not be used, before
/// any network traffic carries its credentials anywhere.
///
/// Identifier grammar is delegated to the same builders the request
/// paths use, so the pre-flight and the request can never disagree.
/// The Snowflake account URL must be a plain `https://` base: the login
/// POST carries the password, so an `http://` URL, embedded userinfo,
/// or a query/fragment smuggled in from settings is refused rather
/// than honoured.
fn validate_destination_config(destination: &ExportDestination) -> Result<(), ExportError> {
    match destination {
        ExportDestination::BigQuery(cfg) => {
            if cfg.service_account_key_b64.trim().is_empty() {
                return Err(ExportError::Validation {
                    field: "service_account_key_b64",
                    message: "BigQuery service-account key is blank".into(),
                });
            }
            bigquery_insert_url(&cfg.project_id, &cfg.dataset, &cfg.table)?;
        }
        ExportDestination::Snowflake(cfg) => {
            for (field, value) in [
                ("username", &cfg.username),
                ("password", &cfg.password),
                ("warehouse", &cfg.warehouse),
            ] {
                if value.trim().is_empty() {
                    return Err(ExportError::Validation {
                        field,
                        message: format!("Snowflake {field} is blank"),
                    });
                }
            }
            if !is_safe_snowflake_account_url(&cfg.account_url) {
                return Err(ExportError::Validation {
                    field: "account_url",
                    // The refused value is never echoed: the forms
                    // refused here are exactly the ones that can carry
                    // a secret (userinfo password, query token), and
                    // this message reaches operator logs.
                    message: "the configured account URL is not a plain https:// \
                              Snowflake account URL; the login request carries \
                              the password, so http, userinfo, query and \
                              fragment forms are refused"
                        .into(),
                });
            }
            snowflake_insert_statement(&cfg.database, &cfg.schema, &cfg.table, 1)?;
        }
    }
    Ok(())
}

/// Is `url` a plain `https://host[/path]` base with nothing smuggled in?
fn is_safe_snowflake_account_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    !host.is_empty()
        && !rest
            .chars()
            .any(|c| c.is_whitespace() || c == '@' || c == '?' || c == '#')
}

/// Columns the Snowflake exporter writes, in bind order.
const SNOWFLAKE_COLUMNS: [&str; 5] = [
    "exported_at",
    "tenant_id",
    "store_name",
    "report_type",
    "report_data",
];

/// Seconds the Snowflake statements API is told a batch may take.
const SNOWFLAKE_STATEMENT_TIMEOUT_SECS: u64 = 60;

/// Connect bound for every warehouse request. Short on purpose: this covers
/// a host that neither accepts the connection nor refuses it, which needs
/// no server cooperation to detect.
const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Overall bound. Must stay above [`SNOWFLAKE_STATEMENT_TIMEOUT_SECS`] or
/// the client would abort batches the warehouse is still legitimately
/// running — a worse bug than the hang being fixed. Pinned by a test.
const HTTP_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Build the HTTP client used for every warehouse request in this module.
///
/// COR-31: these clients used to be plain clients, which have NO
/// timeout at all. A warehouse endpoint that accepts the TCP connection and
/// then stops answering parks the export task forever, and whoever
/// triggered the export — a schedule or an operator pressing a button —
/// waits on it indefinitely.
///
/// reqwest exposes no getter for either bound, so "is the client
/// bounded" is guaranteed by construction instead: this is the only client
/// constructor in the module and all three request sites call it. What the
/// test pins is the relationship between the two numbers, which is the part
/// a future edit can get wrong silently.
///
/// The builder also sets `no_proxy` and refuses redirects: warehouse
/// requests carry bearer/session tokens, the Snowflake login password
/// and exported row bodies, and the GCP exchange carries a signed JWT
/// assertion minted for one endpoint. None of that may be re-aimed by
/// env/system proxy config or a 3xx answer (a 307 preserves the body;
/// reqwest strips only its known sensitive headers cross-host). A
/// redirect answer surfaces to the caller as its status instead. A
/// builder failure stays an `Err` the callers surface — never a plain
/// fallback client.
fn http_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .timeout(HTTP_REQUEST_TIMEOUT)
        .build()
}

/// Is `s` a Snowflake identifier we are willing to write into SQL text?
///
/// Deliberately the strict unquoted form — `[A-Za-z_][A-Za-z0-9_$]*`, at
/// most 255 chars — rather than double-quoting the value. Quoting would
/// accept more names but silently changes Snowflake's semantics
/// (quoted identifiers are case-sensitive, so `"MYTABLE"` stops matching
/// a table created as `MYTABLE`), and it still needs to reject an
/// embedded `"`. Rejecting is the honest option: identifiers cannot be
/// bound, so they are the one part of the statement that must be
/// validated rather than transported.
fn is_safe_sql_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// Is `s` a GCP project ID? Separate rule because project IDs legitimately
/// contain hyphens (`my-project-123`), which Snowflake and `BigQuery`
/// identifiers must not — applying the SQL rule here rejected real configs.
/// A hyphen cannot break out of a URL path segment, so it is safe to allow;
/// `.`, `/`, `?`, `#`, whitespace and quotes stay rejected.
fn is_safe_gcp_project_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Build the `BigQuery` `tabledata.insertAll` URL.
///
/// Extracted so the identifiers can be checked without an HTTP server.
/// The host is a literal, so a hostile value cannot redirect the request
/// or carry the bearer token elsewhere — but `?`, `#`, `/` or a space in
/// a project/dataset/table field would silently retarget or truncate the
/// API call, sending rows somewhere other than the configured table.
fn bigquery_insert_url(
    project_id: &str,
    dataset: &str,
    table: &str,
) -> Result<String, ExportError> {
    if !is_safe_gcp_project_id(project_id) {
        return Err(ExportError::Validation {
            field: "project_id",
            message: format!(
                "{project_id:?} is not a valid GCP project id; it is interpolated into the \
                 insertAll URL path, so it must start with a letter or underscore and contain \
                 only letters, digits, '_' and '-'"
            ),
        });
    }
    for (field, value) in [("dataset", dataset), ("table", table)] {
        if !is_safe_sql_identifier(value) {
            return Err(ExportError::Validation {
                field,
                message: format!(
                    "{value:?} is not a valid BigQuery identifier; it is interpolated into the \
                     insertAll URL path, so it must start with a letter or underscore and \
                     contain only letters, digits, '_' and '$"
                ),
            });
        }
    }
    Ok(format!(
        "https://bigquery.googleapis.com/bigquery/v2/projects/{project_id}/datasets/{dataset}/tables/{table}/insertAll"
    ))
}

/// Build the batched `INSERT` for `row_count` rows.
///
/// Split out of the HTTP shell in `send_to_snowflake` so the statement
/// text — the artifact COR-35 changed, and the only part that reaches the
/// customer's warehouse as SQL — can be asserted without a server.
fn snowflake_insert_statement(
    database: &str,
    schema: &str,
    table: &str,
    row_count: usize,
) -> Result<String, ExportError> {
    // COR-35 closed the VALUES half of the injection class; this closes
    // the other half. Bind variables take values out of the SQL text but
    // do nothing for identifiers, which are still interpolated below
    // straight from the persisted `cloud_export_config` setting.
    for (field, value) in [("database", database), ("schema", schema), ("table", table)] {
        if !is_safe_sql_identifier(value) {
            return Err(ExportError::Validation {
                field,
                message: format!(
                    "{value:?} is not a valid Snowflake identifier; it would be written into \
                     the statement as SQL text, so it must start with a letter or underscore \
                     and contain only letters, digits, '_' and '$ (max 255 chars)"
                ),
            });
        }
    }

    // COR-35 fix: build the statement with bind variables ("?" placeholders
    // plus a "bindings" map) instead of string-concatenated, quote-escaped
    // literals. Snowflake treats "\" as an escape inside string literals,
    // so a user-controlled value ending in a backslash (product/store
    // names) previously escaped the closing quote and broke out of the
    // literal — SQL injection into the customer's warehouse. Bind values
    // are transported out-of-band and never parsed as SQL text.
    let row_placeholder = "(?, ?, ?, ?, PARSE_JSON(?))";
    let mut sql = format!(
        "INSERT INTO {}.{}.{} ({}) VALUES ",
        database,
        schema,
        table,
        SNOWFLAKE_COLUMNS.join(", ")
    );
    sql.push_str(
        &std::iter::repeat_n(row_placeholder, row_count)
            .collect::<Vec<_>>()
            .join(", "),
    );
    sql.push(';');
    Ok(sql)
}

/// Stamp one report row with the bundle export metadata.
fn stamp_report_row(
    meta: &crate::ExportMetadata,
    report_type: &str,
    data: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "exported_at": meta.exported_at,
        "tenant_id": meta.tenant_id,
        "store_name": meta.store_name,
        "version": meta.version,
        "report_type": report_type,
        "data": data,
    })
}

/// Append every item of one report section as a stamped row.
///
/// A row that cannot serialize refuses the whole export: dropping it
/// would send an incomplete bundle to the warehouse while the insert
/// reports success over the remaining rows.
fn append_report_rows<T: serde::Serialize>(
    rows: &mut Vec<serde_json::Value>,
    meta: &crate::ExportMetadata,
    report_type: &str,
    items: &[T],
) -> Result<(), ExportError> {
    for item in items {
        let val = serde_json::to_value(item).map_err(|e| {
            ExportError::Internal(format!(
                "failed to serialize {report_type} row for cloud export: {e}"
            ))
        })?;
        rows.push(stamp_report_row(meta, report_type, val));
    }
    Ok(())
}

/// Convert an `AnalyticsBundle` to NDJSON rows, one per report type.
fn bundle_to_ndjson(
    bundle: &crate::AnalyticsBundle,
) -> Result<Vec<serde_json::Value>, ExportError> {
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let meta = &bundle.metadata;
    append_report_rows(&mut rows, meta, "daily_revenue", &bundle.daily_revenue)?;
    append_report_rows(&mut rows, meta, "weekly_revenue", &bundle.weekly_revenue)?;
    append_report_rows(&mut rows, meta, "monthly_revenue", &bundle.monthly_revenue)?;
    append_report_rows(&mut rows, meta, "top_products", &bundle.top_products)?;
    append_report_rows(&mut rows, meta, "hourly_heatmap", &bundle.hourly_heatmap)?;
    append_report_rows(
        &mut rows,
        meta,
        "category_breakdown",
        &bundle.category_breakdown,
    )?;
    append_report_rows(
        &mut rows,
        meta,
        "low_stock_alerts",
        &bundle.low_stock_alerts,
    )?;
    append_report_rows(
        &mut rows,
        meta,
        "active_stock_alerts",
        &bundle.active_stock_alerts,
    )?;
    append_report_rows(
        &mut rows,
        meta,
        "category_popularity",
        &bundle.category_popularity,
    )?;
    append_report_rows(
        &mut rows,
        meta,
        "category_forecast",
        &bundle.category_forecast,
    )?;
    Ok(rows)
}

/// Base64-decode a string.
fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    let engine = base64::engine::general_purpose::STANDARD;
    Engine::decode(&engine, input.as_bytes()).map_err(|e| format!("base64 decode: {e}"))
}

/// Obtain a GCP `OAuth2` access token using a service-account JSON key.
///
/// Every refusal that can be decided locally — unparseable key,
/// missing fields, unparseable private key — happens before the
/// exchange POST, so a bad key never reaches the token endpoint.
async fn get_gcp_access_token_with(
    http: &dyn GcpTokenHttp,
    key_json: &str,
) -> Result<String, String> {
    let key: serde_json::Value =
        serde_json::from_str(key_json).map_err(|e| format!("parse key: {e}"))?;

    // Create a JWT assertion for GCP OAuth.
    //
    // `.unwrap_or_default()` is deliberate here and NOT the fail-open shape its
    // siblings in the session and picker-ticket paths had. A pre-epoch clock gives
    // `now = 0`, so this assertion carries `iat = 0` and `exp = 3600` -- a window
    // that closed in 1970. Google refuses it, so the export FAILS VISIBLY; nothing
    // is written to BigQuery under a timestamp nobody can verify. The `iat` an
    // operator would read in the token is wrong, which is a diagnosability cost,
    // not an authorisation one: unlike a session expiry, no local check consumes
    // this value, and the token's only reader is Google.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let assertion = build_gcp_jwt_assertion(&key, now)?;

    // Exchange the assertion for an access token. The assertion is a
    // signed credential: it goes only to GCP_TOKEN_URL, the endpoint
    // its `aud` claim names, with the jwt-bearer grant type. The HTTP
    // status is checked first and on its own: it is the grant verdict,
    // so a non-2xx response (a refused assertion, a proxy/SSO
    // redirect, a server failure) refuses even when its body carries
    // an access_token-shaped field — that token was never granted for
    // this assertion and must not travel to BigQuery as a bearer.
    let (status, body) = http
        .post_form(
            GCP_TOKEN_URL,
            &[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", &assertion),
            ],
        )
        .await?;
    if !(200..300).contains(&status) {
        return Err(match gcp_oauth_error_code(&body) {
            Some(code) => format!(
                "token endpoint returned {} (error: {code})",
                status_label(status)
            ),
            None => format!("token endpoint returned {}", status_label(status)),
        });
    }
    parse_gcp_access_token(&body)
}

/// Sign a string with an RSA256 private key (PKCS#8 PEM format).
///
/// GCP service-account keys are always PKCS#8 format, so only
/// PKCS#8 PEM parsing is needed.
fn sign_rsa256(message: &str, private_key_pem: &str) -> Result<Vec<u8>, String> {
    use rsa::PrivateKey;
    use rsa::pkcs1v15::SigningKey;
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::signature::{SignatureEncoding, Signer};
    use sha2::Sha256;

    // Parse the PEM-encoded private key directly via rsa's PEM feature.
    let private_key = PrivateKey::from_pkcs8_pem(private_key_pem)
        .map_err(|e| format!("RSA key parse from PEM: {e}"))?;

    // PKCS#1 v1.5 sign using the established pattern from license_verification.rs.
    let signing_key = SigningKey::<Sha256>::new(private_key);
    let signature = signing_key.sign(message.as_bytes());

    Ok(signature.to_vec())
}

/// Decode and validate the stored `BigQuery` service-account key.
///
/// Pure and pre-network: a blank, non-base64, non-UTF-8 or non-JSON key
/// is refused here rather than surfacing as a token-endpoint failure.
fn decode_service_account_key(key_b64: &str) -> Result<String, ExportError> {
    let key_bytes = base64_decode(key_b64)
        .map_err(|e| ExportError::Internal(format!("invalid base64 key: {e}")))?;
    let key_json = String::from_utf8(key_bytes)
        .map_err(|_| ExportError::Internal("service-account key is not valid UTF-8".into()))?;
    let _key: serde_json::Value = serde_json::from_str(&key_json)
        .map_err(|e| ExportError::Internal(format!("invalid service-account JSON: {e}")))?;
    Ok(key_json)
}

/// The `tabledata.insertAll` request body for NDJSON `rows`.
///
/// Every row carries a deterministic `insertId`: `insertAll`
/// deduplicates on it, so retrying the same bundle -- the
/// unknown-outcome transport-error case -- resends the same ids
/// instead of landing every row twice. The id hashes the row's
/// canonical JSON (object keys sorted, so key order cannot change
/// it) together with the row's position, so two identical rows in
/// one bundle stay distinct while a changed row gets a new id. A
/// regenerated bundle carries a new `exported_at` stamp in every
/// row, so it is a new snapshot with new ids, as it should be.
fn bigquery_insert_payload(rows: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({
        "kind": "bigquery#tableDataInsertAllRequest",
        "rows": rows.iter().enumerate().map(|(index, row)| {
            serde_json::json!({
                "insertId": bigquery_insert_id(index, row),
                "json": row,
            })
        }).collect::<Vec<_>>(),
    })
}

/// The deterministic `insertId` for the row at `index`; see
/// [`bigquery_insert_payload`].
fn bigquery_insert_id(index: usize, row: &serde_json::Value) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"kasirmu-bigquery-insert-v1");
    hasher.update(index.to_be_bytes());
    hasher.update(canonical_json(row).as_bytes());
    hex::encode(hasher.finalize())
}

/// `value` as JSON with object keys sorted at every depth, so two
/// equal rows hash identically regardless of key order (which
/// depends on how the row was constructed and on feature
/// unification in the build).
fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let inner: Vec<String> = entries
                .iter()
                .map(|(key, val)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_json(val)
                    )
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        serde_json::Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", inner.join(","))
        }
        scalar => serde_json::to_string(scalar).unwrap_or_default(),
    }
}

/// Classify a `BigQuery` insertAll response. A non-2xx is a failed
/// export result, not an error: the caller reports it to the operator.
///
/// A 2xx is not by itself a full success: insertAll answers 200 with
/// an `insertErrors` array naming the rows it rejected, and only the
/// unlisted rows were inserted. Reporting the whole bundle exported
/// would silently lose the rejected rows, so a non-empty
/// `insertErrors` is a failed (partial) result with the rejected
/// count, and a malformed one refuses the success claim outright
/// rather than being read as "no rows rejected". Only the
/// code-shaped `reason` of the first rejection is republished; the
/// warehouse `message`/`debugInfo` can carry row content.
fn bigquery_export_result(
    success: bool,
    status: &str,
    body: &serde_json::Value,
    config: &BigQueryConfig,
    row_count: usize,
) -> CloudExportResult {
    if !success {
        return CloudExportResult {
            success: false,
            rows_exported: 0,
            message: format!(
                "BigQuery returned {}: {}",
                status,
                body.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .unwrap_or("unknown error")
            ),
        };
    }
    match body.get("insertErrors") {
        None => {}
        Some(serde_json::Value::Array(errors)) if errors.is_empty() => {}
        Some(serde_json::Value::Array(errors)) => {
            let mut rejected = std::collections::BTreeSet::new();
            let mut first_reason: Option<&str> = None;
            let mut seen_first_entry = false;
            for entry in errors {
                match entry.get("index").and_then(serde_json::Value::as_u64) {
                    Some(index) if (index as usize) < row_count => {
                        rejected.insert(index);
                    }
                    _ => {
                        return CloudExportResult {
                            success: false,
                            rows_exported: 0,
                            message: "BigQuery reported rejected rows in a form \
                                      that does not name them; treating the \
                                      export as failed"
                                .to_string(),
                        };
                    }
                }
                // Only the first entry's reason may be reported as
                // the "first error"; if it is unusable, a later
                // entry's reason is not relabelled as the first.
                if !seen_first_entry {
                    seen_first_entry = true;
                    first_reason = entry
                        .get("errors")
                        .and_then(serde_json::Value::as_array)
                        .and_then(|errs| errs.first())
                        .and_then(|e| e.get("reason"))
                        .and_then(serde_json::Value::as_str)
                        .filter(|reason| {
                            !reason.is_empty()
                                && reason.len() <= 64
                                && reason.chars().all(|c| {
                                    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
                                })
                        });
                }
            }
            return CloudExportResult {
                success: false,
                rows_exported: (row_count - rejected.len()) as u64,
                message: match first_reason {
                    Some(reason) => format!(
                        "BigQuery rejected {} of {} rows (first error: {reason})",
                        rejected.len(),
                        row_count
                    ),
                    None => format!("BigQuery rejected {} of {} rows", rejected.len(), row_count),
                },
            };
        }
        Some(_) => {
            return CloudExportResult {
                success: false,
                rows_exported: 0,
                message: "BigQuery reported rejected rows in a form that does \
                          not name them; treating the export as failed"
                    .to_string(),
            };
        }
    }
    CloudExportResult {
        success: true,
        rows_exported: row_count as u64,
        message: format!(
            "Exported {} rows to BigQuery {}.{}",
            row_count, config.dataset, config.table
        ),
    }
}

/// Snowflake login and statement URLs for an account base URL. A
/// trailing slash on the configured URL must not produce `//session`.
fn snowflake_urls(account_url: &str) -> (String, String) {
    let base = account_url.trim_end_matches('/');
    (
        format!("{base}/session/v1/login-request"),
        format!("{base}/api/v2/statements"),
    )
}

/// The Snowflake session login request body.
fn snowflake_login_body(config: &SnowflakeConfig) -> serde_json::Value {
    serde_json::json!({
        "data": {
            "LOGIN_NAME": config.username,
            "PASSWORD": config.password,
        }
    })
}

/// The session token from a Snowflake login response body.
///
/// A blank/whitespace token is no session: it refuses here, like a
/// missing token (and like the GCP access-token parser), rather than
/// travelling to the statements endpoint as an empty bearer.
fn snowflake_session_token(body: &serde_json::Value) -> Result<&str, ExportError> {
    body["data"]["token"]
        .as_str()
        .filter(|token| !token.trim().is_empty())
        .ok_or_else(|| ExportError::Internal("Snowflake auth failed — no token returned".into()))
}

/// Bindings for one INSERT batch: 1-based string keys in request order,
/// five per row in [`SNOWFLAKE_COLUMNS`] order. Each value is a RAW
/// (unescaped) string — the driver applies the escaping (COR-35).
fn snowflake_bindings(chunk: &[serde_json::Value]) -> serde_json::Map<String, serde_json::Value> {
    let mut bindings = serde_json::Map::new();
    let mut bind_index = 0usize;
    for row in chunk {
        let exported_at = row
            .get("exported_at")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let tenant_id = row.get("tenant_id").and_then(|v| v.as_str()).unwrap_or("");
        let store_name = row.get("store_name").and_then(|v| v.as_str()).unwrap_or("");
        let report_type = row
            .get("report_type")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let report_data = serde_json::to_string(row).unwrap_or_default();
        for value in [
            exported_at,
            tenant_id,
            store_name,
            report_type,
            &report_data,
        ] {
            bind_index += 1;
            bindings.insert(
                bind_index.to_string(),
                serde_json::json!({ "type": "TEXT", "value": value }),
            );
        }
    }
    bindings
}

/// The Snowflake statements-API request body for one INSERT batch.
fn snowflake_statement_body(
    sql: &str,
    bindings: serde_json::Map<String, serde_json::Value>,
    config: &SnowflakeConfig,
) -> serde_json::Value {
    serde_json::json!({
        "statement": sql,
        "bindings": bindings,
        "timeout": SNOWFLAKE_STATEMENT_TIMEOUT_SECS,
        "database": config.database,
        "schema": config.schema,
        "warehouse": config.warehouse,
    })
}

/// Classify a Snowflake INSERT batch that did not complete as an
/// export result. `rows_exported` is the confirmed prefix from
/// earlier batches; a 202 batch is still executing, so its outcome
/// is unknown and a blind retry could duplicate it if it lands.
fn snowflake_insert_failure(
    status: &str,
    body: &serde_json::Value,
    rows_exported: u64,
) -> CloudExportResult {
    let detail = body
        .get("message")
        .and_then(|m| m.as_str())
        .unwrap_or("unknown error");
    let message = if status.starts_with("202") {
        format!(
            "Snowflake INSERT still executing ({status}): {detail}; outcome unknown after {rows_exported} confirmed rows \u{2014} check the statement before retrying"
        )
    } else if rows_exported > 0 {
        format!(
            "Snowflake INSERT returned {status}: {detail}; {rows_exported} rows from earlier batches were already exported"
        )
    } else {
        format!("Snowflake INSERT returned {status}: {detail}")
    };
    CloudExportResult {
        success: false,
        rows_exported,
        message,
    }
}

/// Build the signed JWT assertion exchanged for a GCP access token.
///
/// Pure given `now`: missing key fields and an unparseable private key
/// refuse here, before any network use.
fn build_gcp_jwt_assertion(key: &serde_json::Value, now: u64) -> Result<String, String> {
    let client_email = key["client_email"]
        .as_str()
        .filter(|email| !email.trim().is_empty())
        .ok_or("missing client_email in service-account key")?;
    let private_key = key["private_key"]
        .as_str()
        .ok_or("missing private_key in service-account key")?;

    // kid is optional; "kid": null is not a kid. Only a usable
    // private_key_id is carried, anything else is omitted.
    let mut header = serde_json::json!({
        "alg": "RS256",
        "typ": "JWT",
    });
    if let Some(kid) = key["private_key_id"]
        .as_str()
        .filter(|kid| !kid.trim().is_empty())
    {
        header["kid"] = serde_json::Value::String(kid.to_string());
    }

    let claims = serde_json::json!({
        "iss": client_email,
        "scope": "https://www.googleapis.com/auth/bigquery.insertdata",
        "aud": GCP_TOKEN_URL,
        "exp": now + 3600,
        "iat": now,
    });

    use base64::Engine;
    let b64_engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header_b64 = b64_engine.encode(
        serde_json::to_string(&header)
            .unwrap_or_default()
            .as_bytes(),
    );
    let claims_b64 = b64_engine.encode(
        serde_json::to_string(&claims)
            .unwrap_or_default()
            .as_bytes(),
    );

    let message = format!("{header_b64}.{claims_b64}");

    // Sign the JWT with the RSA private key.
    let signature = sign_rsa256(&message, private_key)?;
    let signature_b64 = b64_engine.encode(signature);

    Ok(format!("{message}.{signature_b64}"))
}

/// The access token from a GCP token-endpoint response body.
///
/// A blank token refuses here rather than travelling to BigQuery as an
/// empty bearer. The refusal names the OAuth `error` code when it is
/// code-shaped (short, no whitespace) for diagnosability, but never
/// echoes the response body: the error reaches operator logs and the
/// body's other fields are not ours to republish.
fn parse_gcp_access_token(body: &serde_json::Value) -> Result<String, String> {
    if let Some(token) = body["access_token"].as_str()
        && !token.trim().is_empty()
    {
        return Ok(token.to_string());
    }
    Err(match gcp_oauth_error_code(body) {
        Some(code) => format!("no access_token in response (error: {code})"),
        None => "no access_token in response".to_string(),
    })
}

/// The OAuth `error` code from a token-endpoint body, when it is
/// code-shaped (short, no whitespace). Anything else is not echoed:
/// the error reaches operator logs and the body's other fields are
/// not ours to republish.
fn gcp_oauth_error_code(body: &serde_json::Value) -> Option<&str> {
    body["error"].as_str().filter(|code| {
        !code.is_empty()
            && code.len() <= 64
            && code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    })
}

#[cfg(test)]
#[path = "cloud_destination_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cloud_destination_sql_tests.rs"]
mod sql_tests;

#[cfg(test)]
#[path = "cloud_export_sealing_tests.rs"]
mod sealing_tests;

#[cfg(test)]
#[path = "cloud_destination_coverage_tests.rs"]
mod coverage_tests;

/// Save the cloud export configuration to the settings table.
///
/// The two credential FIELDS -- the BigQuery service-account key and the
/// Snowflake password -- are sealed before the JSON is written (see
/// [`seal_cloud_export_credentials`]); identifiers stay legible.
pub fn save_cloud_export_config<S: SettingsStore>(
    store: &S,
    config: &CloudExportConfig,
) -> Result<(), S::Error> {
    let sealed = seal_cloud_export_credentials(config)?;
    let json = serde_json::to_string(&sealed).map_err(|e| {
        ExportError::Internal(format!("failed to serialize cloud export config: {e}"))
    })?;
    store.set_setting(CLOUD_EXPORT_SETTINGS_KEY, &json)
}

/// Load the cloud export configuration from the settings table.
/// Returns `None` if no config has been saved yet.
///
/// Unseals the credential fields sealed by [`save_cloud_export_config`];
/// a value saved before sealing was introduced is passed through as
/// legacy plaintext, so an upgraded install keeps working and is
/// re-sealed on its next save.
pub fn get_cloud_export_config<S: SettingsStore>(
    store: &S,
) -> Result<Option<CloudExportConfig>, S::Error> {
    let Some(raw) = store.get_setting(CLOUD_EXPORT_SETTINGS_KEY)? else {
        return Ok(None);
    };
    let config: CloudExportConfig = serde_json::from_str(&raw).map_err(|e| {
        ExportError::Internal(format!("failed to deserialize cloud export config: {e}"))
    })?;
    Ok(Some(unseal_cloud_export_credentials(config)?))
}
