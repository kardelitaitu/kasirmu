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

#[test]
fn browser_url_refuses_local_and_single_label_hosts() {
    // The IP/localhost arms above judge literal loopback/LAN
    // targets, but a server-supplied consent URL can name the same
    // LAN by name: a single label resolves through the machine's
    // search domains / hosts file (`router`, `nas`), `.local` is
    // mDNS (RFC 6762), `.internal` is reserved for private use and
    // `.home.arpa` is the home-network special-use domain
    // (RFC 8375). Neither producer -- Google Images search nor the
    // Google consent endpoint -- ever names such a host, so there
    // is no legitimate local target to keep working. Empty labels
    // (`localhost..`, `example..com`) are refused with them: they
    // are not well-formed public names, and resolver handling of
    // them varies by OS.
    for url in [
        "https://router/admin",
        "https://nas:8443/admin",
        "https://printer.local/admin",
        "https://pos.internal/admin",
        "https://router.home.arpa/admin",
        // The special-use root itself is two labels, so the
        // single-label arm does not catch it and a suffix-only
        // `.home.arpa` check misses it: it still names the home
        // network, never a public producer host.
        "https://home.arpa/admin",
        "https://home.arpa./admin",
        "https://localhost../admin",
        "https://example..com/auth",
    ] {
        assert!(validated_browser_url(url).is_err(), "must refuse {url:?}");
    }
}

#[test]
fn browser_url_refuses_reserved_special_use_tlds() {
    // The local/single-label arm refuses names that can only mean
    // this machine or its LAN, but the other reserved special-use
    // TLDs slipped through: `.test`, `.invalid` and `.example`
    // (RFC 6761), `.onion` (RFC 7686) and `.alt` (RFC 9476) are
    // never public hosts, so a server-supplied consent URL naming
    // one can only be aiming the opener at a local resolver/hosts
    // entry (`.test` is the conventional LAN/dev suffix) or at an
    // onion service. Neither producer names such a host. A public
    // host merely containing a reserved label stays allowed: the
    // judgement is on the TLD, not on any label.
    for url in [
        "https://router.test/admin",
        "https://pos.invalid/admin",
        "https://accounts.example/auth",
        "https://example.onion/auth",
        "https://pos.alt/admin",
        "https://router.test./admin",
    ] {
        assert!(validated_browser_url(url).is_err(), "must refuse {url:?}");
    }
    assert_eq!(
        validated_browser_url("https://test.accounts.google.com/auth").unwrap(),
        "https://test.accounts.google.com/auth"
    );
}
