//! Tests for `api_audit.rs` — the middleware's capture rules and the
//! router integration (auth short-circuit, GET silence, write capture).

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, put};
use tower::ServiceExt;

use super::{ApiWriteEvent, AuditSink};
use crate::api_audit::audit_middleware;

#[derive(Default)]
struct Collector(Arc<Mutex<Vec<ApiWriteEvent>>>);

impl Collector {
    fn take(&self) -> Vec<ApiWriteEvent> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

impl AuditSink for Collector {
    fn record(&self, event: &ApiWriteEvent) {
        self.0.lock().unwrap().push(event.clone());
    }
}

fn app(secret: &str, sink: Arc<Collector>, surface: crate::mount::MountSurface) -> Router {
    use axum::middleware;
    async fn ok() -> (StatusCode, &'static str) {
        (StatusCode::OK, "done")
    }
    async fn fail() -> (StatusCode, &'static str) {
        (StatusCode::UNPROCESSABLE_ENTITY, "nope")
    }
    async fn read() -> (StatusCode, &'static str) {
        (StatusCode::OK, "read")
    }
    async fn create() -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({"id": "sale-abc", "total_minor": 1234}))
    }
    async fn create_large() -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({"id": "sale-big", "padding": "x".repeat(70_000)}))
    }
    async fn create_unknown_size() -> axum::response::Response {
        // A streaming-style body: no exact size hint, so the audit
        // cannot know it fits the buffering limit without consuming it.
        let bytes = axum::body::Bytes::from_static(b"{\"id\":\"sale-stream\"}");
        let stream = http_body_util::BodyStream::new(Body::from(bytes));
        axum::response::Response::builder()
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(Body::new(http_body_util::StreamBody::new(stream)))
            .unwrap()
    }
    Router::new()
        .route("/api/v1/thing", put(ok))
        .route("/api/v1/bad", put(fail))
        .route("/api/v1/other", get(read))
        .route("/api/v1/created", axum::routing::post(create))
        .route("/api/v1/created-large", axum::routing::post(create_large))
        .route(
            "/api/v1/created-unknown-size",
            axum::routing::post(create_unknown_size),
        )
        .route("/notapi", put(ok))
        .layer(middleware::from_fn_with_state(
            (sink as Arc<dyn AuditSink>, surface),
            audit_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            crate::auth::AuthState {
                secret: Arc::new(secret.to_string()),
            },
            crate::auth::auth_middleware_with_state,
        ))
}

fn bearer(secret: &str, sub: &str) -> String {
    crate::auth::create_token_full(sub, None, None, None, None, Some(secret))
        .expect("mint")
        .token
}

#[tokio::test]
async fn write_with_valid_token_is_captured_with_claims() {
    let secret = "audit-test-secret";
    let sink = Arc::new(Collector::default());
    let app = app(secret, sink.clone(), crate::mount::MountSurface::Loopback);
    let tok = bearer(secret, "kds-script");
    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/thing")
                .header("authorization", format!("Bearer {tok}"))
                .extension(axum::extract::ConnectInfo(
                    "127.0.0.1:54321".parse::<std::net::SocketAddr>().unwrap(),
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let events = sink.take();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].method, "PUT");
    // ADR-88 D7: loopback rows gain peer + surface too.
    assert_eq!(events[0].peer_ip.as_deref(), Some("127.0.0.1"));
    assert_eq!(events[0].surface.as_deref(), Some("loopback"));
    assert_eq!(events[0].path, "/api/v1/thing");
    assert_eq!(events[0].status, 200);
    assert_eq!(events[0].token_label.as_deref(), Some("kds-script"));
}

#[tokio::test]
async fn failed_write_records_failure_status() {
    let secret = "audit-test-secret";
    let sink = Arc::new(Collector::default());
    let app = app(secret, sink.clone(), crate::mount::MountSurface::Loopback);
    let tok = bearer(secret, "op");
    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/bad")
                .header("authorization", format!("Bearer {tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let events = sink.take();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].status, 422);
    // No ConnectInfo extension (oneshot / non-door mount): peer is
    // honestly absent, never invented; the surface is still named.
    assert_eq!(events[0].peer_ip, None);
    assert_eq!(events[0].surface.as_deref(), Some("loopback"));
}

#[tokio::test]
async fn unauthenticated_write_never_reaches_sink() {
    let sink = Arc::new(Collector::default());
    let app = app("s", sink.clone(), crate::mount::MountSurface::Loopback);
    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/thing")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(sink.take().is_empty(), "401 must not produce audit events");
}

#[tokio::test]
async fn reads_and_non_api_paths_are_silent() {
    let secret = "audit-test-secret";
    let sink = Arc::new(Collector::default());
    let app = app(secret, sink.clone(), crate::mount::MountSurface::Loopback);
    let tok = bearer(secret, "op");
    for (method, uri) in [("GET", "/api/v1/other"), ("PUT", "/notapi")] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("authorization", format!("Bearer {tok}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{method} {uri}");
    }
    assert!(sink.take().is_empty());
}

/// AUDIT-CREATED-TARGET-01: a CREATION carries its id in the RESPONSE, not the
/// path. The sink derived `target_id` from the path segments
/// (`crates/kasirmu-local-api/src/audit.rs:337-340`), so `POST /api/v1/sales`
/// recorded `target_id: None` and a fabricated sale could not be traced back to
/// the sale it created. The middleware now hands the created id to the sink.
#[tokio::test]
async fn a_creation_records_the_id_it_created() {
    let sink = Arc::new(Collector::default());
    let secret = "s3cret";
    let resp = app(secret, sink.clone(), crate::mount::MountSurface::Loopback)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/created")
                .header(
                    "authorization",
                    format!("Bearer {}", bearer(secret, "script")),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let events = sink.take();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].resource_id.as_deref(),
        Some("sale-abc"),
        "a 2xx creation must record the id from its response body"
    );
}

/// ADR-88 D7: a LAN-mount write names the LAN peer and the `lan`
/// surface, so a stolen key used from an unknown address is
/// distinguishable from the accounting PC after the fact.
#[tokio::test]
async fn lan_write_is_captured_with_peer_and_lan_surface() {
    let secret = "audit-test-secret";
    let sink = Arc::new(Collector::default());
    let app = app(secret, sink.clone(), crate::mount::MountSurface::Lan);
    let tok = bearer(secret, "accounting");
    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/thing")
                .header("authorization", format!("Bearer {tok}"))
                .extension(axum::extract::ConnectInfo(
                    "192.168.1.77:41000"
                        .parse::<std::net::SocketAddr>()
                        .unwrap(),
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let events = sink.take();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].peer_ip.as_deref(), Some("192.168.1.77"));
    assert_eq!(events[0].surface.as_deref(), Some("lan"));
}

/// The audit hook must never mutate the response it observes. A
/// creation whose JSON body exceeds the audit buffering limit (a
/// large sale, a batch result) carries no `Content-Length` header at
/// middleware time — axum sets none for `Json`, hyper frames it later
/// from the body size hint — so the old gate buffered it, hit the
/// limit, and handed the client an EMPTY 2xx body: the write
/// committed, the client saw a truncated success and could retry
/// into a duplicate. Oversize bodies pass through untouched; only
/// the created-id capture is skipped.
#[tokio::test]
async fn a_large_creation_body_is_not_destroyed_by_the_audit_hook() {
    let sink = Arc::new(Collector::default());
    let secret = "s3cret";
    let resp = app(secret, sink.clone(), crate::mount::MountSurface::Loopback)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/created-large")
                .header(
                    "authorization",
                    format!("Bearer {}", bearer(secret, "script")),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body readable");
    assert!(
        bytes.len() > 70_000,
        "oversize creation body must reach the client intact, got {} bytes",
        bytes.len()
    );
    assert!(bytes.windows(8).any(|w| w == b"sale-big"));
    let events = sink.take();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].status, 200);
    assert_eq!(
        events[0].resource_id, None,
        "an unbuffered body yields no captured id, honestly absent"
    );
}

/// Same invariant for a body whose size is not known up front
/// (streaming/chunked creation): consuming it to look for an id
/// risks destroying it at the buffering limit, so it passes through
/// untouched and the id is honestly absent.
#[tokio::test]
async fn an_unknown_size_creation_body_is_not_consumed_by_the_audit_hook() {
    let sink = Arc::new(Collector::default());
    let secret = "s3cret";
    let resp = app(secret, sink.clone(), crate::mount::MountSurface::Loopback)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/created-unknown-size")
                .header(
                    "authorization",
                    format!("Bearer {}", bearer(secret, "script")),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body readable");
    assert_eq!(&bytes[..], b"{\"id\":\"sale-stream\"}");
    let events = sink.take();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].resource_id, None);
}
