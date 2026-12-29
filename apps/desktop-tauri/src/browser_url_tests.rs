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
