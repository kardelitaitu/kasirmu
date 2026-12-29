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
