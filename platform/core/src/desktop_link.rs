//! Loopback listener for the desktop device link (ADR #54 §2.5).
//!
//! Moved from kasirmu-bridge 2026-12-27 (bridge-size extraction): the
//! listener is std-only platform infrastructure (bind, serve one
//! redirect, answer the browser); the bridge keeps the `link_device`
//! orchestration and re-exports these types so shell call sites and
//! the mounted tests resolve unchanged. The `#[doc(hidden)] pub`
//! helpers below are the surface those bridge tests drive.
//!
//! The app cannot receive Google's redirect itself — embedded webviews are prohibited and
//! a custom URI scheme is unsupported on Android — so it opens the system browser and
//! waits on a loopback port. This module owns that wait: bind, hand the shell a redirect
//! URI, then accept until a request actually carries the code or the failure reason.
//!
//! Key items: [`LoopbackListener`](crate::desktop_link::LoopbackListener) and [`LinkCallback`](crate::desktop_link::LinkCallback).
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

use foundation::time_verdict::{Boundary, deadline_verdict};

/// Failure of the loopback listener itself.
///
/// `Invalid` is a caller mistake the wizard can explain (an empty link
/// state); `Internal` is a transport failure (bind, accept, timeout).
/// The bridge maps each variant onto the matching bridge error variant,
/// preserving the message, so the wire shape is unchanged.
#[derive(Debug, thiserror::Error)]
pub enum LoopbackError {
    /// Invalid request/argument.
    #[error("{0}")]
    Invalid(String),
    /// Transport or listener failure.
    #[error("{0}")]
    Internal(String),
}

/// What the browser redirect carried back to the loopback listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCallback {
    /// A one-time code to exchange for the linked account.
    Code(String),
    /// The flow failed; the server's short reason token, for the wizard to explain.
    Error(String),
}

/// How the browser tab gets the user back to the app once the redirect lands.
///
/// This is data rather than a `cfg`-guarded page because the bridge is headless by contract
/// (`Cargo.toml` may never gain a tauri dependency), so it cannot ask which shell it is serving
/// — only its caller can say.
///
/// Getting it wrong is not cosmetic. The page used to navigate to `kasirmu://return`
/// unconditionally. That scheme is registered on Android only
/// (`apps/mobile-tauri/gen/android/app/src/main/AndroidManifest.xml`, intent-filter VIEW +
/// BROWSABLE), and the macOS bundle registers no URL scheme at all — so on a Mac both the meta
/// refresh and the button hit an unhandled scheme and Safari answered "the address is invalid",
/// while the app behind it had already linked the device successfully. The merchant reads that
/// tab, not the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserHandoff {
    /// The shell registers a URL scheme, so the tab can offer a button straight back to it.
    ///
    /// Android uses `kasirmu://return`; the value is the URL the button and the redirect target
    /// point at.
    DeepLink(&'static str),
    /// The shell registers nothing (the desktop app today), so the tab only says the flow
    /// finished and that the window can be closed. No navigation, because there is nowhere to go:
    /// an unhandled scheme is a browser error page, not a handoff.
    CloseWindow,
}

/// Padding, colours and the button used by every page this module serves.
const PAGE_STYLE: &str = "body{font-family:system-ui,-apple-system,sans-serif;padding:2rem;text-align:center;background:#0f172a;color:#f8fafc;}\
    .btn{display:inline-block;margin-top:1.5rem;padding:0.75rem 1.5rem;background:#3b82f6;color:white;text-decoration:none;border-radius:0.5rem;font-weight:bold;}";

/// Builds the page shown when the redirect carried a code: the flow succeeded.
///
/// Static on purpose: nothing from the query is interpolated, so no `link_error` value can
/// inject markup into a page the user is looking at.
///
/// Both site languages, because this page is served by the Rust side to a BROWSER: the app's
/// Fluent bundles cannot reach it, and plumbing a locale through the IPC just to choose a
/// sentence would cost more than the sentence. One line in each language beats one language
/// that is wrong for half the merchants.
#[doc(hidden)]
pub fn success_page(handoff: BrowserHandoff) -> String {
    let back = match handoff {
        BrowserHandoff::DeepLink(url) => {
            format!("<a class=\"btn\" href=\"{url}\">Kembali ke kasir.mu / Return to App</a>")
        }
        BrowserHandoff::CloseWindow => String::default(),
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
        <title>kasir.mu</title><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
        <style>{PAGE_STYLE}</style></head><body>\
        <h2>kasir.mu</h2>\
        <p>You can close this window and return to the app.</p>\
        <p lang=\"id\">Anda dapat menutup jendela ini dan kembali ke aplikasi.</p>\
        {back}\
        </body></html>"
    )
}

/// The sentence pair for one server reason token, in both site languages.
///
/// The server's vocabulary is fixed (`apps/license-server/identities.go` for the identity
/// outcomes, `desktop_link_google.go` for the transport ones), so the mapping is a match and not
/// a lookup on user-controlled text. An unknown token gets the generic sentence: the tab must
/// never show a token — or anything else — it did not author.
#[doc(hidden)]
pub fn failure_sentences(reason: &str) -> (&'static str, &'static str) {
    match reason {
        "refused_reserved" => (
            "This email address belongs to the server's administrator account, which cannot be \
            used to sign in to a shop. Use your own account.",
            "Alamat email ini milik akun administrator server, yang tidak dapat dipakai untuk \
            masuk ke toko. Gunakan akun Anda sendiri.",
        ),
        "refused_unverified" => (
            "Google has not confirmed this email address, so it cannot be linked.",
            "Google belum mengonfirmasi alamat email ini, sehingga tidak dapat ditautkan.",
        ),
        "refused_mismatch" => (
            "This Google account does not belong to the organization this device is already set \
            up for.",
            "Akun Google ini bukan milik organisasi yang sudah terpasang di perangkat ini.",
        ),
        "conflict" => (
            "This Google account is already linked to a different organization.",
            "Akun Google ini sudah tertaut ke organisasi lain.",
        ),
        "access_denied" => (
            "Sign-in was cancelled in Google. You can close this window and try again.",
            "Proses masuk dibatalkan di Google. Anda dapat menutup jendela ini dan mencoba lagi.",
        ),
        "invalid_token" | "exchange_failed" => (
            "Google's confirmation could not be verified. Close this window and try again.",
            "Konfirmasi Google tidak dapat diverifikasi. Tutup jendela ini dan coba lagi.",
        ),
        "busy" => (
            "Another sign-in is already in progress. Wait a moment, then try again.",
            "Proses masuk lain sedang berjalan. Tunggu sebentar, lalu coba lagi.",
        ),
        "server_error" | "timeout" => (
            "The licence server could not finish the sign-in. Close this window and try again.",
            "Server lisensi tidak dapat menyelesaikan proses masuk. Tutup jendela ini dan coba lagi.",
        ),
        // The lead paragraph above already says the flow did not complete, so this sentence
        // carries only what to do next.
        _ => (
            "Close this window and try again in the app.",
            "Tutup jendela ini dan coba lagi di aplikasi.",
        ),
    }
}

/// Builds the page shown when the redirect carried a reason: the flow failed.
///
/// The app is about to say the same thing in its own words, but the tab is where the merchant is
/// looking, and "you can close this window and return to the app" on a flow that failed is the
/// same class of lie as the scheme bug: it claims an outcome the flow did not have.
#[doc(hidden)]
pub fn failure_page(reason: &str) -> String {
    let (en, id) = failure_sentences(reason);
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
        <title>kasir.mu</title><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
        <style>{PAGE_STYLE}</style></head><body>\
        <h2>kasir.mu</h2>\
        <p>Sign-in was not completed.</p>\
        <p>{en}</p>\
        <p lang=\"id\">Proses masuk tidak selesai. {id}</p>\
        </body></html>"
    )
}

/// Largest request line the callback listener will buffer. The real
/// redirect is `GET /?link_code=<code> HTTP/1.1` — well under a kilobyte;
/// 8 KiB leaves generous room for a long code while refusing a peer that
/// streams bytes with no newline.
#[doc(hidden)]
pub const MAX_REQUEST_LINE_BYTES: u64 = 8 * 1024;

/// How long one callback connection may take to deliver its request line
/// (or accept the response) before it is dropped as a slowloris.
const CALLBACK_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Callback connections served at once. The browser needs one (plus a
/// favicon fetch); the cap bounds thread growth under a local flood.
#[doc(hidden)]
pub const MAX_CONCURRENT_CALLBACK_CONNECTIONS: usize = 16;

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
    pub fn bind(expected_state: &str) -> Result<Self, LoopbackError> {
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
    ) -> Result<Self, LoopbackError> {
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
    #[doc(hidden)]
    pub fn bind_at(
        addr: std::net::SocketAddr,
        handoff: BrowserHandoff,
        expected_state: &str,
    ) -> Result<Self, LoopbackError> {
        Self::bind_at_with(addr, handoff, expected_state, TcpListener::local_addr)
    }

    /// [`Self::bind_at`] with the bound-address read injected, so
    /// its fault arm is reachable through the bind itself: a
    /// healthy listener does not fail `local_addr` on demand, and
    /// a failed read must refuse the bind rather than hand out a
    /// listener whose redirect URI names a guessed port. A plain
    /// fn pointer, because the read is a stateless OS call.
    #[doc(hidden)]
    pub fn bind_at_with(
        addr: std::net::SocketAddr,
        handoff: BrowserHandoff,
        expected_state: &str,
        local_addr: fn(&TcpListener) -> std::io::Result<SocketAddr>,
    ) -> Result<Self, LoopbackError> {
        if expected_state.is_empty() {
            return Err(LoopbackError::Invalid(
                "the device-link state must not be empty".to_string(),
            ));
        }
        if !addr.ip().is_loopback() {
            return Err(LoopbackError::Invalid(
                "the device-link listener must bind loopback only".to_string(),
            ));
        }
        let listener = TcpListener::bind(addr).map_err(|e| {
            LoopbackError::Internal(format!("could not bind the loopback listener: {e}"))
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
    pub fn wait_for_callback(self, timeout: Duration) -> Result<LinkCallback, LoopbackError> {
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
    #[doc(hidden)]
    pub fn wait_for_callback_with(
        self,
        timeout: Duration,
        setup: fn(&TcpListener) -> std::io::Result<()>,
        accept: fn(&TcpListener) -> std::io::Result<(TcpStream, SocketAddr)>,
    ) -> Result<LinkCallback, LoopbackError> {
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
            // Exclusive boundary, as before: at the deadline
            // instant itself the wait is already timed out.
            if deadline_verdict(Instant::now(), deadline, Boundary::Exclusive).is_expired() {
                return Err(LoopbackError::Internal(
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
#[doc(hidden)]
pub fn callback_deadline(timeout: Duration) -> Instant {
    Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(|| Instant::now() + Duration::from_secs(365 * 24 * 60 * 60))
}

/// The bound port, or the bind door's `Internal` fault naming the
/// address read. Split over the `io::Result` so the fault arm is
/// reachable in a test: a successfully bound listener's
/// `local_addr` does not fail on a healthy socket, so no live
/// listener can drive it.
#[doc(hidden)]
pub fn bound_port(local_addr: std::io::Result<SocketAddr>) -> Result<u16, LoopbackError> {
    local_addr
        .map(|addr| addr.port())
        .map_err(|e| LoopbackError::Internal(format!("loopback address: {e}")))
}

/// The wait's listener setup, or its `Internal` fault. Split over
/// the `io::Result` for the same reason as [`bound_port`]: setting
/// a healthy listener non-blocking does not fail, and the arm that
/// refuses the wait rather than blocking past the deadline must
/// still be pinned.
#[doc(hidden)]
pub fn listener_setup(result: std::io::Result<()>) -> Result<(), LoopbackError> {
    result.map_err(|e| LoopbackError::Internal(format!("loopback listener setup: {e}")))
}

/// What one `accept` result means for the wait.
#[doc(hidden)]
pub enum AcceptStep {
    /// A connection to serve on its own thread.
    Serve(TcpStream),
    /// A per-connection event; keep waiting.
    Retry,
    /// A listener failure; the wait cannot continue.
    Fatal(LoopbackError),
}

/// Classifies one `accept` result. Split out so the fatal arm is
/// reachable in a test: a healthy loopback listener does not
/// produce a fatal accept error on demand, and the distinction
/// between retrying a junk connection's reset and aborting on a
/// dead listener is the wait's whole posture.
#[doc(hidden)]
pub fn accept_step(result: std::io::Result<(TcpStream, SocketAddr)>) -> AcceptStep {
    match result {
        Ok((stream, _)) => AcceptStep::Serve(stream),
        Err(e) if is_transient_accept_error(e.kind()) => AcceptStep::Retry,
        Err(e) => AcceptStep::Fatal(LoopbackError::Internal(format!(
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
#[doc(hidden)]
pub fn is_transient_accept_error(kind: std::io::ErrorKind) -> bool {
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
#[doc(hidden)]
pub fn serve(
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
#[doc(hidden)]
pub fn serve_with(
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
    let mut request_line = String::default();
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
        None => ("404 Not Found", String::default()),
    };
    // A browser that vanished before the response must not lose a callback
    // it already delivered.
    let _ = write_response(&mut stream, status, &body);
    outcome
}

/// Writes a minimal HTTP/1.1 response and closes the connection.
#[doc(hidden)]
pub fn write_response(
    stream: &mut TcpStream,
    status: &str,
    body: &str,
) -> Result<(), LoopbackError> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(response.as_bytes())
        .map_err(|e| LoopbackError::Internal(format!("loopback response: {e}")))?;
    let _ = stream.flush();
    Ok(())
}

/// Extracts the outcome from a request line, or `None` when it carries neither parameter.
///
/// A code or reason counts only when the query also carries exactly one
/// `state` equal to this flow's: the licence server echoes the state on
/// its loopback redirect, and anything else on this host that found the
/// port does not know it. A foreign, missing or duplicated state is
/// refused like a favicon fetch — answered 404, wait continues — so an
/// injection can neither kill the flow nor smuggle a code into it.
///
/// A code wins over a reason: if both are present the server did hand one over.
#[doc(hidden)]
pub fn parse_callback_target(request_line: &str, expected_state: &str) -> Option<LinkCallback> {
    let mut parts = request_line.split_whitespace();
    // The licence server's 302 is followed as a GET; any other method
    // on the loopback port is another local process talking, and it
    // does not get to end the wait.
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    let query = target.split_once('?')?.1;
    let mut code: Option<String> = None;
    let mut reason: Option<String> = None;
    let mut duplicated = false;
    let mut states: Vec<String> = Vec::new();
    for pair in query.split('&') {
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        match key {
            "link_code" if !value.is_empty() => {
                // A second non-empty code is the same ambiguity a
                // duplicated state is refused for: last-wins would let
                // whoever appended it choose the code the flow spends.
                duplicated |= code.is_some();
                code = Some(decode_component(value));
            }
            "link_error" if !value.is_empty() => {
                duplicated |= reason.is_some();
                reason = Some(decode_component(value));
            }
            "state" => states.push(decode_component(value)),
            _ => {}
        }
    }
    if duplicated || (code.is_none() && reason.is_none()) {
        return None;
    }
    // Exactly one state, compared in constant time: a duplicated parameter
    // is ambiguous about which value the server meant, and an early-exit
    // compare would leak the prefix to a local guesser.
    if states.len() != 1 || !constant_time_eq(states[0].as_bytes(), expected_state.as_bytes()) {
        return None;
    }
    if let Some(code) = code {
        return Some(LinkCallback::Code(code));
    }
    reason.map(LinkCallback::Error)
}

/// Byte equality without data-dependent early exit.
#[doc(hidden)]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    // Length is not secret (the state length is fixed by construction), but
    // fold it into the accumulator so a truncated guess still walks the
    // longer input.
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= u32::from(x ^ y);
    }
    diff == 0
}

/// Decodes one query component: `%XX` escapes and `+` for space.
///
/// The values we expect are unreserved, but a decoder that does not decode is a bug
/// waiting for the first value that needs it — and the server escapes its reasons.
/// Works on bytes, so a stray non-ASCII sequence cannot panic on a char boundary.
#[doc(hidden)]
pub fn decode_component(raw: &str) -> String {
    fn nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => match (nibble(bytes[i + 1]), nibble(bytes[i + 2])) {
                (Some(high), Some(low)) => {
                    out.push(high * 16 + low);
                    i += 3;
                }
                _ => {
                    out.push(bytes[i]);
                    i += 1;
                }
            },
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
