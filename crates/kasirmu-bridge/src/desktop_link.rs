//! Loopback listener for the desktop device link (ADR #54 §2.5).
//!
//! The app cannot receive Google's redirect itself — embedded webviews are prohibited and
//! a custom URI scheme is unsupported on Android — so it opens the system browser and
//! waits on a loopback port. This module owns that wait: bind, hand the shell a redirect
//! URI, then accept until a request actually carries the code or the failure reason.
//!
//! Key items: [`LoopbackListener`](crate::desktop_link::LoopbackListener) and [`LinkCallback`](crate::desktop_link::LinkCallback).
//! The pure half — callback shapes, browser pages, query parsing — lives in
//! `foundation::desktop_link`; this module keeps the socket, the wait and the doors.
//!
//! Invariants: the query is parsed and never reflected (the failure sentence is chosen from a
//! fixed list of the server's own reason tokens, so a crafted `link_error` cannot inject markup
//! into the browser), a request carrying neither parameter — the favicon fetch a browser
//! makes right after the redirect — is answered and ignored rather than ending the wait, and
//! a code or reason is accepted only with this flow's state echoed back by the licence
//! server: any local process can find the ephemeral port, so a callback carrying a foreign
//! or missing state is refused and the wait continues.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use crate::error::BridgeError;

use foundation::desktop_link::{failure_page, parse_callback_target, shown_reason, success_page};

/// The callback shape and browser handoff live in
/// `foundation::desktop_link` (pure data, no IO); re-exported here so
/// shell call sites naming `kasirmu_bridge::desktop_link::...` are
/// unchanged.
pub use foundation::desktop_link::{BrowserHandoff, LinkCallback};

#[cfg(test)]
use foundation::desktop_link::{constant_time_eq, decode_component, failure_sentences};

/// Largest request line the callback listener will buffer. The real
/// redirect is `GET /?link_code=<code> HTTP/1.1` — well under a kilobyte;
/// 8 KiB leaves generous room for a long code while refusing a peer that
/// streams bytes with no newline.
const MAX_REQUEST_LINE_BYTES: u64 = 8 * 1024;

/// How long one callback connection may take to deliver its request line
/// (or accept the response) before it is dropped as a slowloris.
const CALLBACK_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Callback connections served at once. The browser needs one (plus a
/// favicon fetch); the cap bounds thread growth under a local flood.
const MAX_CONCURRENT_CALLBACK_CONNECTIONS: usize = 16;

/// A bound loopback listener waiting for one device-link redirect.
pub struct LoopbackListener {
    listener: TcpListener,
    port: u16,
    handoff: BrowserHandoff,
    /// This flow's state; a callback must echo it to be accepted.
    expected_state: Arc<str>,
}

impl std::fmt::Debug for LoopbackListener {
    /// The expected state is the secret separating the licence
    /// server's redirect from any local process that finds the port,
    /// so it is redacted here: a derived `Debug` printed it into any
    /// log line that formatted the listener.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoopbackListener")
            .field("port", &self.port)
            .field("handoff", &self.handoff)
            .field("expected_state", &"<redacted>")
            .finish()
    }
}

impl LoopbackListener {
    /// Binds `127.0.0.1` on an ephemeral port, accepting only callbacks
    /// that echo `expected_state`.
    pub fn bind(expected_state: &str) -> Result<Self, BridgeError> {
        Self::bind_with_handoff(BrowserHandoff::CloseWindow, expected_state)
    }

    /// Binds 127.0.0.1 on an ephemeral port and serves pages shaped for the handoff.
    ///
    /// The caller names the handoff because only the shell knows whether it registered a URL
    /// scheme — see BrowserHandoff. The expected state is required, not
    /// optional: a listener that accepts any callback lets a local process
    /// that finds the port inject a foreign code or error and kill (or
    /// hijack) the flow, so there is no constructor without one.
    pub fn bind_with_handoff(
        handoff: BrowserHandoff,
        expected_state: &str,
    ) -> Result<Self, BridgeError> {
        // An empty expected state is no state at all: a callback carrying
        // `state=` would match it, and any local process that finds the
        // port could inject a code. Refuse to bind an open door.
        Self::bind_at(
            std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
            handoff,
            expected_state,
        )
    }

    /// Binds `addr`, refusing anything that is not loopback.
    ///
    /// The address is a parameter so the bind-failure arm is
    /// reachable in tests (a second bind of a taken loopback port),
    /// but the loopback invariant is enforced here rather than
    /// trusted to the caller: this listener accepts a credential
    /// over plain HTTP, so it must never be reachable off-host,
    /// whatever a future caller passes.
    fn bind_at(
        addr: std::net::SocketAddr,
        handoff: BrowserHandoff,
        expected_state: &str,
    ) -> Result<Self, BridgeError> {
        Self::bind_at_with(addr, handoff, expected_state, TcpListener::local_addr)
    }

    /// [`Self::bind_at`] with the bound-address read injected, so
    /// its fault arm is reachable through the bind itself: a
    /// healthy listener does not fail `local_addr` on demand, and
    /// a failed read must refuse the bind rather than hand out a
    /// listener whose redirect URI names a guessed port. A plain
    /// fn pointer, because the read is a stateless OS call.
    fn bind_at_with(
        addr: std::net::SocketAddr,
        handoff: BrowserHandoff,
        expected_state: &str,
        local_addr: fn(&TcpListener) -> std::io::Result<SocketAddr>,
    ) -> Result<Self, BridgeError> {
        if expected_state.is_empty() {
            return Err(BridgeError::Invalid(
                "the device-link state must not be empty".to_string(),
            ));
        }
        if !addr.ip().is_loopback() {
            return Err(BridgeError::Invalid(
                "the device-link listener must bind loopback only".to_string(),
            ));
        }
        let listener = TcpListener::bind(addr).map_err(|e| {
            BridgeError::Internal(format!("could not bind the loopback listener: {e}"))
        })?;
        let port = bound_port(local_addr(&listener))?;
        Ok(Self {
            listener,
            port,
            handoff,
            expected_state: Arc::from(expected_state),
        })
    }

    /// The ephemeral port the browser must be sent back to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The `redirect_uri` to hand the licence server.
    ///
    /// The literal loopback address, not `localhost`: the server accepts only the literal,
    /// and it is the form a hosts file or DNS cannot re-point at another host.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Waits for the redirect, answers the browser, and returns what it carried.
    ///
    /// Requests that carry neither parameter are answered and skipped, because the browser
    /// asks for `/favicon.ico` immediately after the redirect and consuming the one-shot
    /// accept on that request would hang the user's sign-in.
    pub fn wait_for_callback(self, timeout: Duration) -> Result<LinkCallback, BridgeError> {
        self.wait_for_callback_with(
            timeout,
            |listener| listener.set_nonblocking(true),
            TcpListener::accept,
        )
    }

    /// [`Self::wait_for_callback`] with the listener setup and the
    /// accept step injected, so their fault arms are reachable
    /// through the wait itself: a healthy listener neither refuses
    /// non-blocking setup nor produces a fatal accept error on
    /// demand, and each fault must refuse the wait as itself —
    /// never block past the deadline, and never report a timeout
    /// that did not happen. Plain fn pointers, because both steps
    /// are stateless OS calls.
    fn wait_for_callback_with(
        self,
        timeout: Duration,
        setup: fn(&TcpListener) -> std::io::Result<()>,
        accept: fn(&TcpListener) -> std::io::Result<(TcpStream, SocketAddr)>,
    ) -> Result<LinkCallback, BridgeError> {
        let deadline = callback_deadline(timeout);
        // Non-blocking so the deadline is honoured without a second thread.
        listener_setup(setup(&self.listener))?;
        // Each accepted connection is served on its own thread: serving
        // serially let one local connection that sent half a request line
        // and went silent (slowloris) hold the whole wait past its deadline
        // and starve the browser's real redirect behind it. Concurrency is
        // capped so a flood of junk connections cannot grow the thread
        // table without bound; excess connections are closed unserved.
        let (tx, rx) = mpsc::channel::<LinkCallback>();
        let active = Arc::new(AtomicUsize::new(0));
        loop {
            // No Disconnected arm: the original sender is held by
            // this loop for its whole life, so the channel cannot
            // disconnect under it — that arm was dead code claiming
            // a failure mode that cannot occur.
            if let Ok(outcome) = rx.try_recv() {
                return Ok(outcome);
            }
            if Instant::now() >= deadline {
                return Err(BridgeError::Internal(
                    "timed out waiting for the browser to return".to_string(),
                ));
            }
            match accept_step(accept(&self.listener)) {
                AcceptStep::Serve(stream) => {
                    if active.load(Ordering::SeqCst) >= MAX_CONCURRENT_CALLBACK_CONNECTIONS {
                        // At capacity: close unserved rather than queue
                        // behind connections that may never speak.
                        drop(stream);
                        continue;
                    }
                    active.fetch_add(1, Ordering::SeqCst);
                    let active = Arc::clone(&active);
                    let tx = tx.clone();
                    let handoff = self.handoff;
                    let expected_state = Arc::clone(&self.expected_state);
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    std::thread::spawn(move || {
                        if let Some(outcome) = serve(stream, handoff, remaining, &expected_state) {
                            let _ = tx.send(outcome);
                        }
                        active.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                AcceptStep::Retry => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                AcceptStep::Fatal(e) => return Err(e),
            }
        }
    }
}

/// The wait's deadline, saturated instead of panicking:
/// `Instant::now() + timeout` overflows (and panics) for an absurd
/// caller-supplied duration, which through `spawn_blocking` would
/// kill the whole link flow. A year is effectively forever for a
/// sign-in redirect, and the per-connection io timeout still bounds
/// every served socket.
fn callback_deadline(timeout: Duration) -> Instant {
    Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(|| Instant::now() + Duration::from_secs(365 * 24 * 60 * 60))
}

/// The bound port, or the bind door's `Internal` fault naming the
/// address read. Split over the `io::Result` so the fault arm is
/// reachable in a test: a successfully bound listener's
/// `local_addr` does not fail on a healthy socket, so no live
/// listener can drive it.
fn bound_port(local_addr: std::io::Result<SocketAddr>) -> Result<u16, BridgeError> {
    local_addr
        .map(|addr| addr.port())
        .map_err(|e| BridgeError::Internal(format!("loopback address: {e}")))
}

/// The wait's listener setup, or its `Internal` fault. Split over
/// the `io::Result` for the same reason as [`bound_port`]: setting
/// a healthy listener non-blocking does not fail, and the arm that
/// refuses the wait rather than blocking past the deadline must
/// still be pinned.
fn listener_setup(result: std::io::Result<()>) -> Result<(), BridgeError> {
    result.map_err(|e| BridgeError::Internal(format!("loopback listener setup: {e}")))
}

/// What one `accept` result means for the wait.
enum AcceptStep {
    /// A connection to serve on its own thread.
    Serve(TcpStream),
    /// A per-connection event; keep waiting.
    Retry,
    /// A listener failure; the wait cannot continue.
    Fatal(BridgeError),
}

/// Classifies one `accept` result. Split out so the fatal arm is
/// reachable in a test: a healthy loopback listener does not
/// produce a fatal accept error on demand, and the distinction
/// between retrying a junk connection's reset and aborting on a
/// dead listener is the wait's whole posture.
fn accept_step(result: std::io::Result<(TcpStream, SocketAddr)>) -> AcceptStep {
    match result {
        Ok((stream, _)) => AcceptStep::Serve(stream),
        Err(e) if is_transient_accept_error(e.kind()) => AcceptStep::Retry,
        Err(e) => AcceptStep::Fatal(BridgeError::Internal(format!(
            "loopback accept failed: {e}"
        ))),
    }
}

/// Whether an `accept` failure is a per-connection event rather than
/// a listener failure. A client that resets before its connection is
/// accepted (`ConnectionAborted`) or a signal interrupting the call
/// (`Interrupted`) says nothing about the listener's health, and
/// aborting the wait for either lets one junk connection kill a
/// sign-in the browser is about to complete. `WouldBlock` is the
/// non-blocking listener's ordinary no-connection-yet signal.
fn is_transient_accept_error(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::ConnectionAborted
    )
}

/// Answers one request; `Some` when it carried the code or the reason.
///
/// A per-connection failure (reset, timeout, over-long line) is `None`,
/// never an error that ends the wait: anything on this host can connect to
/// the loopback port, so one junk connection must not be able to abort a
/// sign-in the browser is about to complete.
fn serve(
    stream: TcpStream,
    handoff: BrowserHandoff,
    remaining: Duration,
    expected_state: &str,
) -> Option<LinkCallback> {
    serve_with(
        stream,
        handoff,
        remaining,
        expected_state,
        |s| s.set_nonblocking(false),
        TcpStream::try_clone,
    )
}

/// [`serve`] with the two socket-preparation steps injected, so
/// their failure arms are reachable in a test: neither
/// `set_nonblocking(false)` nor `try_clone` fails on a healthy
/// accepted socket, and both must answer `None` — a junk
/// connection that cannot even be prepared never ends the wait
/// and never receives a page claiming an outcome. Plain fn
/// pointers, because both steps are stateless OS calls.
fn serve_with(
    mut stream: TcpStream,
    handoff: BrowserHandoff,
    remaining: Duration,
    expected_state: &str,
    set_blocking: fn(&TcpStream) -> std::io::Result<()>,
    clone_stream: fn(&TcpStream) -> std::io::Result<TcpStream>,
) -> Option<LinkCallback> {
    // The listener is non-blocking so the deadline is honoured; whether an accepted socket
    // inherits that is platform-defined, so say it explicitly — otherwise `read_line` can
    // return early on a request that has not arrived yet and the callback is lost.
    if set_blocking(&stream).is_err() {
        return None;
    }
    // Socket timeouts, not just the wait deadline: a peer that connects and
    // then trickles (or never reads the response) must release its thread
    // promptly instead of pinning it for the whole sign-in window.
    let io_timeout = remaining
        .min(CALLBACK_IO_TIMEOUT)
        .max(Duration::from_millis(1));
    let _ = stream.set_read_timeout(Some(io_timeout));
    let _ = stream.set_write_timeout(Some(io_timeout));
    let mut request_line = String::new();
    {
        let clone = clone_stream(&stream).ok()?;
        // Only the request line is needed, and it is length-capped: an
        // unbounded `read_line` let a local peer grow this buffer without
        // limit by streaming bytes with no newline.
        let mut reader = BufReader::new(clone).take(MAX_REQUEST_LINE_BYTES + 1);
        let _ = reader.read_line(&mut request_line);
    }
    if request_line.len() as u64 > MAX_REQUEST_LINE_BYTES && !request_line.ends_with('\n') {
        let _ = write_response(&mut stream, "414 URI Too Long", "");
        return None;
    }
    let outcome = parse_callback_target(&request_line, expected_state);
    // The page states the outcome it actually has: a failed flow gets its reason and no
    // "return to the app" line, because the app is about to say the sign-in did not go through.
    let (status, body) = match &outcome {
        Some(LinkCallback::Code(_)) => ("200 OK", success_page(handoff)),
        Some(LinkCallback::Error(reason)) => ("200 OK", failure_page(reason)),
        None => ("404 Not Found", String::new()),
    };
    // A browser that vanished before the response must not lose a callback
    // it already delivered.
    let _ = write_response(&mut stream, status, &body);
    outcome
}

/// Writes a minimal HTTP/1.1 response and closes the connection.
fn write_response(stream: &mut TcpStream, status: &str, body: &str) -> Result<(), BridgeError> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(response.as_bytes())
        .map_err(|e| BridgeError::Internal(format!("loopback response: {e}")))?;
    let _ = stream.flush();
    Ok(())
}

/// Awaits the blocking callback wait, mapping a panicked or
/// cancelled wait task to the flow's `Internal` fault. Split out
/// so the join-failure arm is reachable in a test: the wait
/// itself does not panic on a healthy listener, and a dead wait
/// task must refuse the flow rather than hang or fabricate a
/// callback.
async fn await_callback(
    handle: tokio::task::JoinHandle<Result<LinkCallback, BridgeError>>,
) -> Result<LinkCallback, BridgeError> {
    handle
        .await
        .map_err(|e| BridgeError::Internal(format!("loopback task failed: {e}")))?
}

/// Parks the blocking callback wait on the blocking pool with the
/// caller's timeout, so the caller's runtime stays free while the
/// browser round-trips.
fn spawn_callback_wait(
    listener: LoopbackListener,
    timeout: Duration,
) -> tokio::task::JoinHandle<Result<LinkCallback, BridgeError>> {
    tokio::task::spawn_blocking(move || listener.wait_for_callback(timeout))
}

/// The code a completed callback carried, or the refusal the
/// wizard explains. A failure the server reported through the
/// redirect is `Invalid`, never a code to spend.
fn callback_code(outcome: LinkCallback) -> Result<String, BridgeError> {
    match outcome {
        LinkCallback::Code(code) => Ok(code),
        LinkCallback::Error(reason) => Err(BridgeError::Invalid(format!(
            "the sign-in was not completed ({})",
            shown_reason(&reason)
        ))),
    }
}

/// Exchanges the callback's code for the linked account, retrying
/// transport failures: on mobile the OS network policy may take a
/// moment to restore outbound socket permissions after the browser
/// round-trip, so a first failure is not yet a verdict. A
/// validation refusal is terminal — the spent code is not
/// presented again.
async fn consume_after_callback(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    code: &str,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, BridgeError> {
    use kasirmu_core::desktop_link::consume_desktop_link;

    // Give the operating system a moment to transition the app window back to the
    // foreground and unfreeze network egress before calling consume.
    tokio::time::sleep(Duration::from_millis(600)).await;

    // Retry consume_desktop_link up to 4 times on transport/network errors, because on
    // mobile the OS network policy may take a moment to restore outbound socket permissions.
    let mut last_err = None;
    for attempt in 0..4 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(600 * attempt as u64)).await;
        }
        match consume_desktop_link(base_url, api_key, machine_id, code).await {
            Ok(account) => return Ok(account),
            Err(e) => {
                if matches!(e, kasirmu_core::error::CoreError::Validation { .. }) {
                    return Err(BridgeError::from(e));
                }
                tracing::warn!(
                    "consume_desktop_link attempt {} failed: {:?}",
                    attempt + 1,
                    e
                );
                last_err = Some(e);
            }
        }
    }
    // INVARIANT: the loop above iterates 0..4, so its body runs at least once and always
    // either returns Ok or returns early on Validation — every remaining path assigns to
    // last_err. The Option is therefore Some here; the expect documents that, and cannot
    // fire. (ADR #33 requires the invariant be stated, not merely true.)
    Err(BridgeError::from(last_err.expect(
        "the 0..4 loop always assigns last_err before falling through",
    )))
}

/// Runs one device link from bind to linked account.
///
/// `open` receives the consent URL and is responsible for launching the browser; injecting
/// it is what keeps this function free of any UI toolkit, and lets a test drive the whole
/// flow — bind, PKCE, start, redirect, consume — without a window or a real browser. It is
/// async because every real opener is (the Tauri plugin is), and wrapping that in a
/// blocking call would park the very runtime the command runs on.
///
/// `handoff` shapes the page the browser is left on. It cannot be inferred here: the bridge is
/// headless, so only the shell knows whether it registered a URL scheme the tab can aim at.
/// Passing [`BrowserHandoff::DeepLink`] from a shell that registers none is how this flow
/// produced "Safari cannot open the page because the address is invalid" on macOS while the
/// device behind it had linked successfully.
///
/// A failure the server reports through the redirect (`link_error`) becomes
/// [`BridgeError::Invalid`] so the wizard can explain it; a transport failure or a silent
/// browser stays [`BridgeError::Internal`].
pub async fn link_device<F, Fut>(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    timeout: std::time::Duration,
    handoff: BrowserHandoff,
    open: F,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, BridgeError>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), BridgeError>>,
{
    use kasirmu_core::desktop_link::generate_link_state;

    let state = generate_link_state();
    let listener = LoopbackListener::bind_with_handoff(handoff, &state);
    link_device_with_listener(
        base_url, api_key, machine_id, timeout, open, state, listener,
    )
    .await
}

/// [`link_device`] with the bind result supplied, so the
/// bind-failure arm is reachable in a test: the generated state
/// is never empty and an ephemeral loopback bind does not fail
/// on demand, and a failed bind must refuse before the flow is
/// recorded server-side or a browser is opened onto a redirect
/// URI nothing is listening on.
#[allow(clippy::too_many_arguments)]
async fn link_device_with_listener<F, Fut>(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    timeout: std::time::Duration,
    open: F,
    state: String,
    listener: Result<LoopbackListener, BridgeError>,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, BridgeError>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), BridgeError>>,
{
    use kasirmu_core::desktop_link::{generate_pkce, start_desktop_link};

    let listener = listener?;
    let redirect_uri = listener.redirect_uri();
    let pkce = generate_pkce();

    let authorize_url = start_desktop_link(
        base_url,
        api_key,
        machine_id,
        &state,
        &pkce.verifier,
        &redirect_uri,
    )
    .await?;

    // Open only after the flow is recorded server-side: a browser that arrives before the
    // pending state exists has nothing to complete.
    open(authorize_url).await?;

    // The wait blocks; parking it keeps the caller's runtime free.
    let outcome = await_callback(spawn_callback_wait(listener, timeout)).await?;
    let code = callback_code(outcome)?;
    consume_after_callback(base_url, api_key, machine_id, &code).await
}
#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
