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

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;

use crate::api_key_auth::ApiKeyMarker;
use crate::auth::ApiTokenClaims;
use crate::mount::MountSurface;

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
    /// Socket peer IP (ADR-88 D7), from the door's
    /// `ConnectInfo<SocketAddr>` extension — never a forwarding
    /// header, which a LAN peer could spoof to rotate its identity
    /// in the trail. `None` when the mount served the request
    /// without peer info (in-process tests, non-door embeds): the
    /// absence is recorded honestly, never invented.
    pub peer_ip: Option<String>,
    /// Mount surface the write arrived over (`loopback` / `lan` /
    /// `cloud`, ADR-88 D7), so "which key, from where, over which
    /// surface" is answerable after the fact. Loopback rows carry
    /// it too — the surface is a fact about every write, not only
    /// LAN ones.
    pub surface: Option<String>,
}

/// One LAN security event for the audit trail (ADR-88 D7):
/// lifecycle transitions (`lan_enabled`, `lan_start_failed`) and
/// aggregated authentication-failure bursts (`auth_failure`,
/// `auth_failure_summary`).
///
/// Failure events aggregate — the first failure in a window is
/// recorded immediately and the remainder folds into a summary
/// carrying `count` and the window's first/last timestamps —
/// because an unthrottled per-attempt audit write is itself a
/// log-flooding vector, while the count honours the rule that
/// security events are never silently dropped.
#[derive(Debug, Clone)]
pub struct LanSecurityEvent {
    /// Event kind, e.g. `lan_enabled`, `lan_start_failed`,
    /// `auth_failure`, `auth_failure_summary`.
    pub kind: String,
    /// Socket peer the event is about, when it has one (auth
    /// failures); lifecycle events have no peer.
    pub peer_ip: Option<String>,
    /// Mount surface the event belongs to (`lan` for every event
    /// this type currently carries).
    pub surface: String,
    /// How many occurrences this row stands for: 1 for a lifecycle
    /// transition or a window's first failure, the folded remainder
    /// for a summary.
    pub count: u64,
    /// Unix seconds of the first occurrence in the window.
    pub first_at: i64,
    /// Unix seconds of the last occurrence in the window.
    pub last_at: i64,
    /// Short human detail (the bound `bind:port`, a capped refusal
    /// reason). Never secret material.
    pub detail: Option<String>,
}

/// Embedder-provided destination for [`ApiWriteEvent`]s.
///
/// `record` runs on the request path: implementations must return
/// immediately (spawn the actual write) and never panic.
pub trait AuditSink: Send + Sync + 'static {
    /// Record a write event. Implementations must return immediately
    /// (spawn the actual write) and never panic.
    fn record(&self, event: &ApiWriteEvent);

    /// Record a LAN security event (ADR-88 D7). Same contract as
    /// [`AuditSink::record`]: return immediately, never panic.
    /// The default drops the event, for sinks with no security
    /// trail of their own (test collectors, cloud logging); the
    /// desktop store sink overrides it into `audit_log`.
    fn record_security(&self, event: &LanSecurityEvent) {
        let _ = event;
    }
}

/// The audit spelling of a mount surface. Local to this module:
/// `mount.rs` deliberately carries behaviour, not display names,
/// and these strings are an audit-trail format, not a UI label.
fn surface_name(surface: MountSurface) -> &'static str {
    match surface {
        MountSurface::Loopback => "loopback",
        MountSurface::Lan => "lan",
        MountSurface::Cloud => "cloud",
    }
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
    State((sink, surface)): State<(Arc<dyn AuditSink>, MountSurface)>,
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
    // ADR-88 D7: the socket peer the door accepted, and nothing
    // else — forwarding headers are caller-written and would let a
    // LAN peer choose the address the trail remembers it by.
    let peer_ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|peer| peer.0.ip().to_string());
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
            peer_ip,
            surface: Some(surface_name(surface).to_string()),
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
///
/// The size gate judges the body's own exact size hint, not the
/// `Content-Length` header: axum sets no such header for `Json`
/// (hyper frames it later from the hint), so a header-only gate read
/// every large creation as "size unknown, buffer it", hit
/// [`AUDIT_BODY_LIMIT`] mid-consume, and handed the client an empty
/// 2xx body for a write that had already committed. A body whose
/// exact size is unknown (streaming/chunked) is likewise never
/// consumed to look for an id — the audit hook must not mutate the
/// response it observes, and a consumed body cannot be handed back.
/// Only the id capture is skipped; the event is still recorded.
async fn with_created_id(response: Response) -> (Response, Option<String>) {
    use axum::body::HttpBody as _;

    let content_type = response
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let exact_len = response.body().size_hint().exact();
    let bufferable = matches!(exact_len, Some(n) if n <= AUDIT_BODY_LIMIT as u64);
    if !content_type.contains("json") || !bufferable {
        return (response, None);
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, AUDIT_BODY_LIMIT).await else {
        // A known-size body that errors or outgrows its hint while
        // being read cannot be handed back — the bytes are consumed.
        // Answer with a clean empty body rather than the original
        // framing headers: a stale `Content-Length` over an empty
        // body hangs or misframes the client on top of the loss.
        parts.headers.remove(axum::http::header::CONTENT_LENGTH);
        return (Response::from_parts(parts, axum::body::Body::empty()), None);
    };
    let id = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string));
    // The body is being reconstructed from the buffered bytes; a
    // declared length that disagreed with them would misframe the
    // response hyper writes, so a present header is corrected to
    // the length actually handed back.
    if parts
        .headers
        .contains_key(axum::http::header::CONTENT_LENGTH)
        && let Ok(len) = axum::http::HeaderValue::from_str(&bytes.len().to_string())
    {
        parts
            .headers
            .insert(axum::http::header::CONTENT_LENGTH, len);
    }
    let response = Response::from_parts(parts, axum::body::Body::from(bytes));
    (response, id)
}

#[cfg(test)]
#[path = "api_audit_tests.rs"]
mod tests;
