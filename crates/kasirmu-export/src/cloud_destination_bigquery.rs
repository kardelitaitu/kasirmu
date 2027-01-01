//! BigQuery `insertAll` request shaping: chunk planning, the request
//! payload, and the deterministic per-row `insertId`.
//!
//! Split out of `cloud_destination.rs` when chunking the export
//! pushed that file over the per-file production line budget, the
//! same extraction `cloud_destination_selection.rs` made earlier.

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
pub(super) fn bigquery_insert_payload(
    rows: &[serde_json::Value],
    first_index: usize,
) -> serde_json::Value {
    serde_json::json!({
        "kind": "bigquery#tableDataInsertAllRequest",
        "rows": rows.iter().enumerate().map(|(offset, row)| {
            serde_json::json!({
                "insertId": bigquery_insert_id(first_index + offset, row),
                "json": row,
            })
        }).collect::<Vec<_>>(),
    })
}

/// Rows per `insertAll` request: Google's recommended chunk size for
/// streaming inserts.
const BIGQUERY_INSERT_MAX_ROWS: usize = 500;

/// Estimated payload bytes per `insertAll` request. BigQuery rejects
/// insertAll payloads over 10 MB, so chunks are planned against a
/// budget below that with room for the request envelope the estimate
/// only approximates.
const BIGQUERY_INSERT_MAX_PAYLOAD_BYTES: usize = 9_000_000;

/// Plan the `insertAll` chunks for `rows` as ranges into it, bounded
/// by both [`BIGQUERY_INSERT_MAX_ROWS`] and
/// [`BIGQUERY_INSERT_MAX_PAYLOAD_BYTES`]: row count alone does not
/// bound a request, since a few large rows can exceed the payload
/// limit together while each fits alone. A single row over the byte
/// budget still travels alone -- BigQuery classifies it -- rather
/// than being dropped or blocking every later row. Ranges (not
/// slices) so each chunk keeps its global first index for
/// [`bigquery_insert_id`].
pub(super) fn bigquery_chunks(rows: &[serde_json::Value]) -> Vec<std::ops::Range<usize>> {
    // Per-row estimate: the serialized row plus its insertId (64 hex
    // chars) and JSON syntax around both.
    let row_bytes = |row: &serde_json::Value| {
        serde_json::to_string(row)
            .map(|serialized| serialized.len().saturating_add(128))
            .unwrap_or(usize::MAX)
    };
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut chunk_bytes = 0usize;
    for (index, row) in rows.iter().enumerate() {
        let bytes = row_bytes(row);
        let full = index - start >= BIGQUERY_INSERT_MAX_ROWS
            || (index > start
                && chunk_bytes.saturating_add(bytes) > BIGQUERY_INSERT_MAX_PAYLOAD_BYTES);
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

/// Suffix naming the confirmed prefix of a failed chunked export, so
/// the operator does not retry the whole bundle into duplicates.
/// Empty when nothing was confirmed yet, keeping the single-chunk
/// messages byte-identical.
pub(super) fn earlier_batches_note(exported: u64) -> String {
    if exported == 0 {
        String::default()
    } else {
        format!("; {exported} rows from earlier batches were already exported")
    }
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
