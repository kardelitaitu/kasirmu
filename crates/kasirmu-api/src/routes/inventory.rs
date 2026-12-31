//! Stock snapshot endpoint (ADR-87 D2).
//!
//! `GET /api/v1/inventory/stock` — the per-location stock breakdown
//! behind the aggregate `products:read` already leaks, gated by
//! `inventory:view` (non-PII; the `dashboard` preset carries it).
//!
//! Contract decisions, pinned by `inventory_tests`:
//!
//! - **Snapshot means every product** of the caller's tenant —
//!   untracked products included (`stock_qty: null`, empty
//!   `locations`), inactive products included (the product list
//!   does not filter them either) — keyset-paged by plain `sku`
//!   ascending. `next_after` is the last `sku` verbatim, not an
//!   opaque cursor: sku is already the public product key, and a
//!   plain keyset is stable under renames/inserts between pages.
//! - **`stock_qty` is the exact existing aggregate**, byte-for-byte
//!   the semantics of `products_crud` / `pg::products`:
//!   `COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE
//!   ss.item_id = p.id), i.qty)`. Location rows win over the legacy
//!   `inventory.qty`; the legacy row answers only when no location
//!   row exists (then `locations` is empty and `stock_qty`
//!   non-null); neither row means `null` (unknown, not zero). A
//!   location row at qty 0 is `stock_qty: 0`, never null.
//! - **Inactive locations count.** The existing SUM has no
//!   `is_active` filter, so stock sitting in a deactivated location
//!   is part of `stock_qty` today; the snapshot serves those rows
//!   flagged `is_active: false` rather than quietly changing the
//!   total an integrator reconciles against.
//! - **`location_id` narrows only `locations[]`.** `stock_qty`
//!   stays the total aggregate, so a filtered page still reconciles
//!   with the unfiltered one and with `GET /api/v1/products`; the
//!   per-location qty is in the breakdown. An unknown `location_id`
//!   yields empty breakdowns, not a 404 — the filter is a
//!   projection, and the aggregates remain truthful.
//! - **Tenant scoping rides the product.** `stock_summary` and
//!   `inventory_locations` carry no `tenant_id`; location rows are
//!   only ever read for products of the caller's tenant, on both
//!   arms, so a shared location table cannot leak another tenant's
//!   quantities.
//! - `as_of` is the server timestamp (RFC3339 UTC, millisecond
//!   precision like every other timestamp this API writes) at which
//!   the page was assembled — a snapshot label, not a watermark:
//!   pages of one walk may carry different `as_of` values.

use std::collections::HashMap;

use axum::{
    Extension, Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::AppState;
use crate::auth::ApiTokenClaims;
use crate::routes::integration_list::{DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT};

/// A parsed, validated stock-snapshot query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockQuery {
    /// Page size, clamped to `1..=MAX_LIST_LIMIT` like the D1 lists.
    pub limit: usize,
    /// Plain sku keyset: page strictly after this sku.
    pub after: Option<String>,
    /// Narrow `locations[]` to this location; aggregate unchanged.
    pub location_id: Option<String>,
}

/// Parse the query string of `GET /api/v1/inventory/stock`.
///
/// `limit` defaults/clamps exactly like the ADR-87 D1 lists
/// (default 100, `1..=500`, non-integer is a client error).
/// `after` is a plain sku, `location_id` a plain location id;
/// an empty value for either is a client bug and is refused
/// rather than silently treated as absent (a silently unfiltered
/// breakdown is a wrong reconciliation). Unknown parameters are
/// ignored, as elsewhere on this surface.
///
/// Errors are client errors: the handler maps them to 400.
pub(crate) fn parse_stock_query(params: &HashMap<String, String>) -> Result<StockQuery, String> {
    let limit = match params.get("limit") {
        None => DEFAULT_LIST_LIMIT,
        Some(raw) => {
            let parsed: i64 = raw
                .parse()
                .map_err(|_| format!("limit {raw:?} is not an integer"))?;
            parsed.clamp(1, MAX_LIST_LIMIT as i64) as usize
        }
    };
    let after = match params.get("after") {
        None => None,
        Some(raw) if raw.is_empty() => return Err("after must not be empty".to_string()),
        Some(raw) => Some(raw.clone()),
    };
    let location_id = match params.get("location_id") {
        None => None,
        Some(raw) if raw.is_empty() => return Err("location_id must not be empty".to_string()),
        Some(raw) => Some(raw.clone()),
    };
    Ok(StockQuery {
        limit,
        after,
        location_id,
    })
}

/// One location's stock for one product: a `stock_summary` row
/// joined to its `inventory_locations` identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StockLocationEntry {
    /// Inventory location id.
    pub location_id: String,
    /// Location display name.
    pub location_name: String,
    /// Location type (`store`, `warehouse`, `transit`, `damaged`,
    /// `virtual` — the stored value, verbatim).
    pub location_type: String,
    /// Whether the location is active. Inactive locations are
    /// served and their qty counts in `stock_qty` (see module docs).
    pub is_active: bool,
    /// Quantity at this location.
    pub qty: i64,
    /// Last update of this location's stock row (RFC3339 UTC).
    pub updated_at: String,
}

/// One product in the stock snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StockSnapshotEntry {
    /// Product SKU; the paging key.
    pub sku: String,
    /// Product display name.
    pub name: String,
    /// Total stock: SUM across all locations (inactive included),
    /// legacy `inventory.qty` when no location row exists, `null`
    /// when the product is untracked. Unaffected by `location_id`.
    pub stock_qty: Option<i64>,
    /// Per-location breakdown, ordered by `location_id`. Empty for
    /// the legacy fallback and for untracked products.
    pub locations: Vec<StockLocationEntry>,
}

/// `GET /api/v1/inventory/stock` response envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StockSnapshotResponse {
    /// One page of products, `sku` ascending.
    pub stock: Vec<StockSnapshotEntry>,
    /// Whether another page follows.
    pub has_more: bool,
    /// Plain sku keyset for the next page (the last sku of this
    /// page); null on the last page.
    pub next_after: Option<String>,
    /// Server timestamp (RFC3339 UTC) when this page was assembled.
    pub as_of: String,
}

/// Trim a `limit + 1` fetch into the snapshot envelope: the extra
/// row only proves `has_more`, it is never served on this page.
/// Shared by both arms so the envelope cannot drift.
pub(crate) fn stock_envelope(
    mut rows: Vec<StockSnapshotEntry>,
    limit: usize,
) -> StockSnapshotResponse {
    let has_more = rows.len() > limit;
    rows.truncate(limit);
    let next_after = if has_more {
        rows.last().map(|r| r.sku.clone())
    } else {
        None
    };
    StockSnapshotResponse {
        stock: rows,
        has_more,
        next_after,
        as_of: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    }
}

/// One product row before its locations are attached. The id is
/// the join key for the breakdown query and never reaches the wire.
pub(crate) struct StockProductRow {
    /// Product id (join key only).
    pub id: String,
    /// Snapshot entry with `locations` still empty.
    pub entry: StockSnapshotEntry,
}

/// Attach location rows to a page of products, in `location_id`
/// order within each product. Shared by both arms: each arm reads
/// `(item_id, entry)` pairs its own way, the grouping is one place.
pub(crate) fn attach_locations(
    products: &mut [StockProductRow],
    rows: Vec<(String, StockLocationEntry)>,
) {
    let mut by_item: HashMap<String, Vec<StockLocationEntry>> = HashMap::new();
    for (item_id, location) in rows {
        by_item.entry(item_id).or_default().push(location);
    }
    for product in products.iter_mut() {
        if let Some(locations) = by_item.remove(&product.id) {
            product.entry.locations = locations;
        }
    }
}

// ── SQLite arm ──────────────────────────────────────────────────────

/// SQLite arm of the stock snapshot. The aggregate expression is
/// verbatim `products_crud`'s; the tenant predicate sits on the
/// product row and the breakdown joins through it, because
/// `stock_summary` has no tenant column of its own.
pub(crate) fn stock_snapshot_sqlite(
    db: &rusqlite::Connection,
    tenant_id: &str,
    query: &StockQuery,
) -> Result<StockSnapshotResponse, rusqlite::Error> {
    let fetch = query.limit as i64 + 1;
    let mut stmt = db.prepare(
        "SELECT p.id, p.sku, p.name, \
                COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = p.id), i.qty) AS stock_qty \
         FROM products p \
         LEFT JOIN inventory i ON i.product_id = p.id \
         WHERE p.tenant_id = ?1 AND (?2 IS NULL OR p.sku > ?2) \
         ORDER BY p.sku ASC LIMIT ?3",
    )?;
    let mut products: Vec<StockProductRow> = stmt
        .query_map(rusqlite::params![tenant_id, query.after, fetch], |row| {
            Ok(StockProductRow {
                id: row.get("id")?,
                entry: StockSnapshotEntry {
                    sku: row.get("sku")?,
                    name: row.get("name")?,
                    stock_qty: row.get("stock_qty")?,
                    locations: Vec::new(),
                },
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);

    // Breakdown for the served page only (never the limit+1 probe
    // row). The join through `products` re-asserts the tenant, so
    // the location read is scoped even though the ids came from a
    // tenant-scoped page. `inventory_locations` is joined (not
    // left-joined): the FK from `stock_summary.location_id`
    // guarantees the row, and a breakdown entry without a location
    // identity would be an invented fact.
    let page_len = products.len().min(query.limit);
    if page_len > 0 {
        let ids: Vec<&str> = products[..page_len].iter().map(|p| p.id.as_str()).collect();
        let placeholders = vec!["?"; ids.len()].join(", ");
        let sql = format!(
            "SELECT ss.item_id, ss.location_id, l.name AS location_name, \
                    l.type AS location_type, l.is_active, ss.qty, ss.updated_at \
             FROM stock_summary ss \
             JOIN products p ON p.id = ss.item_id \
             JOIN inventory_locations l ON l.id = ss.location_id \
             WHERE p.tenant_id = ? AND ss.item_id IN ({placeholders}) \
               AND (? IS NULL OR ss.location_id = ?) \
             ORDER BY ss.item_id ASC, ss.location_id ASC"
        );
        let mut stmt = db.prepare(&sql)?;
        let mut params: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(ids.len() + 3);
        params.push(&tenant_id);
        for id in &ids {
            params.push(id);
        }
        params.push(&query.location_id);
        params.push(&query.location_id);
        let rows: Vec<(String, StockLocationEntry)> = stmt
            .query_map(rusqlite::params_from_iter(params), |row| {
                // Exact boolean, like `pg_bool` on the twin arm: a
                // stored value outside {0, 1} is corrupt material,
                // refused rather than projected as active.
                let is_active = foundation::boolean::exact("is_active", row.get("is_active")?)
                    .map_err(|e| {
                        rusqlite::Error::ToSqlConversionFailure(
                            std::io::Error::new(std::io::ErrorKind::InvalidData, e).into(),
                        )
                    })?;
                Ok((
                    row.get::<_, String>("item_id")?,
                    StockLocationEntry {
                        location_id: row.get("location_id")?,
                        location_name: row.get("location_name")?,
                        location_type: row.get("location_type")?,
                        is_active,
                        qty: row.get("qty")?,
                        updated_at: row.get("updated_at")?,
                    },
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        attach_locations(&mut products[..page_len], rows);
    }

    Ok(stock_envelope(
        products.into_iter().map(|p| p.entry).collect(),
        query.limit,
    ))
}

// ── Handler ─────────────────────────────────────────────────────────

/// Stock snapshot, keyset-paged by `sku` (ADR-87 D2).
///
/// Query: `limit` (default 100, clamped `1..=500`), `after` (the
/// plain sku a previous response returned as `next_after`), and
/// `location_id` (narrows `locations[]` only; `stock_qty` stays
/// the total aggregate). Malformed values answer 400. Gated by
/// `inventory:view` in the read-tier map.
pub async fn stock_snapshot(
    State(state): State<AppState>,
    Extension(claims): Extension<ApiTokenClaims>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Response {
    let params = match crate::routes::validate::unique_query_params(
        pairs,
        &["limit", "after", "location_id"],
    ) {
        Ok(params) => params,
        Err(message) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": message })),
            )
                .into_response();
        }
    };
    let query = match parse_stock_query(&params) {
        Ok(q) => q,
        Err(message) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": message })),
            )
                .into_response();
        }
    };
    let tenant_id = claims.tenant_id.as_deref().unwrap_or("default");
    if let Some(pool) = &state.pg {
        return match crate::pg::stock_snapshot_pg(pool, tenant_id, &query).await {
            Ok(page) => Json(page).into_response(),
            Err(e) => e.into_response(),
        };
    }
    let db = state.db.lock().await;
    match stock_snapshot_sqlite(&db, tenant_id, &query) {
        Ok(page) => Json(page).into_response(),
        Err(e) => {
            tracing::error!("stock snapshot failed: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "internal error"})),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;
