use super::*;

#[test]
fn browser_url_accepts_the_two_producer_shapes() {
    // Product-image search, built by the bridge (ADR #38).
    assert_eq!(
        validated_browser_url("https://www.google.com/search?tbm=isch&q=Coca+Cola").unwrap(),
        "https://www.google.com/search?tbm=isch&q=Coca+Cola"
    );
    // Device-link consent URL, supplied by the licence server
    // (googleAuthEndpoint in the licence server).
    assert_eq!(
        validated_browser_url("https://accounts.google.com/o/oauth2/v2/auth?client_id=x&state=y")
            .unwrap(),
        "https://accounts.google.com/o/oauth2/v2/auth?client_id=x&state=y"
    );
    // Scheme/host case canonicalises instead of refusing a real URL,
    // and the opener receives exactly the validated spelling.
    assert_eq!(
        validated_browser_url("HTTPS://Accounts.Google.com/auth").unwrap(),
        "https://accounts.google.com/auth"
    );
}

#[test]
fn browser_url_refuses_non_https_schemes() {
    // The consent URL is a server-supplied string that core only
    // checks for non-emptiness; whatever scheme it names must not
    // reach the OS opener (xdg-open / open / ShellExecute).
    for url in [
        "http://accounts.google.com/o/oauth2/v2/auth",
        "intent://scan#Intent;scheme=zxing;end",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "tel:+628123456789",
        "kasirmu://return",
        "//accounts.google.com/auth",
        "/relative/path",
        "",
    ] {
        assert!(validated_browser_url(url).is_err(), "must refuse {url:?}");
    }
}

#[test]
fn browser_url_refuses_credentials_empty_host_and_smuggled_whitespace() {
    for url in [
        "https://user:pass@accounts.google.com/auth",
        "https://user@accounts.google.com/auth",
        // Genuinely empty host (note: "https:///auth" is not one --
        // the WHATWG parser canonicalises it to host "auth").
        "https://:443/auth",
        "https://@/auth",
        "https://",
        " https://accounts.google.com/auth",
        "https://accounts.google.com/auth ",
        "https://accounts.google.com/au\nth",
        "https://accounts.google.com/au\tth",
        "https://accounts.google.com/au\u{7f}th",
        "java\tscript:alert(1)",
    ] {
        assert!(validated_browser_url(url).is_err(), "must refuse {url:?}");
    }
}

#[test]
fn browser_url_refusal_never_echoes_the_refused_url() {
    // A refused URL may carry credentials; the error crosses IPC to
    // the renderer and must not carry them back.
    let err =
        validated_browser_url("https://user:s3cr3t-value@accounts.google.com/auth").unwrap_err();
    let shown = err.to_string();
    assert!(!shown.contains("s3cr3t-value"), "error echoed URL: {shown}");
    assert!(
        !shown.contains("accounts.google.com"),
        "error echoed URL: {shown}"
    );
}

#[test]
fn browser_url_refuses_non_public_hosts() {
    // The consent URL is server-supplied: plain https alone would let
    // a compromised or misconfigured licence server send the POS
    // desktop's browser at loopback, LAN or link-local services
    // (router admin, a local https service, the cloud metadata
    // address). Neither producer -- Google Images search nor the
    // Google consent endpoint -- ever names such a host, so there is
    // no legitimate private target to keep working. Numeric spellings
    // are included because the WHATWG parser canonicalises them to
    // the same address the browser would dial; judging the parsed
    // host, not the text, is what closes them.
    for url in [
        "https://127.0.0.1:8443/admin",
        "https://2130706433/admin",
        "https://0x7f000001/admin",
        "https://0177.0.0.1/admin",
        "https://[::1]/admin",
        "https://[::ffff:127.0.0.1]/admin",
        "https://192.168.1.1/admin",
        "https://10.0.0.5/admin",
        "https://172.16.0.5/admin",
        "https://[fd00::1]/admin",
        "https://169.254.169.254/latest/meta-data/",
        "https://[fe80::1]/admin",
        "https://0.0.0.0/admin",
        "https://localhost:8443/admin",
        "https://accounts.localhost/admin",
        "https://localhost./admin",
    ] {
        assert!(validated_browser_url(url).is_err(), "must refuse {url:?}");
    }
    // A public IP literal is not refused for being an IP literal:
    // the gate judges reachability class, not spelling.
    assert_eq!(
        validated_browser_url("https://8.8.4.4/auth").unwrap(),
        "https://8.8.4.4/auth"
    );
}

/// The licence server mints exactly one QR shape (apps/license-server/
/// pairing.go): https on a kasir.mu / ozpos.my.id host, path `/pair`,
/// and the session's own Crockford code as the only query value. The
/// subdomains are real -- staging and the app host both appear -- so
/// an allowlisted suffix must stay accepted.
#[test]
fn pairing_qr_accepts_the_minted_shape() {
    for (url, code) in [
        ("https://app.kasir.mu/pair?code=ABCD-1234", "ABCD-1234"),
        ("https://kasir.mu/pair?code=ZZZZ-9999", "ZZZZ-9999"),
        (
            "https://staging.ozpos.my.id/pair?code=ABCD-1234",
            "ABCD-1234",
        ),
        ("https://ozpos.my.id/pair?code=0000-0000", "0000-0000"),
    ] {
        assert!(
            pairing_qr_url_ok(url, code),
            "the minted shape must pass: {url}"
        );
    }
}

/// A QR is rendered for the operator's PHONE to claim the session on, so
/// a smuggled host sends the phone to a foreign origin. Judged with a
/// real parser: a fragment, a backslash or userinfo ends the authority,
/// which puts the allowlisted name into the text while the phone dials
/// the attacker's host.
#[test]
fn pairing_qr_refuses_a_smuggled_host() {
    for url in [
        "https://evil.example/pair?code=ABCD-1234",
        "https://evil.example#.kasir.mu/pair?code=ABCD-1234",
        "https://evil.example\\.kasir.mu/pair?code=ABCD-1234",
        "https://app.kasir.mu@evil.example/pair?code=ABCD-1234",
        "https://kasir.mu.evil.example/pair?code=ABCD-1234",
        "https://evil.example/?next=https://kasir.mu/pair?code=ABCD-1234",
    ] {
        assert!(
            !pairing_qr_url_ok(url, "ABCD-1234"),
            "a smuggled host must be refused: {url}"
        );
    }
}

/// Everything else the allowlist does not spell is refused: another
/// scheme, a non-standard port, extra query terms, another path, and a
/// QR carrying a different code than the session (which would hand the
/// phone to somebody else's pairing).
#[test]
fn pairing_qr_refuses_off_shape_urls_and_a_code_mismatch() {
    for (url, code) in [
        ("http://app.kasir.mu/pair?code=ABCD-1234", "ABCD-1234"),
        ("https://app.kasir.mu:8443/pair?code=ABCD-1234", "ABCD-1234"),
        (
            "https://app.kasir.mu/pair?code=ABCD-1234&next=evil",
            "ABCD-1234",
        ),
        ("https://app.kasir.mu/pair", "ABCD-1234"),
        ("https://app.kasir.mu/pair?code=", "ABCD-1234"),
        ("https://app.kasir.mu/pair?code=ZZZZ-9999", "ABCD-1234"),
        ("https://app.kasir.mu/claim?code=ABCD-1234", "ABCD-1234"),
        ("", "ABCD-1234"),
    ] {
        assert!(
            !pairing_qr_url_ok(url, code),
            "off-shape URL must be refused: {url:?}"
        );
    }
}

/// Whitespace and control characters are refused outright rather than
/// left for the URL parser to strip into a string the operator's phone
/// would never dial.
#[test]
fn pairing_qr_refuses_whitespace_and_control_characters() {
    for url in [
        " https://app.kasir.mu/pair?code=ABCD-1234",
        "https://app.kasir.mu/pair?code=ABCD-1234 ",
        "https://app.kasir.mu/pair?code=ABCD\t-1234",
        "https://app.kasir.mu/pair?code=ABCD-1234\n",
    ] {
        assert!(
            !pairing_qr_url_ok(url, "ABCD-1234"),
            "whitespace/control must be refused: {url:?}"
        );
    }
}
