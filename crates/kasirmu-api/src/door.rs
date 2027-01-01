//! Network-door limits shared by every HTTP mount of this API: the
//! desktop local API (loopback), its LAN TLS listener (ADR-88), the
//! standalone `serve()` door, and the cloud server.
//!
//! Before this module each mount relied on axum/hyper defaults, and the
//! defaults leave the expensive doors open:
//!
//! - **No request timeout.** A client could drip a request body one byte
//!   at a time (body slowloris) and hold the handler — and, on the cloud
//!   mount, one of only 10 API concurrency permits — forever.
//! - **No concurrency bound** on the local/standalone mounts, and only a
//!   queueing bound on the cloud mount: excess requests waited without
//!   limit instead of being shed.
//! - **An implicit body cap.** Axum's extractors default to 2 MiB, but
//!   nothing in-tree said so; a future extractor or axum default change
//!   would silently widen it. [`crate::door::MAX_REQUEST_BODY_BYTES`] pins the number
//!   the mounts already effectively served (sync push batches are capped
//!   client-side at 64 KiB, image batches at 512 KiB, so 2 MiB is headroom,
//!   not a new restriction).
//! - **No header-read timeout.** `axum::serve` builds hyper's auto
//!   builder without a timer, and hyper's header-read timeout only runs
//!   when a timer is installed — so a partial header block could be held
//!   open indefinitely (header slowloris), one task + socket per attempt,
//!   with no connection cap either. [`crate::door::serve_with_limits`] is the accept
//!   loop that closes that: header timeout, header count/byte caps,
//!   HTTP/2 stream cap, and a hard connection ceiling with load shedding.
//! - **Auth after body extraction** on the admin-only routes: the admin
//!   check lived inside handlers whose `Json<T>` extractor ran first, so
//!   an unauthenticated caller forced body buffering + JSON parsing before
//!   the credential was consulted. [`crate::door::require_admin_middleware`] runs the
//!   same constant-time check before routing reaches any extractor; the
//!   in-handler checks stay as defence in depth.

use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder as HyperBuilder,
};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tower::ServiceExt;

/// Explicit request-body ceiling for every mount (see module docs).
/// Applied via `DefaultBodyLimit`, so it binds the `Json`/`Bytes`/
/// `String` extractors before they buffer past it.
pub const MAX_REQUEST_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Whole-request deadline: body receipt + handler, from the moment the
/// headers are parsed. Matches the sync client's own 30 s request
/// timeout, so a request the server would still be working on past this
/// point is one the shipped client has already abandoned.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// In-flight request ceiling for the shared API router. Excess requests
/// are shed with `503`, never queued: a queue under a flood is just
/// memory held for clients that will time out anyway. The cloud mount
/// layers its own tighter per-group limits inside this one.
pub const MAX_CONCURRENT_REQUESTS: usize = 64;

/// Deadline for a complete header block (and for the next header block
/// on a keep-alive connection). Generous for a slow link — headers are
/// a few hundred bytes — and fatal to a drip.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Header-count ceiling per request (hyper's default is 100).
pub const MAX_HEADERS: usize = 64;

/// Header-block byte ceiling (hyper's read buffer defaults to ~400 KiB).
/// A JWT, the admin key, and proxy forwarding headers fit far inside
/// 64 KiB; anything larger is not a client this API serves.
pub const MAX_HEADER_BYTES: usize = 64 * 1024;

/// HTTP/2 concurrent-stream ceiling per connection, so one connection
/// cannot multiply itself past the request/concurrency accounting.
pub const MAX_HTTP2_STREAMS: u32 = 32;

/// Deadline for a TLS handshake to complete on the LAN listener
/// (ADR-88 D6). The handshake runs inside the connection permit, so
/// this is also how long a peer that never sends a ClientHello can
/// hold a connection slot: generous for a slow link, fatal to a
/// handshake slowloris.
pub const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Concurrent TLS-handshake ceiling on the LAN listener (ADR-88
/// D6). The layers nest: the connection ceiling (64 on the LAN
/// door) bounds every accepted socket, this ceiling bounds how
/// many of those may be mid-handshake at once, and
/// [`TLS_HANDSHAKE_TIMEOUT`] bounds how long each handshake may
/// take. A connection past the handshake ceiling is shed (closed
/// immediately) rather than parked, so a slow-loris handshake
/// flood cannot occupy the whole connection ceiling with peers
/// that never finish — established connections keep their slots.
/// The permit is held only for the handshake and released before
/// HTTP serving, so a long-lived keep-alive connection never
/// blocks a new peer's handshake.
pub const MAX_CONCURRENT_TLS_HANDSHAKES: usize = 16;

/// Accept-loop limits for one mount. The request-level limits above are
/// shared; the connection ceiling differs by door (a loopback register
/// API and the public cloud server do not face the same flood).
#[derive(Debug, Clone, Copy)]
pub struct DoorLimits {
    /// Hard ceiling on simultaneous TCP connections. Connections past
    /// the ceiling are accepted and immediately closed (shed), so the
    /// listen backlog cannot become an unbounded waiting room either.
    pub max_connections: usize,
    /// Header-block deadline; see [`HEADER_READ_TIMEOUT`].
    pub header_read_timeout: Duration,
    /// Concurrent TLS-handshake ceiling; see
    /// [`MAX_CONCURRENT_TLS_HANDSHAKES`]. Only the TLS door reads
    /// it — the plain door has no handshake to bound.
    pub max_concurrent_tls_handshakes: usize,
    /// How long shutdown waits for in-flight connections to finish
    /// before abandoning them.
    pub drain_timeout: Duration,
}

impl DoorLimits {
    /// Limits for a mount facing at most `max_connections` simultaneous
    /// connections, with the shared header/drain defaults.
    pub const fn new(max_connections: usize) -> Self {
        Self {
            max_connections,
            header_read_timeout: HEADER_READ_TIMEOUT,
            max_concurrent_tls_handshakes: MAX_CONCURRENT_TLS_HANDSHAKES,
            drain_timeout: Duration::from_secs(10),
        }
    }
}

impl Default for DoorLimits {
    fn default() -> Self {
        Self::new(256)
    }
}

/// Refuse a request whose body + handler outlives `timeout`
/// ([`REQUEST_TIMEOUT`] on the shared router) with `408`.
///
/// Dropping the inner future is the enforcement: a body extractor parked
/// on a dripping socket and a handler parked on a lock both unwind here.
/// Work already handed to a blocking thread (a SQLite call in flight)
/// runs to its own completion, exactly as it does on client disconnect.
pub async fn request_timeout_middleware(
    State(timeout): State<Duration>,
    request: Request,
    next: Next,
) -> Response {
    match tokio::time::timeout(timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_elapsed) => {
            tracing::warn!(
                timeout_secs = timeout.as_secs(),
                "request exceeded the door deadline and was cut"
            );
            (
                StatusCode::REQUEST_TIMEOUT,
                axum::Json(serde_json::json!({
                    "error": "request_timeout",
                    "message": "request exceeded the server deadline",
                })),
            )
                .into_response()
        }
    }
}

/// A fresh concurrency semaphore for [`concurrency_shed_middleware`].
pub fn concurrency_semaphore(permits: usize) -> Arc<Semaphore> {
    Arc::new(Semaphore::new(permits))
}

/// Shed requests past the in-flight ceiling with `503` + `Retry-After`
/// instead of queueing them. The permit is held for the whole inner
/// future, body extraction included, so a slow body occupies its slot
/// visibly and the ceiling is a real bound on buffered work.
pub async fn concurrency_shed_middleware(
    State(semaphore): State<Arc<Semaphore>>,
    request: Request,
    next: Next,
) -> Response {
    match semaphore.try_acquire_owned() {
        Ok(_permit) => next.run(request).await,
        Err(_saturated) => (
            StatusCode::SERVICE_UNAVAILABLE,
            [("Retry-After", "1")],
            axum::Json(serde_json::json!({
                "error": "server_saturated",
                "message": "too many requests in flight; retry shortly",
            })),
        )
            .into_response(),
    }
}

/// The admin-key gate as middleware, so it runs BEFORE any body
/// extractor on the routes it wraps. Same constant-time comparison and
/// same dev-mode semantics as the in-handler check it fronts
/// (`admin_key_authorised`: no configured key = open, which the boot
/// gates make unreachable on a public mount).
pub async fn require_admin_middleware(
    State((surface, admin_key)): State<(crate::mount::MountSurface, Option<String>)>,
    request: Request,
    next: Next,
) -> Response {
    // Surface-aware (ADR-88 D5): on LAN this middleware is not
    // even registered, and if a future embedder wires it there
    // the admin factor still authorises nothing.
    if crate::routes::tokens::admin_key_authorised_on(
        surface,
        request.headers(),
        admin_key.as_deref(),
    ) {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({"error": "invalid_admin_key"})),
        )
            .into_response()
    }
}

/// Serve `app` on `listener` until `shutdown` resolves, under the door
/// limits: connection ceiling with shedding, header-read timeout,
/// header count/byte caps, and an HTTP/2 stream cap.
///
/// This replaces `axum::serve` on every mount. The behavioural deltas
/// are the limits above plus `ConnectInfo<SocketAddr>` being present on
/// every request (the cloud mint rate limiter keys on it; the other
/// mounts simply gain the extension). Graceful shutdown stops
/// accepting, asks in-flight connections to finish their current
/// request, and abandons whatever is left after
/// [`DoorLimits::drain_timeout`].
pub async fn serve_with_limits(
    listener: TcpListener,
    app: Router,
    limits: DoorLimits,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    serve_loop(listener, app, limits, DoorTransport::Plain, shutdown).await
}

/// Serve `app` on `listener` over TLS until `shutdown` resolves,
/// under the same door limits as [`serve_with_limits`] — connection
/// ceiling with shedding, header-read timeout, header count/byte
/// caps, HTTP/2 stream cap, `ConnectInfo<SocketAddr>` on every
/// request, and the same graceful drain.
///
/// This is the LAN listener's door (ADR-88 D3/D6): TLS only, with no
/// plain-HTTP fallback — plain-HTTP bytes fail the handshake and the
/// connection closes without an HTTP response. ALPN comes from the
/// acceptor's config (the LAN identity offers `h2,http/1.1`); hyper's
/// auto builder then speaks whichever protocol was negotiated. The
/// handshake runs inside the connection permit under
/// `handshake_timeout` ([`TLS_HANDSHAKE_TIMEOUT`] in production), so
/// a slow or silent handshake occupies a counted slot and is shed at
/// the deadline instead of parking an unbounded task. Inside that,
/// [`DoorLimits::max_concurrent_tls_handshakes`]
/// ([`MAX_CONCURRENT_TLS_HANDSHAKES`] by default) bounds how many
/// handshakes run at once: past it a connection is shed on accept,
/// before any handshake work, and the permit is released the
/// moment the handshake completes — HTTP serving holds only the
/// connection permit.
pub async fn serve_tls_with_limits(
    listener: TcpListener,
    app: Router,
    limits: DoorLimits,
    acceptor: tokio_rustls::TlsAcceptor,
    handshake_timeout: Duration,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    serve_loop(
        listener,
        app,
        limits,
        DoorTransport::Tls {
            acceptor,
            handshake_timeout,
        },
        shutdown,
    )
    .await
}

/// How one accepted connection reaches HTTP: plain on the loopback /
/// standalone / cloud doors, TLS-terminated on the LAN door. The
/// accept loop, ceiling, shedding and drain are shared; only the
/// per-connection preamble differs.
#[derive(Clone)]
enum DoorTransport {
    Plain,
    Tls {
        acceptor: tokio_rustls::TlsAcceptor,
        handshake_timeout: Duration,
    },
}

/// The shared accept loop behind [`serve_with_limits`] and
/// [`serve_tls_with_limits`].
async fn serve_loop(
    listener: TcpListener,
    app: Router,
    limits: DoorLimits,
    transport: DoorTransport,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let connections = Arc::new(Semaphore::new(limits.max_connections));
    // Inner ceiling for the TLS door only; the plain door never
    // acquires from it. Sized from the limits so tests can shrink
    // it, defaulting to MAX_CONCURRENT_TLS_HANDSHAKES.
    let handshakes = Arc::new(Semaphore::new(limits.max_concurrent_tls_handshakes));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        shutdown.await;
        let _ = shutdown_tx.send(true);
    });

    let mut in_flight: JoinSet<()> = JoinSet::new();
    let mut shutdown_rx_accept = shutdown_rx.clone();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, peer) = match accepted {
                    Ok(pair) => pair,
                    Err(e) => {
                        // EMFILE and friends: back off briefly instead of
                        // spinning on a listener that cannot accept.
                        tracing::warn!(error = %e, "accept failed; backing off");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let Ok(permit) = Arc::clone(&connections).try_acquire_owned() else {
                    // Shed: close immediately rather than queue in the
                    // backlog, where the client would hang until its own
                    // timeout with no signal to retry elsewhere.
                    tracing::warn!(%peer, max_connections = limits.max_connections,
                        "connection ceiling reached; shedding connection");
                    drop(stream);
                    continue;
                };
                // Handshake ceiling (TLS door only): shed on accept
                // rather than spawn a task that parks mid-handshake.
                // The connection permit drops with the shed, so a
                // handshake flood holds neither ceiling's slots.
                let handshake_permit =
                    match handshake_permit(&transport, &handshakes, peer, limits) {
                        Ok(permit) => permit,
                        Err(()) => {
                            drop(stream);
                            continue;
                        }
                    };
                let connection = AcceptedConnection {
                    stream,
                    peer,
                    app: app.clone(),
                    limits,
                    transport: transport.clone(),
                    handshake_permit,
                    conn_shutdown: shutdown_rx.clone(),
                };
                in_flight.spawn(connection.run(permit));
            }
            _ = shutdown_rx_accept.changed() => break,
            // Reap finished connections so the set cannot grow without
            // bound on a long-lived mount.
            Some(_done) = in_flight.join_next(), if !in_flight.is_empty() => {}
        }
    }

    drain_connections(in_flight, limits).await;
    Ok(())
}

fn handshake_permit(
    transport: &DoorTransport,
    handshakes: &Arc<Semaphore>,
    peer: SocketAddr,
    limits: DoorLimits,
) -> Result<Option<tokio::sync::OwnedSemaphorePermit>, ()> {
    match transport {
        DoorTransport::Plain => Ok(None),
        DoorTransport::Tls { .. } => match Arc::clone(handshakes).try_acquire_owned() {
            Ok(permit) => Ok(Some(permit)),
            Err(_saturated) => {
                tracing::warn!(%peer,
                    max_concurrent_tls_handshakes = limits.max_concurrent_tls_handshakes,
                    "TLS handshake ceiling reached; shedding connection");
                Err(())
            }
        },
    }
}

struct AcceptedConnection {
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
    app: Router,
    limits: DoorLimits,
    transport: DoorTransport,
    handshake_permit: Option<tokio::sync::OwnedSemaphorePermit>,
    conn_shutdown: watch::Receiver<bool>,
}

impl AcceptedConnection {
    async fn run(self, permit: tokio::sync::OwnedSemaphorePermit) {
        let Self {
            stream,
            peer,
            app,
            limits,
            transport,
            handshake_permit,
            mut conn_shutdown,
        } = self;
        // The permit covers the TLS handshake too: a
        // handshake flood is bounded by the same ceiling
        // as established connections (ADR-88 D6).
        let _permit = permit;
        match transport {
            DoorTransport::Plain => {
                serve_connection(stream, peer, app, limits, &mut conn_shutdown).await;
            }
            DoorTransport::Tls {
                acceptor,
                handshake_timeout,
            } => {
                serve_tls_connection(
                    stream,
                    peer,
                    app,
                    limits,
                    TlsHandshake {
                        acceptor: &acceptor,
                        timeout: handshake_timeout,
                        permit: handshake_permit,
                    },
                    &mut conn_shutdown,
                )
                .await;
            }
        }
    }
}

async fn drain_connections(mut in_flight: JoinSet<()>, limits: DoorLimits) {
    // Drain: connections observe the shutdown watch and gracefully
    // finish; anything still alive at the deadline is abandoned.
    let drain = async { while in_flight.join_next().await.is_some() {} };
    if tokio::time::timeout(limits.drain_timeout, drain)
        .await
        .is_err()
    {
        tracing::warn!(
            drain_timeout_secs = limits.drain_timeout.as_secs(),
            "drain deadline reached; abandoning in-flight connections"
        );
        in_flight.abort_all();
    }
}

/// One accepted TLS connection: handshake under its deadline, then
/// the same HTTP serving as a plain connection. A failed or
/// timed-out handshake — plain-HTTP bytes, a garbage ClientHello, a
/// peer that never speaks — closes the connection with no HTTP
/// response and a debug log; it is routine network noise on a LAN
/// listener, never a panic or a warning-worthy event. Shutdown
/// during the handshake closes it immediately rather than waiting
/// out the deadline inside the drain.
/// The TLS preamble of one accepted connection: the acceptor, its
/// deadline, and the handshake-ceiling permit held until the
/// handshake completes (see [`MAX_CONCURRENT_TLS_HANDSHAKES`]).
struct TlsHandshake<'a> {
    acceptor: &'a tokio_rustls::TlsAcceptor,
    timeout: Duration,
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

async fn serve_tls_connection(
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
    app: Router,
    limits: DoorLimits,
    tls: TlsHandshake<'_>,
    shutdown: &mut watch::Receiver<bool>,
) {
    let handshake_timeout = tls.timeout;
    let handshake = tokio::time::timeout(handshake_timeout, tls.acceptor.accept(stream));
    let tls_stream = tokio::select! {
        result = handshake => match result {
            Ok(Ok(tls_stream)) => tls_stream,
            Ok(Err(e)) => {
                tracing::debug!(%peer, error = %e, "TLS handshake failed; closing connection");
                return;
            }
            Err(_elapsed) => {
                tracing::debug!(
                    %peer,
                    handshake_timeout_ms = handshake_timeout.as_millis(),
                    "TLS handshake exceeded its deadline; closing connection"
                );
                return;
            }
        },
        _ = shutdown.changed() => return,
    };
    // Handshake done: release the inner ceiling before HTTP
    // serving, so established connections never block new
    // handshakes. Only the outer connection permit is held from
    // here on.
    drop(tls.permit);
    serve_connection(tls_stream, peer, app, limits, shutdown).await;
}

/// One accepted connection: hyper auto (HTTP/1.1 + h2c, or the ALPN
/// protocol on a TLS stream) with the door limits installed,
/// graceful on shutdown.
async fn serve_connection<S>(
    stream: S,
    peer: SocketAddr,
    app: Router,
    limits: DoorLimits,
    shutdown: &mut watch::Receiver<bool>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = hyper::service::service_fn(move |request: Request<Incoming>| {
        let app = app.clone();
        async move {
            let (parts, body) = request.into_parts();
            let mut request = Request::from_parts(parts, Body::new(body));
            request.extensions_mut().insert(ConnectInfo(peer));
            let response = app
                .oneshot(request)
                .await
                .unwrap_or_else(|never| match never {});
            Ok::<_, Infallible>(response)
        }
    });

    let mut builder = HyperBuilder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read_timeout)
        .max_headers(MAX_HEADERS)
        .max_buf_size(MAX_HEADER_BYTES);
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(MAX_HTTP2_STREAMS)
        .max_header_list_size(MAX_HEADER_BYTES as u32)
        // Parity with axum::serve (CONNECT for HTTP/2 websockets).
        .enable_connect_protocol();

    let io = TokioIo::new(stream);
    let mut conn = Box::pin(builder.serve_connection_with_upgrades(io, service));
    tokio::select! {
        result = conn.as_mut() => {
            if let Err(e) = result {
                tracing::debug!(%peer, error = %e, "connection ended with error");
            }
        }
        _ = shutdown.changed() => {
            conn.as_mut().graceful_shutdown();
            let _ = conn.await;
        }
    }
}

#[cfg(test)]
#[path = "door_tests.rs"]
mod tests;
