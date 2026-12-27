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
