//! Unit tests for the loopback listener (super).

use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

/// The state every test flow expects the server to echo back.
const EXPECTED_STATE: &str = "expected-state-value";

/// Sends one request to the listener and returns the raw response.
fn send(port: u16, target: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let request =
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("write");
    let mut response = String::default();
    let _ = stream.read_to_string(&mut response);
    response
}

#[test]
fn parse_callback_target_reads_the_code_and_the_reason() {
    let cases: Vec<(&str, Option<LinkCallback>)> = vec![
        (
            "GET /?link_code=abc123&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Code("abc123".into())),
        ),
        (
            "GET /?link_error=access_denied&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Error("access_denied".into())),
        ),
        (
            "GET /cb?link_code=zzz&extra=1&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Code("zzz".into())),
        ),
        ("GET / HTTP/1.1", None),
        ("GET /favicon.ico HTTP/1.1", None),
        ("GET /?foo=bar HTTP/1.1", None),
        ("GET /?link_code= HTTP/1.1", None),
        ("", None),
    ];
    for (line, want) in cases {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            want,
            "for {line:?}"
        );
    }
}

#[test]
fn parse_prefers_the_code_and_decodes_components() {
    // A code wins: if the server handed one over, the flow succeeded even if a reason
    // tag rode along.
    assert_eq!(
        parse_callback_target(
            "GET /?link_error=busy&link_code=abc&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE,
        ),
        Some(LinkCallback::Code("abc".into()))
    );
    assert_eq!(
        parse_callback_target(
            "GET /?link_error=invalid+token&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE,
        ),
        Some(LinkCallback::Error("invalid token".into()))
    );
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=a%2Bb&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE,
        ),
        Some(LinkCallback::Code("a+b".into()))
    );
}

#[test]
fn decode_component_handles_escapes_and_never_panics() {
    assert_eq!(decode_component("%C3%A9"), "é");
    assert_eq!(decode_component("a+b"), "a b");
    // A malformed or truncated escape passes through rather than eating the value.
    assert_eq!(decode_component("%zz"), "%zz");
    assert_eq!(decode_component("%4"), "%4");
}

#[test]
fn bind_hands_out_a_loopback_uri_with_a_port() {
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let uri = listener.redirect_uri();
    assert!(
        uri.starts_with("http://127.0.0.1:"),
        "the server accepts only the literal loopback form: {uri}"
    );
    assert!(listener.port() > 0, "an ephemeral port must be reported");
}

#[test]
fn wait_for_callback_returns_the_code_and_answers_the_browser() {
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client =
        std::thread::spawn(move || send(port, "/?link_code=abc123&state=expected-state-value"));

    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");

    assert_eq!(outcome, LinkCallback::Code("abc123".into()));
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains("close this window"), "{response}");
    // The browser tab is the Rust side's only user-facing surface, so it carries both site
    // languages rather than whichever one a plumbed locale would have picked.
    assert!(
        response.contains("menutup jendela ini") && response.contains("lang=\"id\""),
        "{response}"
    );
}

#[test]
fn the_default_page_offers_no_navigation() {
    // The desktop shell registers no URL scheme, so a link or a meta refresh aimed at one is a
    // browser error page, not a handoff — this is the "Safari cannot open the page because the
    // address is invalid" bug, pinned from the served side.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client =
        std::thread::spawn(move || send(port, "/?link_code=abc123&state=expected-state-value"));

    listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");

    assert!(!response.contains("kasirmu://"), "{response}");
    assert!(!response.contains("http-equiv=\"refresh\""), "{response}");
    assert!(!response.contains("<a "), "{response}");
    assert!(response.contains("close this window"), "{response}");
}

#[test]
fn a_deep_link_handoff_puts_the_return_button_on_the_page() {
    let listener = LoopbackListener::bind_with_handoff(
        BrowserHandoff::DeepLink("kasirmu://return"),
        EXPECTED_STATE,
    )
    .expect("bind");
    let port = listener.port();
    let client =
        std::thread::spawn(move || send(port, "/?link_code=abc123&state=expected-state-value"));

    listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");

    assert!(response.contains("href=\"kasirmu://return\""), "{response}");
    // Only the button: a meta refresh would navigate the tab on its own, before the user has
    // read anything, which is the half that made the macOS tab unusable.
    assert!(!response.contains("http-equiv=\"refresh\""), "{response}");
}

#[test]
fn a_refused_flow_is_described_on_the_page() {
    // "You can close this window and return to the app" is a claim about the outcome. On a
    // refused link the app says the sign-in did not go through, so the tab must not say the
    // opposite — the admin address is the case the merchant actually hit.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client = std::thread::spawn(move || {
        send(
            port,
            "/?link_error=refused_reserved&state=expected-state-value",
        )
    });

    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");

    assert_eq!(outcome, LinkCallback::Error("refused_reserved".into()));
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(!response.contains("close this window"), "{response}");
    assert!(response.contains("administrator account"), "{response}");
    assert!(response.contains("lang=\"id\""), "{response}");
}

#[test]
fn an_unknown_reason_gets_a_generic_sentence_and_never_the_token() {
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client = std::thread::spawn(move || {
        send(
            port,
            "/?link_error=totally_made_up_reason&state=expected-state-value",
        )
    });

    listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");

    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(!response.contains("totally_made_up_reason"), "{response}");
    assert!(response.contains("Sign-in was not completed"), "{response}");
}

#[test]
fn a_favicon_request_does_not_end_the_wait() {
    // Browsers ask for /favicon.ico right after the redirect. Consuming the one-shot
    // accept on that request would strand the user at a blank page.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client = std::thread::spawn(move || {
        let icon = send(port, "/favicon.ico");
        std::thread::sleep(Duration::from_millis(80));
        let real = send(port, "/?link_code=late&state=expected-state-value");
        (icon, real)
    });

    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let (icon, real) = client.join().expect("client thread");

    assert_eq!(outcome, LinkCallback::Code("late".into()));
    assert!(icon.starts_with("HTTP/1.1 404"), "{icon}");
    assert!(real.starts_with("HTTP/1.1 200"), "{real}");
}

#[test]
fn wait_for_callback_gives_up_at_the_deadline() {
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let started = Instant::now();
    let outcome = listener.wait_for_callback(Duration::from_millis(120));
    assert!(
        matches!(outcome, Err(LoopbackError::Internal(ref m)) if m.contains("timed out")),
        "{outcome:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "must not overrun the deadline"
    );
}

#[test]
fn the_relay_page_never_reflects_the_query() {
    // Anything can navigate the user's browser to the loopback port; reflecting the query
    // would be script injection into a page they are looking at.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client = std::thread::spawn(move || {
        send(
            port,
            "/?link_error=%3Cscript%3Ealert(1)%3C/script%3E&state=expected-state-value",
        )
    });

    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");

    assert!(
        matches!(outcome, LinkCallback::Error(ref r) if r.contains("<script>")),
        "the reason is captured: {outcome:?}"
    );
    assert!(
        !response.contains("<script"),
        "the page must stay static: {response}"
    );
}

// ── the whole flow, with a stub licence server and a fake browser ─────

/// One canned response, chosen from the request the responder sees.
type Responder = Box<dyn Fn(usize, &str) -> (String, String) + Send>;

/// A stub licence server answering `count` requests, returning the raw requests it saw.
fn stub_server(
    count: usize,
    responder: Responder,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for i in 0..count {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.set_nonblocking(false).ok();
            let request = read_request(&mut stream);
            let (status, body) = responder(i, &request);
            let response = format!(
                "{status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            seen.push(request);
        }
        seen
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

/// Reads a full request: headers plus the declared body length.
fn read_request(stream: &mut TcpStream) -> String {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let read = stream.read(&mut chunk).unwrap_or(0);
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&buffer);
        if let Some(headers_end) = text.find("\r\n\r\n") {
            let declared = text[..headers_end]
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if buffer.len() >= headers_end + 4 + declared {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buffer).to_string()
}

/// Best-effort `"field":"value"` read from a request body — enough for a stub.
fn field(request: &str, name: &str) -> String {
    let needle = format!("\"{name}\":\"");
    match request.find(&needle) {
        Some(at) => {
            let rest = &request[at + needle.len()..];
            rest[..rest.find('"').unwrap_or(0)].to_string()
        }
        None => String::default(),
    }
}

/// The stub licence server’s pending flows, keyed by state: the
/// loopback port each attempt’s callback must land on. The real
/// server keeps exactly this record (`desktopLinkPending.redirectURI`
/// in apps/license-server/desktop_link_google.go) because the consent
/// URL itself names only Google and the licence callback — the
/// loopback target never travels to Google, so a fake browser cannot
/// read it out of the consent URL. Keyed by the per-attempt state, so
/// parallel tests cannot cross wires.
static PENDING_LOOPBACK: std::sync::Mutex<std::collections::BTreeMap<String, u16>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The start leg of a stub licence server, minting the consent URL
/// exactly as the producer does (`oauthAuthorizeURL` in
/// apps/license-server/web_oauth_google.go, called from
/// desktop_link_google.go with this attempt’s state and the S256 of
/// its verifier): Google’s endpoint, identity-only scope, explicit
/// account choice, and a redirect back to the licence callback —
/// never the loopback, which is recorded server-side instead. The
/// client refuses any other shape before a browser opens, so a stub
/// that echoes the loopback into the URL tests a flow production
/// would refuse.
fn producer_start_response(request: &str) -> (String, String) {
    let state = field(request, "state");
    let verifier = field(request, "code_verifier");
    let redirect = field(request, "redirect_uri");
    let port: u16 = redirect
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.parse().ok())
        .unwrap_or_else(|| panic!("the start leg must name the loopback redirect: {redirect}"));
    PENDING_LOOPBACK
        .lock()
        .expect("pending lock")
        .insert(state.clone(), port);
    let challenge = kasirmu_core::desktop_link::pkce_challenge(&verifier);
    (
        ok_status(),
        format!(
            "{{\"authorizeUrl\":\"https://accounts.google.com/o/oauth2/v2/auth?client_id=client-1&redirect_uri=https%3A%2F%2Flicense.example%2Fapi%2Fv1%2Fdesktop%2Flink%2Fgoogle%2Fcallback&response_type=code&scope=openid+email+profile&state={state}&code_challenge={challenge}&code_challenge_method=S256&prompt=select_account\"}}"
        ),
    )
}

/// Plays the browser plus Google plus the licence callback: reads the
/// attempt’s state out of the consent URL, then lands the callback
/// on the loopback the stub server recorded for that state, echoing
/// the state as the real redirect does.
fn fake_browser(url: &str, target: &str) {
    let state: String = url
        .split("state=")
        .nth(1)
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect()
        })
        .filter(|state: &String| !state.is_empty())
        .unwrap_or_else(|| panic!("the consent URL must carry the attempt state: {url}"));
    let port = PENDING_LOOPBACK
        .lock()
        .expect("pending lock")
        .remove(&state)
        .unwrap_or_else(|| panic!("no pending loopback recorded for this attempt: {url}"));
    let target = format!("{target}&state={state}");
    std::thread::spawn(move || send(port, &target));
}

fn ok_status() -> String {
    "HTTP/1.1 200 OK".to_string()
}

#[tokio::test]
async fn link_device_walks_bind_start_redirect_consume() {
    let (stub, server) = stub_server(
        2,
        Box::new(|i, request| {
            if i == 0 {
                producer_start_response(request)
            } else {
                (
                    ok_status(),
                    r#"{"tenantId":"t-1","provider":"google","email":"owner@example.com"}"#
                        .to_string(),
                )
            }
        }),
    );

    let account = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::DeepLink("kasirmu://return"),
        |url: String| {
            fake_browser(&url, "/?link_code=code-1");
            async { Ok(()) }
        },
    )
    .await
    .expect("a completed link");
    let seen = server.join().expect("stub thread");

    assert_eq!(account.tenant_id, "t-1");
    assert_eq!(account.email, "owner@example.com");
    assert!(
        seen[0].starts_with(&format!(
            "POST {} ",
            kasirmu_core::desktop_link::LINK_START_PATH
        )),
        "{}",
        seen[0]
    );
    assert!(
        seen[1].starts_with(&format!(
            "POST {} ",
            kasirmu_core::desktop_link::LINK_CONSUME_PATH
        )),
        "{}",
        seen[1]
    );
    // The code the browser carried is what the second call spends, and the device is
    // named on both calls so the server can bind the code to it.
    assert!(seen[1].contains(r#""link_code":"code-1""#), "{}", seen[1]);
    assert!(seen[1].contains(r#""machine_id":"mach-1""#), "{}", seen[1]);
    // The verifier goes to the server, never to the browser.
    assert!(
        !seen[0].contains(&field(&seen[1], "link_code")),
        "nonsense guard"
    );
}

#[tokio::test]
async fn link_device_reports_a_refused_flow_as_invalid() {
    let (stub, server) = stub_server(1, Box::new(|_, request| producer_start_response(request)));

    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_error=access_denied");
            async { Ok(()) }
        },
    )
    .await;
    server.join().expect("stub thread");

    match outcome {
        Err(BridgeError::Invalid(message)) => {
            assert!(message.contains("access_denied"), "{message}");
        }
        other => panic!("a declined consent must be an Invalid error, got {other:?}"),
    }
}

#[tokio::test]
async fn link_device_gives_up_when_the_browser_never_returns() {
    let (stub, server) = stub_server(1, Box::new(|_, request| producer_start_response(request)));

    let started = Instant::now();
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_millis(150),
        BrowserHandoff::CloseWindow,
        |_| async { Ok(()) },
    )
    .await;
    server.join().expect("stub thread");

    assert!(
        matches!(outcome, Err(BridgeError::Internal(ref m)) if m.contains("timed out")),
        "{outcome:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "must not overrun the timeout"
    );
}

#[tokio::test]
async fn link_device_propagates_an_opener_failure() {
    let (stub, server) = stub_server(1, Box::new(|_, request| producer_start_response(request)));

    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |_| async { Err(BridgeError::Internal("no browser available".to_string())) },
    )
    .await;
    server.join().expect("stub thread");

    assert!(
        matches!(outcome, Err(BridgeError::Internal(ref m)) if m.contains("no browser")),
        "{outcome:?}"
    );
}

// ── Slice 14 doors ──────────────────────────────────────────────────

#[test]
fn slice14_failure_sentences_cover_every_reason_token() {
    for token in [
        "refused_reserved",
        "refused_unverified",
        "refused_mismatch",
        "conflict",
        "access_denied",
        "invalid_token",
        "exchange_failed",
        "busy",
        "server_error",
        "timeout",
        "something_unknown",
    ] {
        let page = failure_page(token);
        assert!(page.contains("Sign-in was not completed"), "{token}");
        assert!(!page.contains(token), "token must never reflect: {token}");
    }
    assert!(success_page(BrowserHandoff::CloseWindow).contains("close this window"));
    assert!(!success_page(BrowserHandoff::CloseWindow).contains("kasirmu://"));
    assert!(
        success_page(BrowserHandoff::DeepLink("kasirmu://return")).contains("kasirmu://return")
    );
}

#[test]
fn slice14_parse_callback_target_edges() {
    assert_eq!(parse_callback_target("", EXPECTED_STATE), None);
    assert_eq!(
        parse_callback_target("GET /favicon.ico HTTP/1.1", EXPECTED_STATE),
        None
    );
    assert_eq!(
        parse_callback_target("GET /?link_code= HTTP/1.1", EXPECTED_STATE),
        None
    );
    assert_eq!(
        parse_callback_target("GET /?link_error= HTTP/1.1", EXPECTED_STATE),
        None
    );
    assert_eq!(
        parse_callback_target(
            "GET /?other=1&link_error=busy&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE,
        ),
        Some(LinkCallback::Error("busy".into()))
    );
    assert_eq!(
        parse_callback_target(
            "GET /?link_error=busy&link_code=abc&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE,
        ),
        Some(LinkCallback::Code("abc".into()))
    );
    // A code or reason without this flow's state is an injection, not a
    // callback: foreign, missing and duplicated states all refuse.
    for line in [
        "GET /?link_code=abc&state=foreign-state-value HTTP/1.1",
        "GET /?link_error=busy&state=foreign-state-value HTTP/1.1",
        "GET /?link_code=abc HTTP/1.1",
        "GET /?link_error=busy HTTP/1.1",
        "GET /?link_code=abc&state=expected-state-value&state=expected-state-value HTTP/1.1",
        "GET /?link_code=abc&state=expected-state-value&state=foreign-state-value HTTP/1.1",
    ] {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            None,
            "for {line:?}"
        );
    }
    assert_eq!(decode_component("%zz%2"), "%zz%2");
    assert_eq!(decode_component("a+b%20c"), "a b c");
}

#[tokio::test]
async fn slice14_link_device_start_failure_never_opens_browser() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let opened = Arc::new(AtomicBool::new(false));
    let flag = opened.clone();
    let result = link_device(
        "http://127.0.0.1:1",
        "key",
        "machine-1",
        std::time::Duration::from_millis(50),
        BrowserHandoff::CloseWindow,
        move |_url| {
            let flag = flag.clone();
            async move {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            }
        },
    )
    .await;
    assert!(result.is_err());
    assert!(!opened.load(Ordering::SeqCst));
}

#[test]
fn a_slow_partial_request_does_not_starve_the_real_callback() {
    // Slowloris on the loopback door: one local connection that sends half a
    // request line and then goes silent must not hold the one-shot wait
    // hostage past its deadline, and must not delay the browser's real
    // redirect arriving behind it.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let (tx, rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let _ = tx.send(listener.wait_for_callback(Duration::from_secs(10)));
    });
    let mut slow = TcpStream::connect(("127.0.0.1", port)).expect("slow connect");
    slow.write_all(b"GET /?link_code=partial")
        .expect("slow write");
    std::thread::sleep(Duration::from_millis(150));
    let browser =
        std::thread::spawn(move || send(port, "/?link_code=real&state=expected-state-value"));
    let outcome = rx.recv_timeout(Duration::from_secs(3));
    // Cleanup either way so a failing (serial) implementation unblocks.
    drop(slow);
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(e) => {
            let _ = rx.recv_timeout(Duration::from_secs(3));
            let _ = waiter.join();
            let _ = browser.join();
            panic!("real callback starved behind a slow partial request: {e}");
        }
    };
    assert_eq!(
        outcome.expect("callback"),
        LinkCallback::Code("real".into())
    );
    let _ = waiter.join();
    let response = browser.join().expect("browser thread");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
}

#[test]
fn an_over_long_request_line_is_refused_without_a_newline() {
    // The request line must be capped: a peer streaming bytes with no
    // newline must be cut off (response or close) once past the cap, not
    // buffered without bound while the wait's deadline is ignored.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let (tx, rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let _ = tx.send(listener.wait_for_callback(Duration::from_secs(10)));
    });
    let mut flood = TcpStream::connect(("127.0.0.1", port)).expect("flood connect");
    flood
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    let chunk = vec![b'x'; 64 * 1024];
    let _ = flood.write_all(&chunk);
    let mut buf = [0u8; 512];
    let refused = match flood.read(&mut buf) {
        Ok(0) => true,
        Ok(n) => String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 4"),
        Err(_) => false,
    };
    drop(flood);
    if !refused {
        // Unblock a serial implementation, then report the failure.
        let _ = send(port, "/?link_code=cleanup&state=expected-state-value");
        let _ = rx.recv_timeout(Duration::from_secs(3));
        let _ = waiter.join();
        panic!("over-long request line was buffered instead of refused");
    }
    // The wait survives the refused connection and still takes the callback.
    let browser = std::thread::spawn(move || {
        send(port, "/?link_code=after-flood&state=expected-state-value")
    });
    let outcome = rx
        .recv_timeout(Duration::from_secs(3))
        .expect("wait must survive a refused connection")
        .expect("callback");
    assert_eq!(outcome, LinkCallback::Code("after-flood".into()));
    let _ = waiter.join();
    let _ = browser.join();
}

#[test]
fn a_foreign_state_callback_does_not_end_the_wait() {
    // Any local process can find the ephemeral port and inject a callback.
    // Only the licence server knows this flow's state, so a code/error
    // carrying a foreign (or missing) state must be refused and the wait
    // must continue until the genuine redirect arrives.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client = std::thread::spawn(move || {
        let foreign_error = send(port, "/?link_error=access_denied&state=foreign-state-value");
        let foreign_code = send(port, "/?link_code=stolen&state=foreign-state-value");
        let missing = send(port, "/?link_code=stolen");
        std::thread::sleep(Duration::from_millis(80));
        let real = send(port, "/?link_code=real-code&state=expected-state-value");
        (foreign_error, foreign_code, missing, real)
    });

    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let (foreign_error, foreign_code, missing, real) = client.join().expect("client thread");

    assert_eq!(outcome, LinkCallback::Code("real-code".into()));
    assert!(foreign_error.starts_with("HTTP/1.1 404"), "{foreign_error}");
    assert!(foreign_code.starts_with("HTTP/1.1 404"), "{foreign_code}");
    assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
    assert!(real.starts_with("HTTP/1.1 200"), "{real}");
}

// ── Slice 22d: desktop-link doors ───────────────────────────────────

/// The start leg of a stub licence server: the producer-shaped
/// consent URL, so `fake_browser` can complete the callback.
fn s22d_start_response(request: &str) -> (String, String) {
    producer_start_response(request)
}

fn s22d_account_body() -> String {
    r#"{"tenantId":"t-1","provider":"google","email":"owner@example.com"}"#.to_string()
}

#[test]
fn slice22d_bind_refuses_empty_state_and_uri_port_agree() {
    // The state is the only thing separating the licence server's
    // redirect from any local process that finds the port. An empty
    // expected state is no state at all — `state=` would match it — so
    // the constructor must refuse it rather than bind an open door.
    assert!(
        matches!(LoopbackListener::bind(""), Err(LoopbackError::Invalid(_))),
        "an empty expected state must refuse to bind"
    );
    assert!(matches!(
        LoopbackListener::bind_with_handoff(BrowserHandoff::CloseWindow, ""),
        Err(LoopbackError::Invalid(_))
    ));
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    assert_eq!(
        listener.redirect_uri(),
        format!("http://127.0.0.1:{}", listener.port()),
        "the redirect URI must name the port actually bound"
    );
}

#[tokio::test]
async fn slice22d_consume_validation_is_not_retried() {
    // A 400 from consume is the server saying the code is spent/expired:
    // retrying cannot revive it, so exactly one consume request is made
    // and the refusal surfaces as a validation, not a transport error.
    let (stub, server) = stub_server(
        2,
        Box::new(|i, request| {
            if i == 0 {
                s22d_start_response(request)
            } else {
                (
                    "HTTP/1.1 400 Bad Request".to_string(),
                    "code spent".to_string(),
                )
            }
        }),
    );
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_code=code-1");
            async { Ok(()) }
        },
    )
    .await;
    let seen = server.join().expect("stub thread");
    assert_eq!(seen.len(), 2, "start + exactly one consume, no retry");
    match outcome {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation));
            assert!(message.contains("code spent"), "{message}");
        }
        other => panic!("a spent code must be a validation refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn slice22d_consume_transient_failure_retries_then_succeeds() {
    // A 500 is transport-shaped (on mobile, egress may still be frozen
    // when the browser hands back): the flow retries and the second
    // consume lands the account.
    let (stub, server) = stub_server(
        3,
        Box::new(|i, request| match i {
            0 => s22d_start_response(request),
            1 => (
                "HTTP/1.1 500 Internal Server Error".to_string(),
                "boom".to_string(),
            ),
            _ => (ok_status(), s22d_account_body()),
        }),
    );
    let account = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_code=code-1");
            async { Ok(()) }
        },
    )
    .await
    .expect("a transient consume failure must be retried to success");
    let seen = server.join().expect("stub thread");
    assert_eq!(account.tenant_id, "t-1");
    assert_eq!(seen.len(), 3, "start + failed consume + retried consume");
    assert!(
        seen[1].contains(r#""link_code":"code-1""#) && seen[2].contains(r#""link_code":"code-1""#),
        "the same code is presented on the retry"
    );
}

#[tokio::test]
async fn slice22d_consume_exhausts_retries_and_reports_last_failure() {
    // Persistent 500s: four consume attempts in total, then the last
    // failure surfaces — the flow neither loops forever nor swallows it.
    let (stub, server) = stub_server(
        5,
        Box::new(|i, request| {
            if i == 0 {
                s22d_start_response(request)
            } else {
                (
                    "HTTP/1.1 500 Internal Server Error".to_string(),
                    "boom".to_string(),
                )
            }
        }),
    );
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_code=code-1");
            async { Ok(()) }
        },
    )
    .await;
    let seen = server.join().expect("stub thread");
    assert_eq!(seen.len(), 5, "start + four consume attempts");
    match outcome {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(matches!(sub_kind, kasirmu_core::CoreErrorKind::Internal));
            assert!(message.contains("500"), "{message}");
        }
        other => panic!("exhausted retries must report the failure, got {other:?}"),
    }
}

#[test]
fn slice22d_capacity_cap_closes_excess_and_wait_survives() {
    // Sixteen slow connections fill the serving cap; the next connection
    // is closed unserved instead of growing threads without bound, and
    // once the slow peers go away the genuine callback still lands.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let (tx, rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let _ = tx.send(listener.wait_for_callback(Duration::from_secs(10)));
    });
    let mut slow: Vec<TcpStream> = (0..MAX_CONCURRENT_CALLBACK_CONNECTIONS)
        .map(|_| {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("slow connect");
            stream
                .write_all(b"GET /?link_code=partial")
                .expect("slow write");
            stream
        })
        .collect();
    // Let the accept loop take every slow connection before probing.
    std::thread::sleep(Duration::from_millis(600));
    let mut excess = TcpStream::connect(("127.0.0.1", port)).expect("excess connect");
    excess
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    let _ = excess.write_all(
        format!(
            "GET /?link_code=excess&state={EXPECTED_STATE} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
        )
        .as_bytes(),
    );
    let mut buf = String::default();
    let _ = excess.read_to_string(&mut buf);
    assert!(
        !buf.contains("200"),
        "the excess connection must be closed unserved, got: {buf:?}"
    );
    drop(excess);
    // Release the slow peers; their serve threads exit and free the cap.
    slow.clear();
    std::thread::sleep(Duration::from_millis(300));
    let browser =
        std::thread::spawn(move || send(port, "/?link_code=real&state=expected-state-value"));
    let outcome = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the wait must survive the flood")
        .expect("callback");
    assert_eq!(outcome, LinkCallback::Code("real".into()));
    let _ = waiter.join();
    let response = browser.join().expect("browser thread");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
}

#[test]
fn slice22d_failure_sentences_are_distinct_and_bilingual() {
    // Each reason token gets its own sentence pair; swapping two would
    // tell the merchant the wrong remedy. Pin a key phrase per token in
    // both languages, plus the shared pairs and the generic fallback.
    let cases = [
        (
            "refused_reserved",
            "administrator account",
            "administrator server",
        ),
        (
            "refused_unverified",
            "has not confirmed",
            "belum mengonfirmasi",
        ),
        (
            "refused_mismatch",
            "does not belong",
            "bukan milik organisasi",
        ),
        ("conflict", "already linked", "sudah tertaut"),
        ("access_denied", "was cancelled", "dibatalkan"),
        (
            "invalid_token",
            "could not be verified",
            "tidak dapat diverifikasi",
        ),
        ("busy", "already in progress", "sedang berjalan"),
        (
            "server_error",
            "could not finish",
            "tidak dapat menyelesaikan",
        ),
    ];
    for (token, en, id) in cases {
        let page = failure_page(token);
        assert!(
            page.contains(en),
            "{token}: English sentence missing: {page}"
        );
        assert!(
            page.contains(id),
            "{token}: Indonesian sentence missing: {page}"
        );
        assert!(!page.contains(token), "{token} must never reflect");
    }
    assert_eq!(
        failure_sentences("invalid_token"),
        failure_sentences("exchange_failed"),
        "the two verification tokens share one sentence"
    );
    assert_eq!(
        failure_sentences("server_error"),
        failure_sentences("timeout"),
        "the two server tokens share one sentence"
    );
    let generic = failure_page("totally_made_up");
    assert!(generic.contains("Close this window and try again in the app."));
    assert!(generic.contains("Tutup jendela ini dan coba lagi di aplikasi."));
}

#[test]
fn slice22d_parse_and_decode_edges() {
    // A pair without '=' is not a parameter; an empty code does not
    // shadow a later real one; the state may arrive percent-encoded.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        None
    );
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=&link_code=real&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("real".into()))
    );
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=abc&state=%65xpected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("abc".into())),
        "the state is decoded before comparison"
    );
    // An empty state value is a state — and it is not this flow's.
    assert_eq!(
        parse_callback_target("GET /?link_code=abc&state= HTTP/1.1", EXPECTED_STATE),
        None
    );
    // '=' inside a value belongs to the value.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=a=b=c&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("a=b=c".into()))
    );
    // Lowercase hex escapes decode; invalid UTF-8 lossy-replaces instead
    // of panicking; a trailing '%' passes through.
    assert_eq!(decode_component("%2b%2f"), "+/");
    assert_eq!(decode_component("%ff"), "\u{fffd}");
    assert_eq!(decode_component("100%"), "100%");
    assert_eq!(decode_component(""), "");

    assert!(constant_time_eq(b"", b""));
    assert!(constant_time_eq(b"state", b"state"));
    assert!(!constant_time_eq(b"state", b"statf"));
    assert!(!constant_time_eq(b"state", b"stat"));
    assert!(!constant_time_eq(b"stat", b"state"));
    assert!(!constant_time_eq(b"", b"x"));
}

#[test]
fn slice22d_serve_and_write_response_doors() {
    // serve() directly: an empty request and a garbage line are answered
    // 404 and yield no outcome; a genuine callback yields its code with
    // the success page.
    fn serve_once(request: Option<&str>) -> (Option<LinkCallback>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        if let Some(request) = request {
            client.write_all(request.as_bytes()).expect("write");
        }
        client
            .shutdown(std::net::Shutdown::Write)
            .expect("shutdown write");
        let (server, _) = listener.accept().expect("accept");
        let outcome = serve(
            server,
            BrowserHandoff::CloseWindow,
            Duration::from_secs(5),
            EXPECTED_STATE,
        );
        let mut response = String::default();
        let _ = client.read_to_string(&mut response);
        (outcome, response)
    }
    let (outcome, response) = serve_once(None);
    assert_eq!(outcome, None);
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    let (outcome, response) = serve_once(Some("garbage\r\n\r\n"));
    assert_eq!(outcome, None);
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    let (outcome, response) = serve_once(Some(
        "GET /?link_code=abc&state=expected-state-value HTTP/1.1\r\nHost: x\r\n\r\n",
    ));
    assert_eq!(outcome, Some(LinkCallback::Code("abc".into())));
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(
        response.contains(&format!(
            "Content-Length: {}",
            response.split("\r\n\r\n").nth(1).unwrap().len()
        )),
        "the declared length must match the body: {response}"
    );

    // write_response to a stream whose write side is shut down faults as
    // Internal instead of pretending the browser was answered.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let _client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let (mut server, _) = listener.accept().expect("accept");
    server
        .shutdown(std::net::Shutdown::Write)
        .expect("shutdown write");
    match write_response(&mut server, "200 OK", "body") {
        Err(LoopbackError::Internal(msg)) => assert!(msg.contains("loopback response"), "{msg}"),
        other => panic!("a dead stream must fault, got {other:?}"),
    }
}

#[test]
fn slice22d_zero_timeout_and_failure_handoff_page() {
    // A zero timeout is already expired: the wait refuses immediately
    // rather than accepting a callback outside its window.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let started = Instant::now();
    let outcome = listener.wait_for_callback(Duration::ZERO);
    assert!(
        matches!(outcome, Err(LoopbackError::Internal(ref m)) if m.contains("timed out")),
        "{outcome:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));

    // Even with a deep-link handoff, a failed flow's page offers no
    // return button: the app is about to say the sign-in did not happen.
    let listener = LoopbackListener::bind_with_handoff(
        BrowserHandoff::DeepLink("kasirmu://return"),
        EXPECTED_STATE,
    )
    .expect("bind");
    let port = listener.port();
    let client =
        std::thread::spawn(move || send(port, "/?link_error=busy&state=expected-state-value"));
    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let response = client.join().expect("client thread");
    assert_eq!(outcome, LinkCallback::Error("busy".into()));
    assert!(!response.contains("kasirmu://"), "{response}");
    assert!(response.contains("already in progress"), "{response}");
}

// ── Slice 26b: desktop-link doors ───────────────────────────────────

#[test]
fn slice26b_parse_refuses_duplicated_code_and_reason() {
    // A duplicated `state` is refused because it is ambiguous which
    // value the server meant; a duplicated code or reason is the same
    // ambiguity one parameter over. Last-wins would let whoever can
    // append a second parameter choose which code the flow spends.
    for line in [
        "GET /?link_code=first&link_code=second&state=expected-state-value HTTP/1.1",
        "GET /?link_code=same&link_code=same&state=expected-state-value HTTP/1.1",
        "GET /?link_error=busy&link_error=conflict&state=expected-state-value HTTP/1.1",
        "GET /?link_error=busy&link_error=busy&state=expected-state-value HTTP/1.1",
    ] {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            None,
            "for {line:?}"
        );
    }
    // An empty twin is not ambiguity: it carries no value to choose
    // between, so the one real value still lands (either order).
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=real&link_code=&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("real".into()))
    );
    assert_eq!(
        parse_callback_target(
            "GET /?link_error=&link_error=busy&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Error("busy".into()))
    );
    // Empty code beside a real reason is a failed flow, not a code.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=&link_error=busy&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Error("busy".into()))
    );
}

#[test]
fn slice26b_parse_accepts_only_a_get_redirect() {
    // The licence server answers with a 302 the browser follows as a
    // GET. Any other method on the loopback port is some other local
    // process talking, and it does not get to end the wait even if it
    // somehow learned the state.
    for line in [
        "POST /?link_code=abc&state=expected-state-value HTTP/1.1",
        "HEAD /?link_code=abc&state=expected-state-value HTTP/1.1",
        "PUT /?link_error=busy&state=expected-state-value HTTP/1.1",
        "get /?link_code=abc&state=expected-state-value HTTP/1.1",
        "XYZ /?link_code=abc&state=expected-state-value HTTP/1.1",
    ] {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            None,
            "for {line:?}"
        );
    }
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=abc&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("abc".into()))
    );
}

#[test]
fn slice26b_parse_query_shape_edges() {
    // Keys are matched as sent: the server emits plain keys, so a
    // percent-encoded key is a different (unknown) parameter, not the
    // code in disguise.
    assert_eq!(
        parse_callback_target(
            "GET /?link%5Fcode=abc&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        None
    );
    // `;` is not a separator here: the state value swallows the rest
    // and no longer equals this flow's, so the callback refuses.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=abc;state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        None
    );
    // A fragment is never sent by a browser; glued onto the state it
    // makes the state foreign.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=abc&state=expected-state-value#frag HTTP/1.1",
            EXPECTED_STATE
        ),
        None
    );
    // Absolute-form targets (a proxy-shaped request line) still carry
    // the same query and are read the same way.
    assert_eq!(
        parse_callback_target(
            "GET http://127.0.0.1/?link_code=abc&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("abc".into()))
    );
    // `+` in the state decodes to a space, so a state whose literal
    // text contains `+` only matches percent-encoded — the form
    // encoding the server actually emits.
    assert_eq!(
        parse_callback_target("GET /?link_code=abc&state=a+b HTTP/1.1", "a b"),
        Some(LinkCallback::Code("abc".into()))
    );
    assert_eq!(
        parse_callback_target("GET /?link_code=abc&state=a+b HTTP/1.1", "a+b"),
        None
    );
    assert_eq!(
        parse_callback_target("GET /?link_code=abc&state=a%2Bb HTTP/1.1", "a+b"),
        Some(LinkCallback::Code("abc".into()))
    );
}

#[test]
fn slice26b_decode_component_malformed_escapes() {
    // A `%` that does not start a valid escape is data and passes
    // through; the byte after it is then read on its own merits.
    assert_eq!(decode_component("%%32"), "%2");
    assert_eq!(decode_component("%2G"), "%2G");
    assert_eq!(decode_component("%G2"), "%G2");
    assert_eq!(decode_component("%u1234"), "%u1234");
    assert_eq!(decode_component("trailing+"), "trailing ");
    assert_eq!(decode_component("%0a%0D"), "\n\r");
}

/// Serve one raw request through `serve` and return outcome + response.
fn s26b_serve_once(request: &[u8]) -> (Option<LinkCallback>, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    client.write_all(request).expect("write");
    client
        .shutdown(std::net::Shutdown::Write)
        .expect("shutdown write");
    let (server, _) = listener.accept().expect("accept");
    let outcome = serve(
        server,
        BrowserHandoff::CloseWindow,
        Duration::from_secs(5),
        EXPECTED_STATE,
    );
    let mut response = String::default();
    let _ = client.read_to_string(&mut response);
    (outcome, response)
}

#[test]
fn slice26b_serve_request_line_cap_boundary() {
    // The cap is on the buffered line: a line that fits (newline
    // included) is parsed, one byte past it is refused 414 without
    // the outcome being read out of a truncated request.
    let prefix = "GET /?link_code=abc&state=expected-state-value&pad=";
    let suffix = " HTTP/1.1\r\n";
    let pad_to = |total: usize| -> Vec<u8> {
        let pad = total - prefix.len() - suffix.len();
        format!("{prefix}{}{suffix}", "x".repeat(pad)).into_bytes()
    };
    let (outcome, response) = s26b_serve_once(&pad_to(MAX_REQUEST_LINE_BYTES as usize));
    assert_eq!(outcome, Some(LinkCallback::Code("abc".into())));
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    // One byte past the cap is still the newline's own byte: the line
    // is complete, so it parses rather than refusing a whole request.
    let (outcome, response) = s26b_serve_once(&pad_to(MAX_REQUEST_LINE_BYTES as usize + 1));
    assert_eq!(outcome, Some(LinkCallback::Code("abc".into())));
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    let (outcome, response) = s26b_serve_once(&pad_to(MAX_REQUEST_LINE_BYTES as usize + 2));
    assert_eq!(outcome, None, "an over-cap line yields no outcome");
    assert!(
        response.starts_with("HTTP/1.1 414"),
        "an over-cap line is refused, got: {response}"
    );
}

#[test]
fn slice26b_serve_invalid_utf8_and_vanished_browser() {
    // Non-UTF-8 junk on the port is a 404 and no outcome; it must not
    // panic the serve thread or end the wait (the listener-level
    // survival is pinned by the favicon/foreign-state tests).
    let (outcome, response) = s26b_serve_once(&[0xff, 0xfe, b'\r', b'\n', b'\r', b'\n']);
    assert_eq!(outcome, None);
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");

    // A browser that delivers the callback and vanishes before reading
    // the page must not lose the code it already handed over.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    {
        let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        client
            .write_all(
                b"GET /?link_code=abc&state=expected-state-value HTTP/1.1\r\nHost: x\r\n\r\n",
            )
            .expect("write");
        // Drop without reading: the response write races a dead peer.
    }
    let (server, _) = listener.accept().expect("accept");
    let outcome = serve(
        server,
        BrowserHandoff::CloseWindow,
        Duration::from_secs(5),
        EXPECTED_STATE,
    );
    assert_eq!(outcome, Some(LinkCallback::Code("abc".into())));
}

#[test]
fn slice26b_first_terminal_callback_wins() {
    // The wait is one-shot: the first genuine outcome ends it. A
    // second callback arriving afterwards cannot rewrite a failure
    // into a success (or the reverse) for the wizard.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client = std::thread::spawn(move || {
        let first = send(
            port,
            "/?link_error=access_denied&state=expected-state-value",
        );
        // The listener is gone after the first outcome; this may be
        // refused or reset, and either is fine — it must not land.
        let second = std::panic::catch_unwind(move || {
            send(port, "/?link_code=late&state=expected-state-value")
        });
        (first, second)
    });
    let outcome = listener
        .wait_for_callback(Duration::from_secs(5))
        .expect("callback");
    let (first, _second) = client.join().expect("client thread");
    assert_eq!(outcome, LinkCallback::Error("access_denied".into()));
    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
}

#[tokio::test]
async fn slice26b_link_device_never_reflects_a_crafted_reason() {
    // The module invariant is that the query is never reflected. A
    // reason is server vocabulary, but the value on the wire is
    // whatever arrived: a crafted one carrying newlines must not be
    // echoed into the error the wizard shows (and logs), or the
    // loopback port becomes a log-forging door.
    let (stub, server) = stub_server(1, Box::new(|_, request| s22d_start_response(request)));
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_error=forged%0A2026-01-01%20ERROR%20pwned");
            async { Ok(()) }
        },
    )
    .await;
    server.join().expect("stub thread");
    match outcome {
        Err(BridgeError::Invalid(message)) => {
            assert!(
                !message.contains("forged") && !message.contains("pwned"),
                "a crafted reason must not reflect: {message:?}"
            );
            assert!(!message.contains('\n'), "{message:?}");
            assert!(message.contains("not completed"), "{message}");
        }
        other => panic!("a refused flow must be Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn slice26b_link_device_consume_rate_limit_is_not_retried() {
    // 429 is the server asking for less traffic: retrying the consume
    // three more times is the opposite of the answer, so it surfaces
    // at once as a validation like the spent-code 400.
    let (stub, server) = stub_server(
        2,
        Box::new(|i, request| {
            if i == 0 {
                s22d_start_response(request)
            } else {
                (
                    "HTTP/1.1 429 Too Many Requests".to_string(),
                    "slow down".to_string(),
                )
            }
        }),
    );
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_code=code-1");
            async { Ok(()) }
        },
    )
    .await;
    let seen = server.join().expect("stub thread");
    assert_eq!(seen.len(), 2, "start + exactly one consume, no retry");
    match outcome {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation));
            assert!(message.contains("slow down"), "{message}");
        }
        other => panic!("a rate limit must surface as validation, got {other:?}"),
    }
}

#[tokio::test]
async fn slice26b_link_device_pre_activation_and_code_escaping() {
    // An empty api key is the pre-activation door: both legs declare
    // `pre_activation` and send no bearer credential. The code the
    // browser carried is JSON-escaped on the consume leg, so a quote
    // decoded out of the callback cannot break the request body.
    let (stub, server) = stub_server(
        2,
        Box::new(|i, request| {
            if i == 0 {
                s22d_start_response(request)
            } else {
                (ok_status(), s22d_account_body())
            }
        }),
    );
    let account = link_device(
        &stub,
        "",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_code=a%22b%5Cc");
            async { Ok(()) }
        },
    )
    .await
    .expect("a completed pre-activation link");
    let seen = server.join().expect("stub thread");
    assert_eq!(account.tenant_id, "t-1");
    for (leg, request) in seen.iter().enumerate() {
        assert!(
            request.contains(r#""pre_activation":true"#),
            "leg {leg} must declare pre-activation: {request}"
        );
        assert!(
            !request.to_ascii_lowercase().contains("authorization:"),
            "leg {leg} must not send a credential it does not have: {request}"
        );
    }
    assert!(
        seen[1].contains(r#""link_code":"a\"b\\c""#),
        "the code must arrive JSON-escaped: {}",
        seen[1]
    );
}

#[tokio::test]
async fn slice26b_link_device_opener_error_kind_is_preserved() {
    // The opener's refusal reaches the wizard as the opener phrased
    // it: an Invalid from the shell is not re-wrapped as a transport
    // Internal, which would send the merchant to check the network
    // for a browser problem.
    let (stub, server) = stub_server(1, Box::new(|_, request| s22d_start_response(request)));
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |_| async {
            Err(BridgeError::Invalid(
                "no default browser configured".to_string(),
            ))
        },
    )
    .await;
    server.join().expect("stub thread");
    match outcome {
        Err(BridgeError::Invalid(message)) => {
            assert!(message.contains("no default browser"), "{message}");
        }
        other => panic!("the opener error kind must survive, got {other:?}"),
    }
}

// ── Slice 27a: desktop-link doors ───────────────────────────────────

#[test]
fn slice27a_parse_request_line_without_a_target() {
    // A request line that stops after the method carries no target
    // and therefore no callback: it is answered and ignored like a
    // favicon fetch, never a panic on the missing token.
    for line in [
        "GET",
        "GET ",
        "GET\r\n",
        "GET  HTTP/1.1",
        "GET /? HTTP/1.1",
        "GET /?&&& HTTP/1.1",
    ] {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            None,
            "for {line:?}"
        );
    }
    // Keys are case-sensitive: a capitalised lookalike is an unknown
    // parameter, not the code or the state in disguise.
    for line in [
        "GET /?Link_code=abc&state=expected-state-value HTTP/1.1",
        "GET /?link_code=abc&STATE=expected-state-value HTTP/1.1",
        "GET /?link_code=abc&State=expected-state-value HTTP/1.1",
    ] {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            None,
            "for {line:?}"
        );
    }
    // A duplicated state refuses even when one copy is empty and the
    // other is this flow's: which one the server meant is ambiguous.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=abc&state=&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        None
    );
    // An empty key is just an unknown parameter and does not shadow
    // the real pair beside it.
    assert_eq!(
        parse_callback_target(
            "GET /?=x&link_code=abc&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("abc".into()))
    );
}

#[test]
fn slice27a_decode_component_escape_boundaries() {
    // An escape ending exactly at the end of the component decodes;
    // a truncated one at the end passes through byte for byte.
    assert_eq!(decode_component("%41%42"), "AB");
    assert_eq!(decode_component("ab%20"), "ab ");
    assert_eq!(decode_component("ab%2"), "ab%2");
    assert_eq!(decode_component("ab%"), "ab%");
    // `+` is a space and `%2B` is a literal plus, side by side.
    assert_eq!(decode_component("+%2B+"), " + ");
    // A multi-byte UTF-8 escape sequence reassembles whole.
    assert_eq!(decode_component("%e2%82%ac"), "\u{20ac}");
}

#[test]
fn slice27a_serve_with_no_time_remaining() {
    // The remaining budget can already be spent when a connection is
    // served. A request that has fully arrived is still read and
    // answered — the io timeout floors at a millisecond rather than
    // refusing a callback the browser already delivered.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    client
        .write_all(b"GET /?link_code=abc&state=expected-state-value HTTP/1.1\r\nHost: x\r\n\r\n")
        .expect("write");
    client
        .shutdown(std::net::Shutdown::Write)
        .expect("shutdown write");
    let (server, _) = listener.accept().expect("accept");
    let outcome = serve(
        server,
        BrowserHandoff::CloseWindow,
        Duration::ZERO,
        EXPECTED_STATE,
    );
    assert_eq!(outcome, Some(LinkCallback::Code("abc".into())));
    let mut response = String::default();
    let _ = client.read_to_string(&mut response);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    // A silent peer with no budget left is dropped promptly, not
    // parked on a blocking read past the wait's deadline.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let mut client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    let (server, _) = listener.accept().expect("accept");
    let started = Instant::now();
    let outcome = serve(
        server,
        BrowserHandoff::CloseWindow,
        Duration::ZERO,
        EXPECTED_STATE,
    );
    assert_eq!(outcome, None);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a silent peer must not park the serve thread"
    );
    let mut response = String::default();
    let _ = client.read_to_string(&mut response);
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
}

/// Drives one refused flow carrying `reason` and returns the error
/// message the wizard would show.
async fn s27a_reason_message(reason: &str) -> String {
    let (stub, server) = stub_server(1, Box::new(|_, request| s22d_start_response(request)));
    let target = format!("/?link_error={reason}");
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, &target);
            async { Ok(()) }
        },
    )
    .await;
    server.join().expect("stub thread");
    match outcome {
        Err(BridgeError::Invalid(message)) => message,
        other => panic!("a refused flow must be Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn slice27a_link_device_reason_token_boundaries() {
    // A token-shaped reason is shown to the wizard; anything else is
    // reported as unknown so the query is never reflected. The
    // boundary is exact: 64 token characters show, 65 do not.
    let at_cap = "a".repeat(64);
    let message = s27a_reason_message(&at_cap).await;
    assert!(
        message.contains(&at_cap),
        "a 64-character token is shown: {message}"
    );
    let past_cap = "a".repeat(65);
    let message = s27a_reason_message(&past_cap).await;
    assert!(
        message.contains("(unknown)") && !message.contains(&past_cap),
        "a 65-character token is not reflected: {message}"
    );
    // Digits, hyphens and underscores are token characters.
    let message = s27a_reason_message("busy-2_retry").await;
    assert!(
        message.contains("busy-2_retry"),
        "a hyphen/underscore token is shown: {message}"
    );
    // A dot is not: a dotted value is not server vocabulary and
    // must not reach the wizard or the log verbatim.
    let message = s27a_reason_message("busy.retry").await;
    assert!(
        message.contains("(unknown)") && !message.contains("busy.retry"),
        "a dotted reason is not reflected: {message}"
    );
}

#[tokio::test]
async fn slice27a_consume_validation_after_a_transient_stops_retrying() {
    // The retry loop re-checks the error kind on every attempt: a
    // transient 500 earns one retry, and the 400 that follows is
    // terminal — the spent code is not presented a third time.
    let (stub, server) = stub_server(
        3,
        Box::new(|i, request| match i {
            0 => s22d_start_response(request),
            1 => (
                "HTTP/1.1 500 Internal Server Error".to_string(),
                "boom".to_string(),
            ),
            _ => (
                "HTTP/1.1 400 Bad Request".to_string(),
                "code spent".to_string(),
            ),
        }),
    );
    let outcome = link_device(
        &stub,
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        BrowserHandoff::CloseWindow,
        |url: String| {
            fake_browser(&url, "/?link_code=code-1");
            async { Ok(()) }
        },
    )
    .await;
    let seen = server.join().expect("stub thread");
    assert_eq!(
        seen.len(),
        3,
        "start + transient consume + terminal consume"
    );
    match outcome {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation));
            assert!(message.contains("code spent"), "{message}");
        }
        other => panic!("the terminal validation must surface, got {other:?}"),
    }
}

// ── Slice 29a: desktop-link fault arms ──────────────────────────────

#[test]
fn slice29a_listener_debug_never_prints_the_expected_state() {
    // The expected state is the secret that separates the licence
    // server's redirect from any local process that finds the port.
    // A derived Debug would print it into any log line that formats
    // the listener, handing the secret to whoever reads the log.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let shown = format!("{listener:?}");
    assert!(
        !shown.contains(EXPECTED_STATE),
        "the state must not appear in Debug output: {shown}"
    );
    assert!(
        shown.contains(&listener.port().to_string()),
        "the port is still diagnosable: {shown}"
    );
}

#[test]
fn slice29a_wait_with_an_absurd_timeout_still_takes_the_callback() {
    // `Instant::now() + timeout` panics on overflow, so a caller
    // passing an absurd duration would crash the wait (and, through
    // spawn_blocking, the whole link flow) instead of simply waiting.
    // The deadline saturates; the genuine callback still lands.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client =
        std::thread::spawn(move || send(port, "/?link_code=abc&state=expected-state-value"));
    let outcome = listener
        .wait_for_callback(Duration::MAX)
        .expect("callback under a saturated deadline");
    assert_eq!(outcome, LinkCallback::Code("abc".into()));
    let _ = client.join();
}

#[test]
fn slice29a_bind_at_refuses_non_loopback_and_taken_ports() {
    // The bind seam enforces loopback itself: a future caller
    // passing an off-host address gets a refusal, not a credential
    // listener reachable from the network.
    for addr in ["192.0.2.1:0", "0.0.0.0:0", "[::]:0"] {
        let addr: std::net::SocketAddr = addr.parse().expect("addr");
        assert!(
            matches!(
                LoopbackListener::bind_at(addr, BrowserHandoff::CloseWindow, EXPECTED_STATE),
                Err(LoopbackError::Invalid(_))
            ),
            "non-loopback {addr} must refuse"
        );
    }
    // IPv6 loopback is loopback and binds.
    let v6: std::net::SocketAddr = "[::1]:0".parse().expect("addr");
    let listener = LoopbackListener::bind_at(v6, BrowserHandoff::CloseWindow, EXPECTED_STATE)
        .expect("::1 is loopback");
    assert!(listener.port() > 0);
    drop(listener);

    // A taken loopback port faults as Internal naming the bind —
    // never as a listener on some other port the redirect URI does
    // not name.
    let first = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let taken = std::net::SocketAddr::from(([127, 0, 0, 1], first.port()));
    match LoopbackListener::bind_at(taken, BrowserHandoff::CloseWindow, EXPECTED_STATE) {
        Err(LoopbackError::Internal(msg)) => {
            assert!(msg.contains("could not bind"), "{msg}")
        }
        other => panic!("a taken port must fault Internal, got {other:?}"),
    }
    // Empty state refuses at the seam too, before any bind.
    assert!(matches!(
        LoopbackListener::bind_at(taken, BrowserHandoff::CloseWindow, ""),
        Err(LoopbackError::Invalid(_))
    ));
}

#[test]
fn slice29a_transient_accept_errors_do_not_end_the_wait() {
    // Per-connection accept events continue the wait; listener
    // failures still abort it. A reset-before-accept from one junk
    // connection must not kill the sign-in.
    use std::io::ErrorKind;
    for kind in [
        ErrorKind::WouldBlock,
        ErrorKind::Interrupted,
        ErrorKind::ConnectionAborted,
    ] {
        assert!(is_transient_accept_error(kind), "{kind:?} is transient");
    }
    for kind in [
        ErrorKind::PermissionDenied,
        ErrorKind::AddrInUse,
        ErrorKind::AddrNotAvailable,
        ErrorKind::InvalidInput,
        ErrorKind::Other,
    ] {
        assert!(!is_transient_accept_error(kind), "{kind:?} is fatal");
    }
}

#[test]
fn slice29a_callback_deadline_saturates_and_clone_debug_shapes() {
    let now = Instant::now();
    assert!(callback_deadline(Duration::MAX) > now);
    assert!(callback_deadline(Duration::ZERO) <= Instant::now());
    let soon = callback_deadline(Duration::from_secs(5));
    assert!(soon > now && soon <= now + Duration::from_secs(6));

    // The outcome/handoff value shapes the shells match on.
    let code = LinkCallback::Code("abc".into());
    assert_eq!(code.clone(), code);
    assert!(format!("{code:?}").contains("Code"));
    let handoff = BrowserHandoff::DeepLink("kasirmu://return");
    assert_eq!(handoff, BrowserHandoff::DeepLink("kasirmu://return"));
    assert!(format!("{handoff:?}").contains("DeepLink"));
    assert_ne!(BrowserHandoff::CloseWindow, handoff);
}

// ── Slice 30a: desktop-link OS-fault doors ─────────────────────
//
// The remaining uncovered arms were all faults a healthy socket
// does not produce on demand: the bound-address read, the
// non-blocking setup, a fatal accept, the serve preparation
// steps, the bind inside link_device, and the blocking wait's
// join. Each now sits behind a minimal private seam over the
// io::Result (or the supplied result), so the refusal each arm
// owes is pinned here instead of claimed.

#[test]
fn s30a_bound_port_and_listener_setup_faults_are_internal() {
    // The happy arms name the port actually bound and pass setup.
    let addr: SocketAddr = "127.0.0.1:43210".parse().expect("addr");
    assert_eq!(bound_port(Ok(addr)).expect("port"), 43210);
    assert!(listener_setup(Ok(())).is_ok());

    // A failed address read faults Internal naming the read —
    // never a guessed port the redirect URI would then lie about.
    let err = bound_port(Err(std::io::Error::other("address gone")))
        .expect_err("a failed address read must refuse");
    assert!(
        matches!(&err, LoopbackError::Internal(m)
            if m.contains("loopback address") && m.contains("address gone")),
        "got {err:?}"
    );

    // A failed non-blocking setup refuses the wait rather than
    // blocking past the deadline on a listener that cannot be
    // polled.
    let err = listener_setup(Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "cannot poll",
    )))
    .expect_err("a failed setup must refuse the wait");
    assert!(
        matches!(&err, LoopbackError::Internal(m)
            if m.contains("loopback listener setup") && m.contains("cannot poll")),
        "got {err:?}"
    );
}

#[test]
fn s30a_accept_step_classifies_fatal_transient_and_serve() {
    // Per-connection events retry: one junk connection's reset
    // must not kill a sign-in the browser is about to complete.
    for kind in [
        std::io::ErrorKind::WouldBlock,
        std::io::ErrorKind::Interrupted,
        std::io::ErrorKind::ConnectionAborted,
    ] {
        assert!(
            matches!(
                accept_step(Err(std::io::Error::new(kind, "junk"))),
                AcceptStep::Retry
            ),
            "{kind:?} must retry"
        );
    }

    // A listener failure is fatal and named, so the wait answers
    // Internal instead of spinning to the deadline on a dead
    // listener or claiming a timeout that did not happen.
    match accept_step(Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "listener dead",
    ))) {
        AcceptStep::Fatal(LoopbackError::Internal(msg)) => {
            assert!(
                msg.contains("loopback accept failed") && msg.contains("listener dead"),
                "{msg}"
            );
        }
        _ => panic!("a fatal accept error must classify Fatal"),
    }

    // A real accepted connection is served, carrying the stream.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let _peer = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let accepted = listener.accept().expect("accept");
    assert!(matches!(accept_step(Ok(accepted)), AcceptStep::Serve(_)));
}

#[test]
fn s30a_serve_preparation_faults_answer_nothing() {
    // Each preparation step faults in turn. Both answer None —
    // the wait continues — and neither writes a page: a
    // connection that could not even be prepared must not be
    // told an outcome the flow does not have.
    for fault in ["set_blocking", "clone"] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let mut peer = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        peer.write_all(
            format!(
                "GET /?link_code=abc&state={EXPECTED_STATE} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
            )
            .as_bytes(),
        )
        .expect("write");
        let (stream, _) = listener.accept().expect("accept");
        let outcome = match fault {
            "set_blocking" => serve_with(
                stream,
                BrowserHandoff::CloseWindow,
                Duration::from_secs(5),
                EXPECTED_STATE,
                |_| Err(std::io::Error::other("cannot block")),
                |s| s.try_clone(),
            ),
            _ => serve_with(
                stream,
                BrowserHandoff::CloseWindow,
                Duration::from_secs(5),
                EXPECTED_STATE,
                |s| s.set_nonblocking(false),
                |_| Err(std::io::Error::other("cannot clone")),
            ),
        };
        assert_eq!(outcome, None, "{fault}: a preparation fault ends nothing");
        let mut response = String::default();
        let _ = peer.read_to_string(&mut response);
        assert!(
            response.is_empty(),
            "{fault}: no page may be written, got {response:?}"
        );
    }
}

#[tokio::test]
async fn s30a_await_callback_join_failure_and_passthrough() {
    // A wait task that dies faults Internal naming the task —
    // the flow refuses instead of hanging or fabricating a
    // callback.
    let err = await_callback(tokio::task::spawn_blocking(|| {
        panic!("s30a deliberate wait-task death")
    }))
    .await
    .expect_err("a dead wait task must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("loopback task failed")),
        "got {err:?}"
    );

    // A completed wait passes its outcome through untouched, in
    // both directions.
    let outcome = await_callback(tokio::task::spawn_blocking(|| {
        Ok(LinkCallback::Code("abc".into()))
    }))
    .await
    .expect("a completed wait passes through");
    assert_eq!(outcome, LinkCallback::Code("abc".into()));
    let err = await_callback(tokio::task::spawn_blocking(|| {
        Err(BridgeError::Invalid("refused".into()))
    }))
    .await
    .expect_err("a refused wait passes through");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m == "refused"),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s30a_link_device_bind_failure_never_starts_or_opens() {
    // A failed bind refuses before the flow is recorded
    // server-side or a browser is opened: the opener must never
    // run, and the bind fault surfaces as itself.
    let err = link_device_with_listener(
        "http://127.0.0.1:1",
        "key-abc",
        "mach-1",
        Duration::from_secs(5),
        |_url: String| async { panic!("the browser must not open on a failed bind") },
        EXPECTED_STATE.to_string(),
        Err(BridgeError::Internal(
            "could not bind the loopback listener: taken".into(),
        )),
    )
    .await
    .expect_err("a failed bind must refuse the flow");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("could not bind")),
        "got {err:?}"
    );
}

#[test]
fn s30a_consume_retry_is_logged_with_its_attempt() {
    // The retry warn is the only trace a transient consume
    // failure leaves; with a subscriber installed it must name
    // the attempt that failed, so a support log can tell a
    // first-try blip from an exhausted flow.
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    impl tracing::Subscriber for Capture {
        fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            struct Visitor(Vec<String>);
            impl tracing::field::Visit for Visitor {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    self.0.push(format!("{}={value:?}", field.name()));
                }
            }
            let mut visitor = Visitor(Vec::new());
            event.record(&mut visitor);
            self.0.lock().unwrap().push(visitor.0.join(" "));
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}
    }

    let (stub, server) = stub_server(
        3,
        Box::new(|i, request| match i {
            0 => s22d_start_response(request),
            1 => (
                "HTTP/1.1 500 Internal Server Error".to_string(),
                "boom".to_string(),
            ),
            _ => (ok_status(), s22d_account_body()),
        }),
    );
    let capture = Capture::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let account = tracing::subscriber::with_default(capture.clone(), || {
        runtime.block_on(link_device(
            &stub,
            "key-abc",
            "mach-1",
            Duration::from_secs(5),
            BrowserHandoff::CloseWindow,
            |url: String| {
                fake_browser(&url, "/?link_code=code-1");
                async { Ok(()) }
            },
        ))
    })
    .expect("the retry still lands the account");
    let seen = server.join().expect("stub thread");
    assert_eq!(account.tenant_id, "t-1");
    assert_eq!(seen.len(), 3, "start + failed consume + retried consume");
    let logged = capture.0.lock().unwrap().join("\n");
    assert!(
        logged.contains("consume_desktop_link attempt 1 failed"),
        "the failed attempt is logged by number: {logged}"
    );
}

// ── Slice 31a: desktop-link fault propagation ──────────────────────
//
// Slice 30a pinned the fault classification behind seams over the
// io::Result; the propagation through the bind and the wait
// themselves was still unexercised — a healthy listener neither
// fails its bound-address read, refuses non-blocking setup, nor
// produces a fatal accept error on demand. Those steps now sit
// behind fn-pointer seams on the bind and the wait, so each fault
// is driven through the door that owes the refusal. The reason
// sanitisation, the callback verdict and the blocking-wait spawn
// are likewise pinned directly, not only through a stubbed flow.

#[test]
fn s31a_bind_address_fault_refuses_the_bind_itself() {
    // Through the seam with the real read, the bind hands out the
    // port actually bound and the URI names it.
    let listener = LoopbackListener::bind_at_with(
        std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        BrowserHandoff::CloseWindow,
        EXPECTED_STATE,
        TcpListener::local_addr,
    )
    .expect("bind through the seam");
    assert!(listener.port() > 0, "an ephemeral port must be reported");
    assert_eq!(
        listener.redirect_uri(),
        format!("http://127.0.0.1:{}", listener.port())
    );
    drop(listener);

    // A failed bound-address read refuses the bind as Internal
    // naming the read — never a listener whose redirect URI names
    // a guessed port the browser would be sent to instead.
    let err = LoopbackListener::bind_at_with(
        std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        BrowserHandoff::CloseWindow,
        EXPECTED_STATE,
        |_| Err(std::io::Error::other("address gone")),
    )
    .expect_err("a failed address read must refuse the bind");
    assert!(
        matches!(&err, LoopbackError::Internal(m)
            if m.contains("loopback address") && m.contains("address gone")),
        "got {err:?}"
    );
}

#[test]
fn s31a_wait_setup_fault_refuses_even_with_a_callback_queued() {
    // A genuine callback is already queued when the wait starts.
    // A failed non-blocking setup still refuses the wait as
    // itself: proceeding would block past the deadline on a
    // listener that cannot be polled, and answering the queued
    // callback would claim a wait that never ran.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let mut peer = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    peer.write_all(
        format!("GET /?link_code=abc&state={EXPECTED_STATE} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .as_bytes(),
    )
    .expect("write");
    peer.set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    // The browser retries the redirect a moment later. The refusal
    // is final either way: a wait that wrongly proceeded past the
    // failed setup would serve one of these callbacks and report a
    // code, and a refused wait leaves the retry nowhere to land.
    let retry = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.write_all(
                format!(
                    "GET /?link_code=abc&state={EXPECTED_STATE} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                )
                .as_bytes(),
            );
            let mut response = String::default();
            let _ = stream.read_to_string(&mut response);
            response
        } else {
            String::default()
        }
    });

    let started = Instant::now();
    let err = listener
        .wait_for_callback_with(
            Duration::from_secs(30),
            |_| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "cannot poll",
                ))
            },
            TcpListener::accept,
        )
        .expect_err("a failed setup must refuse the wait");
    assert!(
        matches!(&err, LoopbackError::Internal(m)
            if m.contains("loopback listener setup") && m.contains("cannot poll")),
        "got {err:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the setup fault refuses promptly, not at the deadline"
    );
    // Neither the queued callback nor the retry was served a page.
    let mut response = String::default();
    let _ = peer.read_to_string(&mut response);
    assert!(
        !response.contains("200 OK"),
        "no page may be written by a refused wait, got {response:?}"
    );
    let retry_response = retry.join().expect("retry thread");
    assert!(
        !retry_response.contains("200 OK"),
        "the retry must not be served either, got {retry_response:?}"
    );
}

#[test]
fn s31a_wait_fatal_accept_refuses_instead_of_timing_out() {
    // A fatal accept error ends the wait as Internal naming the
    // accept failure — promptly, not by spinning to the deadline
    // and reporting a timeout that did not happen. The browser
    // never returning and the listener dying are different
    // failures and the wizard is told which one occurred.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let started = Instant::now();
    let err = listener
        .wait_for_callback_with(
            Duration::from_secs(30),
            |listener| listener.set_nonblocking(true),
            |_| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "listener dead",
                ))
            },
        )
        .expect_err("a fatal accept must refuse the wait");
    assert!(
        matches!(&err, LoopbackError::Internal(m)
            if m.contains("loopback accept failed") && m.contains("listener dead")),
        "got {err:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the fatal accept refuses promptly, not at the deadline"
    );
}

#[test]
fn s31a_shown_reason_and_callback_code_never_reflect_a_crafted_reason() {
    // Token-shaped reasons are shown exactly; the boundary is the
    // server vocabulary's shape, not its current contents.
    assert_eq!(shown_reason("access_denied"), "access_denied");
    assert_eq!(shown_reason("busy-2_retry"), "busy-2_retry");
    let at_cap = "a".repeat(64);
    assert_eq!(shown_reason(&at_cap), at_cap.as_str());
    // Anything else is unknown: empty, past the cap, or carrying a
    // character no server token carries — the query is never
    // reflected into the wizard or a log line.
    let past_cap = "a".repeat(65);
    for crafted in [
        "",
        past_cap.as_str(),
        "busy.retry",
        "busy retry",
        "busy\nretry",
        "<script>",
        "caf\u{e9}",
    ] {
        assert_eq!(shown_reason(crafted), "unknown", "for {crafted:?}");
    }

    // The callback verdict (foundation policy; the bridge door maps
    // the sentence onto BridgeError::Invalid unchanged): a code
    // passes through to be spent, a reason refuses naming only the
    // shown token.
    assert_eq!(
        callback_code(LinkCallback::Code("abc".into())).expect("a code passes"),
        "abc"
    );
    let err = callback_code(LinkCallback::Error("busy".into())).expect_err("a reason refuses");
    assert_eq!(err, "the sign-in was not completed (busy)");
    let err = callback_code(LinkCallback::Error("<script>".into()))
        .expect_err("a crafted reason refuses");
    assert!(
        err.contains("(unknown)") && !err.contains("script"),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s31a_spawn_callback_wait_delivers_the_outcome_and_the_timeout() {
    // The spawned wait carries the caller's listener and timeout:
    // a genuine callback lands through it, and a silent browser
    // times out on the caller's budget, not a substituted one.
    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let port = listener.port();
    let client =
        std::thread::spawn(move || send(port, "/?link_code=abc&state=expected-state-value"));
    let outcome = await_callback(spawn_callback_wait(listener, Duration::from_secs(5)))
        .await
        .expect("the spawned wait delivers the callback");
    assert_eq!(outcome, LinkCallback::Code("abc".into()));
    let _ = client.join();

    let listener = LoopbackListener::bind(EXPECTED_STATE).expect("bind");
    let started = Instant::now();
    let err = await_callback(spawn_callback_wait(listener, Duration::from_millis(50)))
        .await
        .expect_err("a silent browser times out");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("timed out")),
        "got {err:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the caller's timeout governs the spawned wait"
    );
}
