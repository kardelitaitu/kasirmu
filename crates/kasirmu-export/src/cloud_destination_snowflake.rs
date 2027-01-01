//! Snowflake statement shaping: session login body/token, INSERT
//! batch planning, bind variables, the statements-API request body,
//! and failure classification.
//!
//! Split out of `cloud_destination.rs` when byte-bounding the
//! statement batches pushed that file toward the per-file
//! production line budget, the same extraction
//! `cloud_destination_bigquery.rs` made earlier.

use super::{CloudExportResult, ExportError, SnowflakeConfig};

/// Columns the Snowflake exporter writes, in bind order.
pub(super) const SNOWFLAKE_COLUMNS: [&str; 5] = [
    "exported_at",
    "tenant_id",
    "store_name",
    "report_type",
    "report_data",
];

/// Seconds the Snowflake statements API is told a batch may take.
pub(super) const SNOWFLAKE_STATEMENT_TIMEOUT_SECS: u64 = 60;

/// Snowflake login and statement URLs for an account base URL. A
/// trailing slash on the configured URL must not produce `//session`.
pub(super) fn snowflake_urls(account_url: &str) -> (String, String) {
    let base = account_url.trim_end_matches('/');
    (
        format!("{base}/session/v1/login-request"),
        format!("{base}/api/v2/statements"),
    )
}

/// The Snowflake session login request body.
pub(super) fn snowflake_login_body(config: &SnowflakeConfig) -> serde_json::Value {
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
pub(super) fn snowflake_session_token(body: &serde_json::Value) -> Result<&str, ExportError> {
    body["data"]["token"]
        .as_str()
        .filter(|token| !token.trim().is_empty())
        .ok_or_else(|| ExportError::Internal("Snowflake auth failed — no token returned".into()))
}

/// The five bind values for one row, in [`SNOWFLAKE_COLUMNS`] order:
/// the four stamp fields borrowed from the row, plus the whole row
/// serialized as the `report_data` JSON text. Shared by
/// [`snowflake_bindings`] and the chunk planner, so the planner's
/// byte estimate is over exactly the values that travel.
fn snowflake_row_values(row: &serde_json::Value) -> ([&str; 4], String) {
    let field = |name: &str, fallback: &'static str| {
        row.get(name).and_then(|v| v.as_str()).unwrap_or(fallback)
    };
    (
        [
            field("exported_at", ""),
            field("tenant_id", ""),
            field("store_name", ""),
            field("report_type", "unknown"),
        ],
        serde_json::to_string(row).unwrap_or_default(),
    )
}

/// Bindings for one INSERT batch: 1-based string keys in request order,
/// five per row in [`SNOWFLAKE_COLUMNS`] order. Each value is a RAW
/// (unescaped) string -- the driver applies the escaping (COR-35).
pub(super) fn snowflake_bindings(
    chunk: &[serde_json::Value],
) -> serde_json::Map<String, serde_json::Value> {
    let mut bindings = serde_json::Map::new();
    let mut bind_index = 0usize;
    for row in chunk {
        let (fields, report_data) = snowflake_row_values(row);
        for value in fields.into_iter().chain([report_data.as_str()]) {
            bind_index += 1;
            bindings.insert(
                bind_index.to_string(),
                serde_json::json!({ "type": "TEXT", "value": value }),
            );
        }
    }
    bindings
}

/// Rows per INSERT statement.
const SNOWFLAKE_INSERT_MAX_ROWS: usize = 50;

/// Estimated statement-body bytes per INSERT. Row count alone does
/// not bound a statement: every row's whole JSON travels again as
/// its `report_data` binding, so a 50-row batch of large report
/// rows builds a body no bounded request path should carry, and
/// the batch then fails whole on every retry. The budget mirrors
/// the BigQuery twin's per-request byte bound.
const SNOWFLAKE_STATEMENT_MAX_BODY_BYTES: usize = 9_000_000;

/// Plan the INSERT batches for `rows` as ranges into it, bounded by
/// both [`SNOWFLAKE_INSERT_MAX_ROWS`] and
/// [`SNOWFLAKE_STATEMENT_MAX_BODY_BYTES`]. A single row over the
/// byte budget still travels alone -- the warehouse classifies it
/// -- rather than being dropped or blocking every later row.
pub(super) fn snowflake_chunks(rows: &[serde_json::Value]) -> Vec<std::ops::Range<usize>> {
    // Per-row estimate: the JSON-escaped length of each bind value
    // (the report_data text is escaped again inside the body, so
    // its raw length understates it) plus generous per-binding
    // syntax overhead, which also covers the row's SQL placeholder.
    let row_bytes = |row: &serde_json::Value| {
        let (fields, report_data) = snowflake_row_values(row);
        fields
            .into_iter()
            .chain([report_data.as_str()])
            .fold(0usize, |total, value| {
                total
                    .saturating_add(json_escaped_len(value))
                    .saturating_add(64)
            })
    };
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut chunk_bytes = 0usize;
    for (index, row) in rows.iter().enumerate() {
        let bytes = row_bytes(row);
        let full = index - start >= SNOWFLAKE_INSERT_MAX_ROWS
            || (index > start
                && chunk_bytes.saturating_add(bytes) > SNOWFLAKE_STATEMENT_MAX_BODY_BYTES);
        if full {
            chunks.push(start..index);
            start = index;
            chunk_bytes = 0;
        }
        chunk_bytes = chunk_bytes.saturating_add(bytes);
    }
    if start < rows.len() {
        chunks.push(start..rows.len());
    }
    chunks
}

/// Length of `value` as a JSON string literal in the request body,
/// quotes included: `"` and `\` double, the short escapes take
/// two bytes, other control characters take six (`\u00XX`).
fn json_escaped_len(value: &str) -> usize {
    value.chars().fold(2usize, |total, c| {
        total.saturating_add(match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        })
    })
}

/// The Snowflake statements-API request body for one INSERT batch.
pub(super) fn snowflake_statement_body(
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
pub(super) fn snowflake_insert_failure(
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
