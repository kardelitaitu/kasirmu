//! Equivalent unit tests for the pure desktop-link half, landed with
//! the move from the bridge so coverage attribution follows the code.
//! The bridge listener tests stay as the socket/wire-shape pins.

use super::*;

/// The state every test flow expects the server to echo back.
const EXPECTED_STATE: &str = "expected-state-value";

#[test]
fn parse_callback_target_reads_the_code_and_the_reason() {
    let cases: Vec<(&str, Option<LinkCallback>)> = vec![
        (
            "GET /?link_code=abc123&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Code("abc123".to_string())),
        ),
        (
            "GET /?link_error=access_denied&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Error("access_denied".to_string())),
        ),
        // A code wins over a reason: the server did hand one over.
        (
            "GET /?link_error=busy&link_code=abc123&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Code("abc123".to_string())),
        ),
        // Neither parameter: the favicon fetch, refused not terminal.
        ("GET /favicon.ico HTTP/1.1", None),
        ("GET /?state=expected-state-value HTTP/1.1", None),
        // Foreign, missing or empty state never ends the wait.
        ("GET /?link_code=abc123&state=foreign HTTP/1.1", None),
        ("GET /?link_code=abc123 HTTP/1.1", None),
        ("GET /?link_code=abc123&state= HTTP/1.1", None),
        // Duplicated state/code/reason is ambiguous and refused.
        (
            "GET /?link_code=abc&state=expected-state-value&state=expected-state-value HTTP/1.1",
            None,
        ),
        (
            "GET /?link_code=abc&link_code=def&state=expected-state-value HTTP/1.1",
            None,
        ),
        (
            "GET /?link_error=busy&link_error=conflict&state=expected-state-value HTTP/1.1",
            None,
        ),
        // Only the licence server's GET redirect counts.
        (
            "POST /?link_code=abc&state=expected-state-value HTTP/1.1",
            None,
        ),
        ("", None),
        ("GET", None),
        ("GET /?link_code=&state=expected-state-value HTTP/1.1", None),
        (
            "GET /?link_error=&state=expected-state-value HTTP/1.1",
            None,
        ),
        // Unknown parameters and valueless pairs are ignored.
        (
            "GET /?utm=x&flag&link_code=abc&state=expected-state-value HTTP/1.1",
            Some(LinkCallback::Code("abc".to_string())),
        ),
        // The state is decoded before comparison, exactly as sent.
        ("GET /?link_code=abc&state=a+b HTTP/1.1", None),
    ];
    for (line, expected) in cases {
        assert_eq!(
            parse_callback_target(line, EXPECTED_STATE),
            expected,
            "{line}"
        );
    }
    assert_eq!(
        parse_callback_target("GET /?link_code=abc&state=a+b HTTP/1.1", "a b"),
        Some(LinkCallback::Code("abc".to_string()))
    );
    assert_eq!(
        parse_callback_target("GET /?link_code=abc&state=a%2Bb HTTP/1.1", "a+b"),
        Some(LinkCallback::Code("abc".to_string()))
    );
    // The code itself is decoded.
    assert_eq!(
        parse_callback_target(
            "GET /?link_code=a%20b+c&state=expected-state-value HTTP/1.1",
            EXPECTED_STATE
        ),
        Some(LinkCallback::Code("a b c".to_string()))
    );
}

#[test]
fn decode_component_handles_escapes_and_never_panics() {
    assert_eq!(decode_component("%C3%A9"), "\u{e9}");
    assert_eq!(decode_component("a+b"), "a b");
    assert_eq!(decode_component("%zz"), "%zz");
    assert_eq!(decode_component("%4"), "%4");
    assert_eq!(decode_component("%zz%2"), "%zz%2");
    assert_eq!(decode_component("a+b%20c"), "a b c");
    assert_eq!(decode_component("%2b%2f"), "+/");
    assert_eq!(decode_component("%ff"), "\u{fffd}");
    assert_eq!(decode_component("100%"), "100%");
    assert_eq!(decode_component(""), "");
    assert_eq!(decode_component("%%32"), "%2");
    assert_eq!(decode_component("%2G"), "%2G");
    assert_eq!(decode_component("%G2"), "%G2");
    assert_eq!(decode_component("%u1234"), "%u1234");
    assert_eq!(decode_component("trailing+"), "trailing ");
    assert_eq!(decode_component("%0a%0D"), "\n\r");
    assert_eq!(decode_component("%41%42"), "AB");
    assert_eq!(decode_component("ab%20"), "ab ");
    assert_eq!(decode_component("ab%2"), "ab%2");
    assert_eq!(decode_component("ab%"), "ab%");
    assert_eq!(decode_component("+%2B+"), " + ");
    assert_eq!(decode_component("%e2%82%ac"), "\u{20ac}");
}

#[test]
fn constant_time_eq_walks_the_longer_input() {
    assert!(constant_time_eq(b"", b""));
    assert!(constant_time_eq(b"state", b"state"));
    assert!(!constant_time_eq(b"state", b"statf"));
    assert!(!constant_time_eq(b"state", b"stat"));
    assert!(!constant_time_eq(b"stat", b"state"));
    assert!(!constant_time_eq(b"", b"x"));
    assert!(!constant_time_eq(b"x", b""));
}

#[test]
fn failure_sentences_cover_every_reason_token() {
    let tokens = [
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
    ];
    let mut pages = Vec::new();
    for token in tokens {
        let (en, id) = failure_sentences(token);
        assert!(!en.is_empty() && !id.is_empty(), "{token}");
        assert_ne!(en, id, "{token} must be bilingual");
        let page = failure_page(token);
        assert!(page.contains(en), "{token} page carries its sentence");
        assert!(page.contains(id), "{token} page carries its translation");
        assert!(page.contains("Sign-in was not completed."), "{token}");
        // The token itself is never reflected into the tab.
        assert!(!page.contains(token), "{token} must not be reflected");
        pages.push(page);
    }
    // Aliased tokens share one sentence pair by design.
    assert_eq!(
        failure_sentences("invalid_token"),
        failure_sentences("exchange_failed")
    );
    assert_eq!(
        failure_sentences("server_error"),
        failure_sentences("timeout")
    );
    // An unknown or crafted reason gets the generic sentence only.
    for crafted in ["totally_made_up", "<script>alert(1)</script>", ""] {
        let page = failure_page(crafted);
        assert!(page.contains("Close this window and try again in the app."));
        assert!(page.contains("Tutup jendela ini dan coba lagi di aplikasi."));
        if !crafted.is_empty() {
            assert!(!page.contains(crafted), "crafted reason reflected");
        }
    }
}

#[test]
fn success_page_shapes_follow_the_handoff() {
    let close = success_page(BrowserHandoff::CloseWindow);
    assert!(close.contains("close this window"));
    assert!(close.contains("menutup jendela ini"));
    assert!(!close.contains("kasirmu://"));
    assert!(!close.contains("class=\"btn\""));

    let deep = success_page(BrowserHandoff::DeepLink("kasirmu://return"));
    assert!(deep.contains("kasirmu://return"));
    assert!(deep.contains("class=\"btn\""));
    assert!(deep.contains("Return to App"));
}

#[test]
fn shown_reason_echoes_only_token_shaped_reasons() {
    assert_eq!(shown_reason("access_denied"), "access_denied");
    assert_eq!(shown_reason("busy-2_retry"), "busy-2_retry");
    let at_cap = "a".repeat(64);
    assert_eq!(shown_reason(&at_cap), at_cap.as_str());
    for crafted in [
        "",
        "has space",
        "line\nbreak",
        "<script>",
        "dot.name",
        "slash/name",
        "semi;colon",
    ] {
        assert_eq!(shown_reason(crafted), "unknown", "for {crafted:?}");
    }
    let over_cap = "a".repeat(65);
    assert_eq!(shown_reason(&over_cap), "unknown");
}

#[test]
fn callback_and_handoff_shapes_are_plain_data() {
    let code = LinkCallback::Code("abc".to_string());
    assert_eq!(code.clone(), code);
    assert_ne!(code, LinkCallback::Error("abc".to_string()));
    assert!(format!("{code:?}").contains("Code"));
    let handoff = BrowserHandoff::DeepLink("kasirmu://return");
    let copied = handoff;
    assert_eq!(handoff, copied);
    assert_ne!(handoff, BrowserHandoff::CloseWindow);
    assert!(format!("{:?}", BrowserHandoff::CloseWindow).contains("CloseWindow"));
}

#[test]
fn validate_loopback_bind_refuses_empty_state_and_non_loopback_in_order() {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    assert_eq!(validate_loopback_bind("state", loopback), Ok(()));
    assert_eq!(
        validate_loopback_bind("state", IpAddr::V6(Ipv6Addr::LOCALHOST)),
        Ok(())
    );
    // Empty state is refused even on loopback, and wins over a
    // non-loopback address: the open-door reason is reported first.
    for ip in [loopback, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))] {
        let refusal = validate_loopback_bind("", ip).expect_err("empty state refuses");
        assert_eq!(refusal, LoopbackBindRefusal::EmptyState);
        assert_eq!(refusal.message(), "the device-link state must not be empty");
    }
    for ip in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    ] {
        let refusal = validate_loopback_bind("state", ip).expect_err("non-loopback refuses");
        assert_eq!(refusal, LoopbackBindRefusal::NonLoopback);
        assert_eq!(
            refusal.message(),
            "the device-link listener must bind loopback only"
        );
    }
}

#[test]
fn redirect_uri_is_the_literal_loopback_address() {
    assert_eq!(redirect_uri(49152), "http://127.0.0.1:49152");
    assert_eq!(redirect_uri(0), "http://127.0.0.1:0");
}

#[test]
fn callback_deadline_saturates_instead_of_panicking() {
    let now = Instant::now();
    assert_eq!(callback_deadline_from(now, Duration::ZERO), now);
    assert_eq!(
        callback_deadline_from(now, Duration::from_secs(5)),
        now + Duration::from_secs(5)
    );
    let saturated = callback_deadline_from(now, Duration::MAX);
    assert_eq!(saturated, now + Duration::from_secs(365 * 24 * 60 * 60));
    assert!(callback_deadline(Duration::MAX) > now);
    assert!(callback_deadline(Duration::ZERO) <= Instant::now());
}

#[test]
fn transient_accept_errors_are_exactly_the_per_connection_kinds() {
    use std::io::ErrorKind;
    for kind in [
        ErrorKind::WouldBlock,
        ErrorKind::Interrupted,
        ErrorKind::ConnectionAborted,
    ] {
        assert!(is_transient_accept_error(kind), "{kind:?} is transient");
    }
    for kind in [
        ErrorKind::ConnectionRefused,
        ErrorKind::ConnectionReset,
        ErrorKind::PermissionDenied,
        ErrorKind::AddrInUse,
        ErrorKind::TimedOut,
        ErrorKind::Other,
    ] {
        assert!(!is_transient_accept_error(kind), "{kind:?} is fatal");
    }
}

#[test]
fn callback_io_timeout_is_capped_and_floored() {
    assert_eq!(CALLBACK_IO_TIMEOUT, Duration::from_secs(5));
    assert_eq!(
        callback_io_timeout(Duration::from_secs(60)),
        CALLBACK_IO_TIMEOUT
    );
    assert_eq!(
        callback_io_timeout(Duration::from_secs(2)),
        Duration::from_secs(2)
    );
    assert_eq!(
        callback_io_timeout(Duration::ZERO),
        Duration::from_millis(1)
    );
}

#[test]
fn request_line_too_long_only_past_the_cap_without_a_newline() {
    assert_eq!(MAX_REQUEST_LINE_BYTES, 8 * 1024);
    assert_eq!(MAX_CONCURRENT_CALLBACK_CONNECTIONS, 16);
    let cap = usize::try_from(MAX_REQUEST_LINE_BYTES).expect("cap fits usize");
    let at_cap = "x".repeat(cap);
    assert!(!request_line_too_long(&at_cap));
    let over = "x".repeat(cap + 1);
    assert!(request_line_too_long(&over));
    assert!(!request_line_too_long(&format!("{over}\n")));
    assert!(!request_line_too_long("GET / HTTP/1.1\n"));
    assert!(!request_line_too_long(""));
}

#[test]
fn callback_response_states_the_outcome_it_has() {
    let (status, body) = callback_response(
        Some(&LinkCallback::Code("abc".to_string())),
        BrowserHandoff::CloseWindow,
    );
    assert_eq!(status, "200 OK");
    assert!(body.contains("close this window"), "{body}");
    let (status, body) = callback_response(
        Some(&LinkCallback::Error("busy".to_string())),
        BrowserHandoff::DeepLink("kasirmu://return"),
    );
    assert_eq!(status, "200 OK");
    assert!(body.contains("Sign-in was not completed"), "{body}");
    assert!(!body.contains("kasirmu://return"), "{body}");
    // A crafted reason never reaches the page.
    let (_, body) = callback_response(
        Some(&LinkCallback::Error(
            "<script>alert(1)</script>".to_string(),
        )),
        BrowserHandoff::CloseWindow,
    );
    assert!(!body.contains("script"), "{body}");
    let (status, body) = callback_response(None, BrowserHandoff::CloseWindow);
    assert_eq!(status, "404 Not Found");
    assert!(body.is_empty());
}

#[test]
fn http_response_frames_bytes_not_characters() {
    let framed = http_response("200 OK", "héllo");
    assert_eq!(
        framed,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: 6\r\nConnection: close\r\n\r\nhéllo"
    );
    assert!(
        http_response("404 Not Found", "")
            .ends_with("Content-Length: 0\r\nConnection: close\r\n\r\n")
    );
}

#[test]
fn callback_code_passes_a_code_and_refuses_a_reason_without_reflecting_it() {
    assert_eq!(
        callback_code(LinkCallback::Code("abc".to_string())).expect("a code passes"),
        "abc"
    );
    assert_eq!(
        callback_code(LinkCallback::Error("busy".to_string())).expect_err("a reason refuses"),
        "the sign-in was not completed (busy)"
    );
    let err = callback_code(LinkCallback::Error("<script>".to_string()))
        .expect_err("a crafted reason refuses");
    assert_eq!(err, "the sign-in was not completed (unknown)");
}

#[test]
fn consume_retry_policy_is_four_attempts_with_linear_spacing() {
    assert_eq!(CONSUME_MAX_ATTEMPTS, 4);
    assert_eq!(consume_settle_delay(), Duration::from_millis(600));
    assert_eq!(consume_retry_delay(1), Duration::from_millis(600));
    assert_eq!(consume_retry_delay(2), Duration::from_millis(1200));
    assert_eq!(consume_retry_delay(3), Duration::from_millis(1800));
}

#[test]
fn link_store_refused_judges_the_recorded_binding() {
    // Bound: only the same tenant, trimmed, may store.
    assert!(!link_store_refused(
        Some("tenant-a"),
        true,
        true,
        Some("tenant-a")
    ));
    assert!(!link_store_refused(
        Some(" tenant-a "),
        false,
        false,
        Some("tenant-a")
    ));
    assert!(link_store_refused(
        Some("tenant-a"),
        true,
        true,
        Some("tenant-b")
    ));
    assert!(link_store_refused(Some("tenant-a"), true, true, None));
    assert!(link_store_refused(Some("tenant-a"), true, true, Some("  ")));
    // Unbound: first link accepted unless users plus a credential
    // already exist with no binding to prove sameness.
    assert!(!link_store_refused(None, false, false, Some("tenant-a")));
    assert!(!link_store_refused(None, true, false, Some("tenant-a")));
    assert!(!link_store_refused(None, false, true, Some("tenant-a")));
    assert!(link_store_refused(None, true, true, Some("tenant-a")));
    assert!(link_store_refused(Some("  "), true, true, Some("tenant-a")));
}

#[test]
fn tenant_binding_to_record_only_learns_on_an_unbound_install() {
    assert_eq!(
        tenant_binding_to_record(None, Some(" tenant-a ")),
        Some("tenant-a")
    );
    assert_eq!(
        tenant_binding_to_record(Some("  "), Some("tenant-a")),
        Some("tenant-a")
    );
    assert_eq!(
        tenant_binding_to_record(Some("tenant-a"), Some("tenant-a")),
        None
    );
    assert_eq!(
        tenant_binding_to_record(Some("tenant-a"), Some("tenant-b")),
        None
    );
    assert_eq!(tenant_binding_to_record(None, None), None);
    assert_eq!(tenant_binding_to_record(None, Some("   ")), None);
    // The tenant judgement is the tolerant discipline, not the
    // strict-control one: a control character inside the spelled
    // tenant is kept, so the recorded binding matches the spelling
    // the link proved rather than reading as unnamed.
    assert_eq!(
        tenant_binding_to_record(None, Some(" tenant-\u{7}a ")),
        Some("tenant-\u{7}a")
    );
    assert!(!link_store_refused(
        Some("tenant-\u{7}a"),
        true,
        true,
        Some(" tenant-\u{7}a ")
    ));
    assert_eq!(
        LINK_STORE_REFUSED_MESSAGE,
        "this device is already linked to a different account; \
         unlinking or switching accounts requires the owner"
    );
}
