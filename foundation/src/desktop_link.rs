//! Pure half of the desktop device link (ADR #54 §2.5): the callback
//! shapes, the browser pages, and the redirect query parser.
//!
//! The bridge keeps everything that touches a socket or a runtime —
//! binding the loopback listener, accepting connections, spawning the
//! blocking wait, and exchanging the code — and re-exports
//! [`LinkCallback`] and [`BrowserHandoff`] so shell call sites are
//! unchanged. What lives here is pure computation over `&str` with no
//! dependencies beyond `std`, which is exactly this tier's remit, and
//! moving it down banks bridge ceiling lines without changing any
//! error or wire semantics: the bridge doors still map outcomes onto
//! their own error type.
//!
//! The residue moved here in the follow-up slice is the same kind of
//! judgement: bind validation (non-empty state, loopback only), the
//! wait's deadline/timeout/concurrency caps, accept-error
//! classification, response framing and page selection, the callback
//! verdict, the code-exchange retry timing, and the foreign-tenant
//! credential judgement. The bridge keeps the socket, the threads,
//! the runtime spawn, the recorded-binding read and the exact
//! mapping of every refusal onto its own error arms.
//!
//! Invariants carried over unchanged: the query is parsed and never
//! reflected (the failure sentence is chosen from a fixed list of the
//! server's own reason tokens, so a crafted `link_error` cannot inject
//! markup into the browser), a request carrying neither parameter —
//! the favicon fetch a browser makes right after the redirect — is
//! refused rather than ending the wait, and a code or reason is
//! accepted only with this flow's state echoed back by the licence
//! server, compared in constant time: any local process can find the
//! ephemeral port, so a callback carrying a foreign, missing or
//! duplicated state is refused and the wait continues. The expected
//! state itself never appears in any page, sentence or shown reason.

use std::net::IpAddr;
use std::time::{Duration, Instant};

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
pub fn success_page(handoff: BrowserHandoff) -> String {
    let back = match handoff {
        BrowserHandoff::DeepLink(url) => {
            format!("<a class=\"btn\" href=\"{url}\">Kembali ke kasir.mu / Return to App</a>")
        }
        BrowserHandoff::CloseWindow => String::new(),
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
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    // Length is not secret (the state length is fixed by construction), but
    // fold it into the accumulator so a truncated guess still walks the
    // longer input.
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

/// Decodes one query component: `%XX` escapes and `+` for space.
///
/// The values we expect are unreserved, but a decoder that does not decode is a bug
/// waiting for the first value that needs it — and the server escapes its reasons.
/// Works on bytes, so a stray non-ASCII sequence cannot panic on a char boundary.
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
            b'%' if i + 2 < bytes.len() => {
                if let (Some(high), Some(low)) = (nibble(bytes[i + 1]), nibble(bytes[i + 2])) {
                    out.push(high * 16 + low);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The reason as it may be shown to the wizard. The vocabulary is
/// the server's own tokens; the value on the wire is whatever
/// arrived. Echo only a token-shaped reason — anything else
/// (newlines, markup, a forged log line) is reported as unknown,
/// keeping the module invariant that the query is never reflected.
pub fn shown_reason(reason: &str) -> &str {
    if !reason.is_empty()
        && reason.len() <= 64
        && reason
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        reason
    } else {
        "unknown"
    }
}

/// Largest request line the callback listener will buffer. The real
/// redirect is `GET /?link_code=<code> HTTP/1.1` — well under a kilobyte;
/// 8 KiB leaves generous room for a long code while refusing a peer that
/// streams bytes with no newline.
pub const MAX_REQUEST_LINE_BYTES: u64 = 8 * 1024;

/// How long one callback connection may take to deliver its request line
/// (or accept the response) before it is dropped as a slowloris.
pub const CALLBACK_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Callback connections served at once. The browser needs one (plus a
/// favicon fetch); the cap bounds thread growth under a local flood.
pub const MAX_CONCURRENT_CALLBACK_CONNECTIONS: usize = 16;

/// Why a loopback bind must be refused before any socket is opened.
///
/// The bridge maps each arm onto its own `Invalid` door error with
/// [`LoopbackBindRefusal::message`] unchanged, so the refusal text a
/// shell surfaces is exactly what it was when the check lived there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopbackBindRefusal {
    /// An empty expected state is no state at all: a callback carrying
    /// `state=` would match it, and any local process that finds the
    /// port could inject a code.
    EmptyState,
    /// The listener accepts a credential over plain HTTP, so it must
    /// never be reachable off-host, whatever a caller passes.
    NonLoopback,
}

impl LoopbackBindRefusal {
    /// The exact refusal sentence for this arm.
    pub fn message(self) -> &'static str {
        match self {
            Self::EmptyState => "the device-link state must not be empty",
            Self::NonLoopback => "the device-link listener must bind loopback only",
        }
    }
}

/// Judges a proposed loopback bind: a non-empty expected state and a
/// loopback address, in that order, so an open door is refused for
/// the state reason even when the address is also wrong.
pub fn validate_loopback_bind(expected_state: &str, ip: IpAddr) -> Result<(), LoopbackBindRefusal> {
    if expected_state.is_empty() {
        return Err(LoopbackBindRefusal::EmptyState);
    }
    if !ip.is_loopback() {
        return Err(LoopbackBindRefusal::NonLoopback);
    }
    Ok(())
}

/// The `redirect_uri` to hand the licence server for a bound port.
///
/// The literal loopback address, not `localhost`: the server accepts
/// only the literal, and it is the form a hosts file or DNS cannot
/// re-point at another host.
pub fn redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// The wait's deadline, saturated instead of panicking:
/// `Instant::now() + timeout` overflows (and panics) for an absurd
/// caller-supplied duration, which through `spawn_blocking` would
/// kill the whole link flow. A year is effectively forever for a
/// sign-in redirect, and the per-connection io timeout still bounds
/// every served socket.
pub fn callback_deadline(timeout: Duration) -> Instant {
    callback_deadline_from(Instant::now(), timeout)
}

/// [`callback_deadline`] from a supplied start, so the saturation arm
/// is pinned without depending on when the test runs.
pub fn callback_deadline_from(now: Instant, timeout: Duration) -> Instant {
    now.checked_add(timeout)
        .unwrap_or_else(|| now + Duration::from_secs(365 * 24 * 60 * 60))
}

/// Whether an `accept` failure is a per-connection event rather than
/// a listener failure. A client that resets before its connection is
/// accepted (`ConnectionAborted`) or a signal interrupting the call
/// (`Interrupted`) says nothing about the listener's health, and
/// aborting the wait for either lets one junk connection kill a
/// sign-in the browser is about to complete. `WouldBlock` is the
/// non-blocking listener's ordinary no-connection-yet signal.
pub fn is_transient_accept_error(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::ConnectionAborted
    )
}

/// One connection's io timeout: the smaller of the wait's remaining
/// budget and [`CALLBACK_IO_TIMEOUT`], floored at a millisecond so a
/// nearly-expired wait still gives the socket a defined timeout
/// rather than the platform's zero-timeout meaning.
pub fn callback_io_timeout(remaining: Duration) -> Duration {
    remaining
        .min(CALLBACK_IO_TIMEOUT)
        .max(Duration::from_millis(1))
}

/// Whether a buffered request line exceeded the cap without ending:
/// exactly at the cap, or over it but newline-terminated, is a line
/// the parser may judge; over the cap with no newline is a peer
/// streaming bytes to grow the buffer.
pub fn request_line_too_long(request_line: &str) -> bool {
    request_line.len() as u64 > MAX_REQUEST_LINE_BYTES && !request_line.ends_with('\n')
}

/// The status and page one served request is answered with. The page
/// states the outcome it actually has: a failed flow gets its reason
/// and no "return to the app" line, because the app is about to say
/// the sign-in did not go through; a request that carried neither
/// parameter (the favicon fetch, a foreign state) is a bare 404.
pub fn callback_response(
    outcome: Option<&LinkCallback>,
    handoff: BrowserHandoff,
) -> (&'static str, String) {
    match outcome {
        Some(LinkCallback::Code(_)) => ("200 OK", success_page(handoff)),
        Some(LinkCallback::Error(reason)) => ("200 OK", failure_page(reason)),
        None => ("404 Not Found", String::new()),
    }
}

/// Frames one minimal HTTP/1.1 response, closing the connection.
/// `Content-Length` counts bytes, not characters, so a page carrying
/// multi-byte text is never truncated by its own header.
pub fn http_response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The code a completed callback carried, or the refusal sentence
/// the wizard explains. A failure the server reported through the
/// redirect is a refusal, never a code to spend, and the sentence
/// names only the [`shown_reason`] token: a crafted reason is
/// reported as unknown, never reflected.
pub fn callback_code(outcome: LinkCallback) -> Result<String, String> {
    match outcome {
        LinkCallback::Code(code) => Ok(code),
        LinkCallback::Error(reason) => Err(format!(
            "the sign-in was not completed ({})",
            shown_reason(&reason)
        )),
    }
}

/// Attempts the code exchange gets before its last failure is the
/// verdict: on mobile the OS network policy may take a moment to
/// restore outbound socket permissions after the browser round-trip,
/// so a first transport failure is not yet a verdict. A validation
/// refusal is terminal regardless — the spent code is not presented
/// again; that judgement stays with the caller, which owns the
/// error type.
pub const CONSUME_MAX_ATTEMPTS: u32 = 4;

/// The pause before the first exchange attempt, giving the operating
/// system a moment to transition the app window back to the
/// foreground and unfreeze network egress.
pub fn consume_settle_delay() -> Duration {
    Duration::from_millis(600)
}

/// The pause before exchange attempt `attempt` (1-based retries):
/// linear in the attempt, so a restoring network policy gets
/// progressively more room without stalling a dead one for long.
pub fn consume_retry_delay(attempt: u32) -> Duration {
    Duration::from_millis(600 * u64::from(attempt))
}

/// A tenant id as it may be judged: trimmed, with a blank or absent
/// value meaning "unnamed" rather than a tenant named spaces.
pub fn normalized_tenant(tenant: Option<&str>) -> Option<&str> {
    tenant.map(str::trim).filter(|t| !t.is_empty())
}

/// Whether a pre-session link reply may store its sync credential here.
///
/// A bound install accepts only its own tenant's credential (same-tenant
/// re-link after expiry stays possible); a foreign or unnamed tenant is
/// refused, because storing it would silently reassign the terminal —
/// and its sync stream — to another merchant. An unbound install accepts
/// its first link, including a local-provisioned install that has users
/// but no credential yet. Users plus a stored credential with NO recorded
/// binding cannot prove sameness, so that overwrite is refused too:
/// recovery from that state is an owner action, not a pre-session door.
pub fn link_store_refused(
    bound_tenant: Option<&str>,
    populated: bool,
    has_credential: bool,
    incoming_tenant: Option<&str>,
) -> bool {
    let incoming = normalized_tenant(incoming_tenant);
    match normalized_tenant(bound_tenant) {
        Some(bound) => incoming != Some(bound),
        None => populated && has_credential,
    }
}

/// The tenant binding a completed link proved and the caller should
/// record, if any: only an install with no recorded binding learns
/// one, and only from a named incoming tenant, so a later foreign
/// link is judged against it. A bound install keeps its binding; an
/// unnamed link records nothing.
pub fn tenant_binding_to_record<'a>(
    bound_tenant: Option<&str>,
    incoming_tenant: Option<&'a str>,
) -> Option<&'a str> {
    if normalized_tenant(bound_tenant).is_some() {
        return None;
    }
    normalized_tenant(incoming_tenant)
}

/// The exact refusal a foreign-tenant link earns at the door. The
/// bridge maps it onto its `PermissionDenied` arm unchanged.
pub const LINK_STORE_REFUSED_MESSAGE: &str = "this device is already linked to a different \
    account; unlinking or switching accounts requires the owner";

#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
