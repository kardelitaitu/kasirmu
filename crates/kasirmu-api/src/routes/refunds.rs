//! Refund list endpoint (ADR-87 D1).
//!
//! `GET /api/v1/refunds` — the refunds half of the integration read
//! surface. Refunds live in their own table and do not bump the
//! sale's `updated_at`, so a sales-only feed understates them; this
//! list is how an accounting integration sees them.
//!
//! Schema facts that shape the contract: `refunds` has no
//! `updated_at` and no status column, and no writer mutates a refund
//! after insert — so the feed orders and pages on
//! `(created_at, id)`, the only timestamp a cursor can freeze, and
//! there is no status filter (naming one is a 400, not a silent
//! no-op). `refund_lines` carries no `tenant_id` in either engine,
//! so line reads join the header and predicate on its tenant.
//! Gated by `sales:view`, PII-flagged like the sales list: reason
//! and note are free text a cashier typed about a customer.

use axum::{
    Extension, Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::AppState;
use crate::auth::ApiTokenClaims;
use crate::routes::integration_list::{list_refunds_sqlite, parse_list_query};

/// List refunds, keyset-paged on `(created_at, id)`.
///
/// Query: `since`/`until` RFC3339 on `created_at` as `[since,
/// until)`, `limit` (default 100, clamped `1..=500`), and `after`,
/// the opaque cursor a previous response returned as `next_after`.
/// Malformed values answer 400, as does a repeated known parameter
/// (never narrowed to one of its values). The contract is at-least-once:
/// overlap the watermark on each poll and upsert by `id`.
pub async fn list_refunds(
    State(state): State<AppState>,
    Extension(claims): Extension<ApiTokenClaims>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Response {
    let params = match crate::routes::validate::unique_query_params(
        pairs,
        &["since", "until", "status", "limit", "after"],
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
    let query = match parse_list_query(&params, false) {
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
        return match crate::pg::list_refunds_pg(pool, tenant_id, &query).await {
            Ok(page) => Json(page).into_response(),
            Err(e) => e.into_response(),
        };
    }
    let db = state.db.lock().await;
    match list_refunds_sqlite(&db, tenant_id, &query) {
        Ok(page) => Json(page).into_response(),
        Err(e) => {
            tracing::error!("refunds list failed: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "internal error"})),
            )
                .into_response()
        }
    }
}
