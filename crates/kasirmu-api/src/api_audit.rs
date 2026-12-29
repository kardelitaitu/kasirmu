//! API write-audit hook (desktop local API; the cloud surface keeps its
//! own logging).
//!
//! A thin axum middleware ([`audit_middleware`](crate::api_audit::audit_middleware))
//! observes every mutating request on the `/api/v1/*` surface AFTER
//! authentication (it is layered inside the auth middleware, so the validated
//! [`ApiTokenClaims`](crate::auth::ApiTokenClaims) are already in request
//! extensions) and hands a lossless
//! [`ApiWriteEvent`](crate::api_audit::ApiWriteEvent) to an embedder-provided
//! [`AuditSink`](crate::api_audit::AuditSink).
//!
//! The crate deliberately knows nothing about WHERE events go: the
//! desktop app implements the sink against the served store's
//! `audit_log` table (so API writes appear in the merchant's audit
//! review UI), and tests use an in-memory collector. Sinks must be
//! fire-and-forget — `record` is called on the request path and must
//! not block (spawn the write).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;

use crate::api_key_auth::ApiKeyMarker;
use crate::auth::ApiTokenClaims;

/// One observed mutating API request.
#[derive(Debug, Clone)]
pub struct ApiWriteEvent {
    /// HTTP method as string (POST/PUT/PATCH/DELETE).
    pub method: String,
    /// Request path (e.g. `/api/v1/products/COFFEE/stock`).
    pub path: String,
    /// Response status code.
    pub status: u16,
    /// Token label (`sub` claim) when the request was authenticated.
    pub token_label: Option<String>,
    /// Registered terminal id for device-minted tokens, if any.
    pub terminal_id: Option<String>,
    /// Named API key id (ADR-87 D5) when the write was authenticated
    /// by an API key, so the audit row names the key itself and not
    /// only its display label. `None` for JWT writes. Populated from
    /// the [`ApiKeyMarker`](crate::api_key_auth::ApiKeyMarker)
    /// extension the combined auth door inserts (sub-slice 4B).
    pub key_id: Option<String>,
    /// The id of the row the write CREATED, when the response carried one.
    ///
    /// AUDIT-CREATED-TARGET-01: a creation names its row in the RESPONSE, not the
    /// path, so the sink's path-derived `target_id` was `None` for
    /// `POST /api/v1/sales` and a fabricated sale could not be traced to the sale
    /// it created.
    pub resource_id: Option<String>,
}

/// Embedder-provided destination for [`ApiWriteEvent`]s.
///
/// `record` runs on the request path: implementations must return
/// immediately (spawn the actual write) and never panic.
pub trait AuditSink: Send + Sync + 'static {
    /// Record a write event. Implementations must return immediately
    /// (spawn the actual write) and never panic.
    fn record(&self, event: &ApiWriteEvent);
}

/// True when `method` is a mutating verb we audit.
fn is_write(method: &Method) -> bool {
    matches!(
        method,
        &Method::POST | &Method::PUT | &Method::PATCH | &Method::DELETE
    )
}

/// Middleware recording every `/api/v1/*` write into the sink.
///
/// Layer this INSIDE the auth middleware so validated claims are in
/// extensions; when auth rejects (401) the request never reaches here,
/// which is intended — failed auth attempts are not merchant-relevant
/// write events (and unauthenticated noise must not fill the audit).
pub async fn audit_middleware(
    State(sink): State<Arc<dyn AuditSink>>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let claims = req.extensions().get::<ApiTokenClaims>().cloned();
    let key_id = req
        .extensions()
        .get::<ApiKeyMarker>()
        .map(|marker| marker.key_id.clone());
    let watch = is_write(&method) && path.starts_with("/api/v1/");

    let response = next.run(req).await;

    if watch {
        let status = response.status().as_u16();
        let (response, resource_id) = if method == Method::POST && (200..300).contains(&status) {
            with_created_id(response).await
        } else {
            (response, None)
        };
        sink.record(&ApiWriteEvent {
            method: method.as_str().to_string(),
            path,
            status,
            token_label: claims.as_ref().map(|c| c.sub.clone()),
            terminal_id: claims.as_ref().and_then(|c| c.terminal_id.clone()),
            key_id,
            resource_id,
        });
        return response;
    }
    response
}

/// Upper bound on the response body the audit reads. A creation envelope is a
/// single row; anything larger is not a row and is not worth buffering.
const AUDIT_BODY_LIMIT: usize = 64 * 1024;

/// Read a 2xx creation's `id` out of its JSON body, handing the body back intact.
///
/// AUDIT-CREATED-TARGET-01: only a `POST` that succeeded can have created a row,
/// and only a JSON body can name it, so both are checked before the body is
/// buffered at all — a large or non-JSON response is passed through untouched
/// rather than dropped by a failed `to_bytes`.
async fn with_created_id(response: Response) -> (Response, Option<String>) {
    let content_type = response
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let small_enough = response
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .is_none_or(|n| n <= AUDIT_BODY_LIMIT);
    if !content_type.contains("json") || !small_enough {
        return (response, None);
    }
    let (parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, AUDIT_BODY_LIMIT).await else {
        return (Response::from_parts(parts, axum::body::Body::empty()), None);
    };
    let id = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string));
    let response = Response::from_parts(parts, axum::body::Body::from(bytes));
    (response, id)
}

#[cfg(test)]
#[path = "api_audit_tests.rs"]
mod tests;
