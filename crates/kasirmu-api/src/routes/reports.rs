//! Daily summary endpoint (ADR-87 D3) — the first `SCOPE_LOCAL`
//! operation.
//!
//! `GET /api/v1/reports/daily?from=YYYY-MM-DD&to=YYYY-MM-DD` serves
//! store-local daily revenue plus the payment-method breakdown for
//! the range, gated by `reports:view` (non-PII; the `dashboard` and
//! `audit` presets carry it).
//!
//! **Why local-only.** The queries reused here —
//! `Store::daily_revenue` and `Store::payment_method_breakdown`
//! (kasirmu-core `db/reports`) — are SQLite-dialect and carry NO
//! tenant predicate. That is safe only under the local mount's
//! invariant: the single-tenant surface serves exactly one store
//! database, so an unscoped aggregate can only ever sum that store.
//! On a multi-tenant mount the same query would leak across
//! tenants, so the route is registered only when the mount declares
//! itself single-tenant (`MountSurface::Loopback`/`Lan`, decided at router
//! construction in `lib.rs` — no request input can reach that
//! decision) and is absent from the cloud router and cloud spec
//! entirely: a cloud request answers 404 like any unknown path,
//! never a 503 Postgres arm. A cloud reporting surface, if ever
//! wanted, is a separate decision with tenant-scoped queries
//! (ADR-87 D3).
//!
//! Contract decisions, pinned by `reports_tests`:
//!
//! - **Both bounds required**, store-local calendar dates. Missing,
//!   empty, malformed, non-calendar (`2026-02-30`), or inverted
//!   (`from > to`) ranges answer 400 — a silently defaulted window
//!   is a wrong reconciliation. The range is capped at 366 days
//!   inclusive (a leap year); over-cap answers 400 rather than
//!   clamping, for the same reason.
//! - **`days` carries activity days only**: one row per
//!   (store-local day, currency) with completed sales and/or
//!   refunds, date ascending. A refund-only day appears with
//!   `total_minor: 0`, `sale_count: 0`, and negative
//!   `net_revenue_minor` (refunds attribute to the refund's own
//!   day); a day with neither has no row — absence means zero, and
//!   integrators zero-fill their own calendar.
//! - **`payment_methods`** is the whole-range tender split per
//!   currency; split-tender sales decompose per rail from their
//!   payment legs, so `split` appears only for a marker sale whose
//!   legs are missing, and the rows sum to completed revenue.
//! - **`utc_offset`** is the fixed offset actually applied to
//!   bucketing (`±HH:MM`), resolved from the primary location's
//!   timezone by the same `Store::tz_modifier` the queries use —
//!   reported honestly rather than naming a zone the bucketing did
//!   not apply (an unresolvable stored zone buckets in UTC and
//!   reports `+00:00`).

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use kasirmu_core::db::reports::{DailyRevenueRow, PaymentMethodRow};
use kasirmu_core::{CoreError, Store};
use serde::Serialize;

use crate::AppState;

/// Maximum inclusive range length: one leap year.
pub const MAX_DAILY_RANGE_DAYS: i64 = 366;

/// A parsed, validated daily-summary range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyQuery {
    /// Inclusive store-local start date, `YYYY-MM-DD`.
    pub from: String,
    /// Inclusive store-local end date, `YYYY-MM-DD`.
    pub to: String,
}

/// `GET /api/v1/reports/daily` response envelope.
#[derive(Debug, Clone, Serialize)]
pub struct DailySummaryResponse {
    /// Inclusive store-local start date echoed from the query.
    pub from: String,
    /// Inclusive store-local end date echoed from the query.
    pub to: String,
    /// Fixed UTC offset applied to store-local bucketing, `±HH:MM`.
    pub utc_offset: String,
    /// Activity days only, one row per (day, currency), ascending.
    pub days: Vec<DailyRevenueRow>,
    /// Whole-range tender split per currency, split sales
    /// decomposed per rail.
    pub payment_methods: Vec<PaymentMethodRow>,
}

/// Strict `YYYY-MM-DD` shape plus real-calendar check, returning the
/// date for range arithmetic. The shape half mirrors core's
/// `check_date_bound` (crate-private there; the `Store` queries
/// re-run it, so the two cannot disagree on shape), and the
/// calendar half is stricter than core's month/day range check:
/// `2026-02-30` is a client error here, not a string that silently
/// bounds nothing.
fn parse_date_bound(field: &str, value: &str) -> Result<chrono::NaiveDate, String> {
    let b = value.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit());
    if !shape_ok {
        return Err(format!("{field} must be YYYY-MM-DD, got {value:?}"));
    }
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| format!("{field} is not a calendar date: {value:?}"))
}

/// Parse the query string of `GET /api/v1/reports/daily`.
///
/// `from` and `to` are both required store-local dates; the range
/// must not be inverted and must span at most
/// [`MAX_DAILY_RANGE_DAYS`] days inclusive. Unknown parameters are
/// ignored, as elsewhere on this surface. Errors are client errors:
/// the handler maps them to 400.
pub(crate) fn parse_daily_query(params: &HashMap<String, String>) -> Result<DailyQuery, String> {
    let from_raw = params
        .get("from")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "from is required (YYYY-MM-DD, store-local)".to_string())?;
    let to_raw = params
        .get("to")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "to is required (YYYY-MM-DD, store-local)".to_string())?;
    let from = parse_date_bound("from", from_raw)?;
    let to = parse_date_bound("to", to_raw)?;
    if from > to {
        return Err(format!("from {from_raw} is after to {to_raw}"));
    }
    let span_days = (to - from).num_days() + 1;
    if span_days > MAX_DAILY_RANGE_DAYS {
        return Err(format!(
            "range spans {span_days} days; the cap is {MAX_DAILY_RANGE_DAYS} days inclusive"
        ));
    }
    Ok(DailyQuery {
        from: from_raw.clone(),
        to: to_raw.clone(),
    })
}

/// Daily summary over a capped store-local date range (ADR-87 D3).
///
/// Registered only on the single-tenant mount (see module docs):
/// the report queries carry no tenant predicate, which is safe
/// only because that mount serves one store database. Gated by
/// `reports:view` in the read-tier map.
pub async fn daily_summary(
    State(state): State<AppState>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Response {
    let params = match crate::routes::validate::unique_query_params(pairs, &["from", "to"]) {
        Ok(params) => params,
        Err(message) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": message })),
            )
                .into_response();
        }
    };
    let query = match parse_daily_query(&params) {
        Ok(q) => q,
        Err(message) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": message })),
            )
                .into_response();
        }
    };
    let db = state.db.lock().await;
    let store = Store::new(&db);
    // Resolve the offset through the same seam the queries bucket
    // with, so the reported offset is the applied offset.
    let utc_offset = store.tz_modifier();
    let summary = store
        .daily_revenue(&query.from, &query.to)
        .and_then(|days| {
            store
                .payment_method_breakdown(&query.from, &query.to)
                .map(|payment_methods| DailySummaryResponse {
                    from: query.from.clone(),
                    to: query.to.clone(),
                    utc_offset,
                    days,
                    payment_methods,
                })
        });
    match summary {
        Ok(body) => Json(body).into_response(),
        // Unreachable after parse_daily_query (same bounds, stricter
        // calendar check), but a core validation refusal is still a
        // client error, never a 500.
        Err(CoreError::Validation { message, .. }) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": message })),
        )
            .into_response(),
        Err(e) => {
            tracing::error!("daily summary failed: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "internal error"})),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod tests;
