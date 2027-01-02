//! Unit tests for the desktop device-link client (super).

use super::*;

// ── the emailed-code path (ADR #54 §2.6) ─────────────────────────────

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn request_desktop_link_code_posts_the_account_address() {
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", r#"{"status":"sent"}"#.to_string());
    request_desktop_link_code(&origin, "key-abc", "mach-1", "owner@example.com")
        .await
        .expect("request");
    let request = server.join().expect("server thread");

    assert!(
        request.starts_with(&format!("POST {LINK_EMAIL_REQUEST_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(
        request.contains(r#""email":"owner@example.com""#),
        "the address the user typed must be what the server checks: {request}"
    );
    assert!(request.contains(r#""machine_id":"mach-1""#), "{request}");
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn consume_desktop_link_code_parses_the_verified_account() {
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"tenantId":"t-1","email":"owner@example.com","verified":true}"#.to_string(),
    );
    let account = consume_desktop_link_code(&origin, "key-abc", "mach-1", "654321")
        .await
        .expect("consume");
    let request = server.join().expect("server thread");

    assert_eq!(account.tenant_id, "t-1");
    assert_eq!(account.email, "owner@example.com");
    assert!(account.verified, "a spent code means a verified account");
    assert!(
        request.starts_with(&format!("POST {LINK_EMAIL_CONSUME_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(request.contains(r#""code":"654321""#), "{request}");
}

/// A 200 that reports `verified: false` is not a spent code: the
/// producer answers success only with `verified: true` and refuses a
/// bad/expired/spent code with a non-2xx, so a false verdict on a
/// success status is a contradictory body (server fault or a
/// hijacked origin replaying a success shape). Returning it as Ok
/// lets the shell store the terminal credential the body carries
/// and report the account linked when nothing was verified. The
/// refusal is Internal, not a field validation: the code may
/// already be spent server-side, so blaming the typed code would
/// send the operator to retype a code that can never work again.
#[cfg(feature = "sync-http")]
#[tokio::test]
async fn consume_desktop_link_code_refuses_an_unverified_success() {
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"tenantId":"t-1","email":"owner@example.com","verified":false,"terminal":{"issued":true,"terminalId":"mach-1","deviceSecret":"ds-1"}}"#
            .to_string(),
    );
    let outcome = consume_desktop_link_code(&origin, "key-abc", "mach-1", "654321").await;
    server.join().expect("server thread");
    match outcome {
        Err(LicenseError::Internal(_)) => {}
        other => panic!("an unverified success must be refused as internal, got {other:?}"),
    }
}

/// A 200 naming no account is not a link: both producers answer
/// success only with the tenant and address they proved, so a blank
/// tenant or email on a success status is a contradictory body
/// (server fault or a hijacked origin replaying a success shape).
/// Returning it as Ok is worse than a wrong display string: the
/// shells hand `tenant_id` to the credential store, where a blank
/// tenant on an unbound install is not refused and records no
/// binding, yet the issued terminal credential the body carries is
/// still stored -- the device syncs under a credential no account
/// was proven for, and no binding exists to judge the next link
/// against. Internal, not a field validation: the code may already
/// be spent server-side on either door.
#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_consume_success_naming_no_account_is_refused_on_both_doors() {
    for body in [
        r#"{"tenantId":"","provider":"google","email":"owner@example.com","terminal":{"issued":true,"terminalId":"mach-1","deviceSecret":"ds-1"}}"#,
        r#"{"tenantId":"t-1","provider":"google","email":"   "}"#,
    ] {
        let (origin, server) = one_shot_server("HTTP/1.1 200 OK", body.to_string());
        let reply = consume_desktop_link(&origin, "key-abc", "mach-1", "code-1").await;
        server.join().expect("server thread");
        assert!(
            matches!(reply, Err(LicenseError::Internal(_))),
            "blank identity must refuse: {body} -> {reply:?}"
        );
    }
    for body in [
        r#"{"tenantId":"  ","email":"owner@example.com","verified":true,"terminal":{"issued":true,"terminalId":"mach-1","deviceSecret":"ds-1"}}"#,
        r#"{"tenantId":"t-1","email":"","verified":true}"#,
    ] {
        let (origin, server) = one_shot_server("HTTP/1.1 200 OK", body.to_string());
        let reply = consume_desktop_link_code(&origin, "key-abc", "mach-1", "654321").await;
        server.join().expect("server thread");
        assert!(
            matches!(reply, Err(LicenseError::Internal(_))),
            "blank identity must refuse: {body} -> {reply:?}"
        );
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_refused_address_or_a_rate_limit_maps_to_a_field_error() {
    // Both are things the user can act on — retype the address, or wait — so neither may
    // collapse into the generic "could not link" failure the UI shows for an outage.
    for status in ["HTTP/1.1 403 Forbidden", "HTTP/1.1 429 Too Many Requests"] {
        let (origin, server) = one_shot_server(status, r#"{"error":"nope"}"#.to_string());
        let outcome =
            request_desktop_link_code(&origin, "key-abc", "mach-1", "owner@example.com").await;
        server.join().expect("server thread");
        match outcome {
            Err(LicenseError::Validation { field, .. }) => {
                assert_eq!(field, "email", "for {status}")
            }
            other => panic!("{status} must map to an email validation, got {other:?}"),
        }
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn the_terminal_credential_is_parsed_when_the_server_issues_one() {
    // Additive by design: absent means the link earned no credential, present means it did, and
    // the camelCase names are what the licence server writes.
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"tenantId":"t-1","email":"o@e.com","verified":true,"terminal":{"issued":true,"terminalId":"mach-1","deviceSecret":"ds-1"}}"#
            .to_string(),
    );
    let account = consume_desktop_link_code(&origin, "key-abc", "mach-1", "654321")
        .await
        .expect("consume");
    server.join().expect("server thread");

    let terminal = account.terminal.expect("a credential was issued");
    assert!(terminal.issued);
    assert_eq!(terminal.terminal_id.as_deref(), Some("mach-1"));
    assert_eq!(terminal.device_secret.as_deref(), Some("ds-1"));
    assert!(terminal.reason.is_none());

    // A reply carrying no credential leaves the field absent — an older server still parses.
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"tenantId":"t-2","email":"o@e.com","verified":true}"#.to_string(),
    );
    let bare = consume_desktop_link_code(&origin, "key-abc", "mach-1", "654321")
        .await
        .expect("consume");
    server.join().expect("server thread");
    assert!(bare.terminal.is_none(), "an older server must still parse");
}

/// Serve exactly one canned HTTP response and hand back the request the client sent.
///
/// Reads until the declared body length arrives: a single `read` can return only the
/// headers, and asserting on a half-read request is a flake waiting for load.
#[cfg(feature = "sync-http")]
fn one_shot_server(
    status_line: &'static str,
    body: String,
) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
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
        let request = String::from_utf8_lossy(&buffer).to_string();
        let response = format!(
            "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        request
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

/// The consent URL the producer mints for one attempt
/// (oauthAuthorizeURL in apps/license-server/web_oauth_google.go):
/// Google's endpoint, this attempt's state and S256 challenge,
/// identity-only scope, explicit account choice.
#[cfg(feature = "sync-http")]
fn producer_consent_url(state: &str, verifier: &str) -> String {
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id=client-1\
         &redirect_uri=https%3A%2F%2Flicense.example%2Fapi%2Fv1%2Fdesktop%2Flink%2Fgoogle%2Fcallback\
         &response_type=code&scope=openid+email+profile&state={state}\
         &code_challenge={}&code_challenge_method=S256&prompt=select_account",
        pkce_challenge(verifier)
    )
}

#[test]
fn pkce_challenge_matches_rfc7636_appendix_b() {
    // The RFC's own worked example. If this drifts, Google rejects every exchange with
    // invalid_grant — and a round-trip test against our own verifier would not notice.
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(
        pkce_challenge(verifier),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn generate_pkce_produces_a_usable_fresh_pair() {
    let first = generate_pkce();
    let second = generate_pkce();
    assert_eq!(first.challenge, pkce_challenge(&first.verifier));
    assert!(
        (43..=128).contains(&first.verifier.len()),
        "RFC 7636 requires 43-128 characters, got {}",
        first.verifier.len()
    );
    assert!(
        first
            .verifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c)),
        "the verifier uses only unreserved characters"
    );
    assert_ne!(
        first.verifier, second.verifier,
        "each attempt needs its own verifier"
    );
}

#[test]
fn pkce_debug_never_prints_the_verifier() {
    // The verifier is the secret half of the pair: a derived Debug would
    // leak it into any log line that formats a Pkce, letting a reader of
    // the log complete the exchange the challenge was meant to bind.
    let pair = Pkce {
        verifier: "SENTINEL-pkce-verifier".into(),
        challenge: "challenge-visible".into(),
    };
    let rendered = format!("{pair:?} {pair:#?}");
    assert!(
        !rendered.contains("SENTINEL-pkce-verifier"),
        "the verifier must never print: {rendered}"
    );
    assert!(
        rendered.contains("challenge-visible"),
        "the public challenge stays visible for diagnosis: {rendered}"
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn start_desktop_link_posts_the_verifier_and_returns_the_consent_url() {
    let consent_url = producer_consent_url("s-1", "verifier-1");
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        serde_json::json!({ "authorizeUrl": consent_url }).to_string(),
    );
    let url = start_desktop_link(
        &origin,
        "key-abc",
        "mach-1",
        "s-1",
        "verifier-1",
        "http://127.0.0.1:49152",
    )
    .await
    .expect("start");
    let request = server.join().expect("server thread");
    let lower = request.to_ascii_lowercase();

    assert_eq!(url, consent_url);
    assert!(
        request.starts_with(&format!("POST {LINK_START_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(
        lower.contains("authorization: bearer key-abc"),
        "the device key must authenticate the request: {request}"
    );
    // The verifier is the half that must reach the server; the challenge is what went
    // to Google inside the URL the server returned.
    assert!(
        request.contains(r#""code_verifier":"verifier-1""#),
        "{request}"
    );
    assert!(request.contains(r#""machine_id":"mach-1""#), "{request}");
    assert!(request.contains(r#""state":"s-1""#), "{request}");
    assert!(
        request.contains(r#""redirect_uri":"http://127.0.0.1:49152""#),
        "the loopback target must be sent verbatim: {request}"
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_consent_url_that_is_not_googles_is_refused() {
    // The producer mints exactly one shape: Google's consent endpoint
    // (apps/license-server/web_oauth_google.go googleAuthEndpoint).
    // The desktop opener accepts any public https host, so a success
    // body naming a foreign host -- plain, userinfo-confused, a
    // lookalike subdomain, fragment-smuggled, downgraded to http, or
    // on a non-default port -- would open a credential-harvesting
    // page in a flow the app itself started. Refuse every one here,
    // without echoing the supplied URL into the error.
    for authorize_url in [
        "https://evil.example/o/oauth2/v2/auth?state=s-1",
        "https://accounts.google.com@evil.example/o/oauth2/v2/auth?state=s-1",
        "https://accounts.google.com.evil.example/o/oauth2/v2/auth?state=s-1",
        "https://evil.example#@accounts.google.com/o/oauth2/v2/auth?state=s-1",
        "http://accounts.google.com/o/oauth2/v2/auth?state=s-1",
        "https://accounts.google.com:8443/o/oauth2/v2/auth?state=s-1",
        " https://accounts.google.com/o/oauth2/v2/auth?state=s-1",
        "   ",
    ] {
        let body = serde_json::json!({ "authorizeUrl": authorize_url }).to_string();
        let (origin, server) = one_shot_server("HTTP/1.1 200 OK", body);
        match start_desktop_link(
            &origin,
            "key-abc",
            "mach-1",
            "s-1",
            "verifier-1",
            "http://127.0.0.1:49152",
        )
        .await
        {
            Err(LicenseError::Internal(message)) => {
                assert!(
                    message.contains("consent URL"),
                    "{authorize_url:?} refused for the wrong reason: {message}"
                );
                assert!(
                    !message.contains("evil.example"),
                    "the refused URL must not be echoed: {message}"
                );
            }
            other => panic!("{authorize_url:?} must be refused, got {other:?}"),
        }
        server.join().expect("server thread");
    }
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_consent_url_for_another_attempt_is_refused() {
    // Host alone does not bind the consent to THIS attempt. The
    // producer mints exactly one parameter set
    // (oauthAuthorizeURL in apps/license-server/web_oauth_google.go,
    // called with this attempt's state and the S256 of its
    // verifier): a genuine Google URL carrying another flow's
    // state/challenge would bind the merchant's consent to that
    // flow's pending record -- another tenant/machine -- and a
    // widened scope or access_type would ask Google for more than
    // identity. Every deviation refuses, without echoing the URL.
    let challenge = pkce_challenge("verifier-1");
    let good = producer_consent_url("s-1", "verifier-1");
    for authorize_url in [
        good.replace("state=s-1", "state=attacker-state"),
        good.replace(&challenge, "attacker-challenge"),
        good.replace(&format!("&code_challenge={challenge}"), ""),
        format!("{good}&state=attacker-state"),
        good.replace(
            "scope=openid+email+profile",
            "scope=openid+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.readonly",
        ),
        format!("{good}&access_type=offline"),
        good.replace("code_challenge_method=S256", "code_challenge_method=plain"),
        good.replace("response_type=code", "response_type=token"),
        good.replace("&prompt=select_account", ""),
    ] {
        let body = serde_json::json!({ "authorizeUrl": authorize_url }).to_string();
        let (origin, server) = one_shot_server("HTTP/1.1 200 OK", body);
        match start_desktop_link(
            &origin,
            "key-abc",
            "mach-1",
            "s-1",
            "verifier-1",
            "http://127.0.0.1:49152",
        )
        .await
        {
            Err(LicenseError::Internal(message)) => {
                assert!(
                    message.contains("consent URL"),
                    "{authorize_url:?} refused for the wrong reason: {message}"
                );
                assert!(
                    !message.contains("attacker"),
                    "the refused URL must not be echoed: {message}"
                );
            }
            other => panic!("{authorize_url:?} must be refused, got {other:?}"),
        }
        server.join().expect("server thread");
    }

    // The producer's own shape, bound to this attempt, is accepted
    // verbatim.
    let body = serde_json::json!({ "authorizeUrl": good }).to_string();
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", body);
    let url = start_desktop_link(
        &origin,
        "key-abc",
        "mach-1",
        "s-1",
        "verifier-1",
        "http://127.0.0.1:49152",
    )
    .await
    .expect("the producer shape must be accepted");
    server.join().expect("server thread");
    assert_eq!(url, good);
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn consume_desktop_link_parses_the_linked_account() {
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"tenantId":"t-1","provider":"google","email":"owner@example.com"}"#.to_string(),
    );
    let account = consume_desktop_link(&origin, "key-abc", "mach-1", "code-1")
        .await
        .expect("consume");
    let request = server.join().expect("server thread");

    assert_eq!(account.tenant_id, "t-1");
    assert_eq!(account.provider, "google");
    assert_eq!(account.email, "owner@example.com");
    assert!(
        request.starts_with(&format!("POST {LINK_CONSUME_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(request.contains(r#""link_code":"code-1""#), "{request}");
    assert!(request.contains(r#""machine_id":"mach-1""#), "{request}");
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn consume_maps_a_refused_code_to_a_field_error_and_an_outage_to_internal() {
    // A refused code is the expected failure and must be actionable in the wizard:
    // "that link expired, start again" is a different message from "the server is down".
    let (origin, server) = one_shot_server(
        "HTTP/1.1 400 Bad Request",
        r#"{"error":"invalid or expired link code"}"#.to_string(),
    );
    let refused = consume_desktop_link(&origin, "key-abc", "mach-1", "stale").await;
    server.join().expect("server thread");
    match refused {
        Err(LicenseError::Validation { field, .. }) => assert_eq!(field, "link_code"),
        other => panic!("a 400 must map to a link_code validation error, got {other:?}"),
    }

    let (origin, server) = one_shot_server("HTTP/1.1 503 Service Unavailable", "{}".to_string());
    let outage = consume_desktop_link(&origin, "key-abc", "mach-1", "code-1").await;
    server.join().expect("server thread");
    assert!(
        matches!(outage, Err(LicenseError::Internal(_))),
        "a 503 is an outage, not a bad code: {outage:?}"
    );
}

// ── device-code pairing (ADR #56 §2.5 / §5 Q1) ────────────────────────

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn start_device_pairing_posts_machine_id_and_returns_session() {
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"code":"ABCD-1234","poll_token":"token-xyz","expires_at":"2026-10-04T12:00:00Z","qr_url":"https://kasir.mu/pair?code=ABCD-1234"}"#.to_string(),
    );
    let session = start_device_pairing(&origin, "mach-tablet-1", "Tablet 1")
        .await
        .expect("start pairing");
    let request = server.join().expect("server thread");

    assert!(
        request.starts_with(&format!("POST {PAIRING_START_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(
        request.contains(r#""machine_id":"mach-tablet-1""#),
        "{request}"
    );
    assert!(request.contains(r#""device_name":"Tablet 1""#), "{request}");
    assert_eq!(session.code, "ABCD-1234");
    assert_eq!(session.poll_token, "token-xyz");
    assert_eq!(session.qr_url, "https://kasir.mu/pair?code=ABCD-1234");
    // The poll token is the terminal's proof of identity for the rest of the pairing;
    // the Debug impl is what a log line would print, so it must not carry it.
    let printed = format!("{session:?}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(!printed.contains("token-xyz"), "{printed}");
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn poll_device_pairing_parses_pending_and_claimed() {
    // 1. Pending
    let (origin, server) =
        one_shot_server("HTTP/1.1 200 OK", r#"{"status":"pending"}"#.to_string());
    let poll_res = poll_device_pairing(&origin, "token-xyz")
        .await
        .expect("poll pending");
    let request = server.join().expect("server thread");

    assert!(request.starts_with(&format!("POST {PAIRING_POLL_PATH} ")));
    assert!(request.contains(r#""poll_token":"token-xyz""#));
    assert_eq!(poll_res.status, "pending");
    assert!(poll_res.tenant_id.is_none());

    // 2. Claimed with terminal credentials
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"status":"claimed","tenant_id":"tenant-99","email":"owner@kasir.mu","terminal":{"issued":true,"terminalId":"mach-tablet-1","deviceSecret":"sec-123"}}"#.to_string(),
    );
    let claimed_res = poll_device_pairing(&origin, "token-xyz")
        .await
        .expect("poll claimed");
    server.join().expect("server thread");

    assert_eq!(claimed_res.status, "claimed");
    assert_eq!(claimed_res.tenant_id.as_deref(), Some("tenant-99"));
    assert_eq!(claimed_res.email.as_deref(), Some("owner@kasir.mu"));
    let term = claimed_res.terminal.expect("terminal payload present");
    assert!(term.issued);
    assert_eq!(term.terminal_id.as_deref(), Some("mach-tablet-1"));
    assert_eq!(term.device_secret.as_deref(), Some("sec-123"));
    // Same rule for the terminal secret, and the fields that must still print (so a
    // redaction bug cannot be hidden by a Debug impl that prints nothing at all).
    let printed = format!("{term:?}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(!printed.contains("sec-123"), "{printed}");
    assert!(printed.contains("mach-tablet-1"), "{printed}");
}

#[test]
fn generate_link_state_is_long_unguessable_and_fresh() {
    let first = generate_link_state();
    let second = generate_link_state();
    // 64 hex characters: 244 bits, at the server's opaque-token ceiling.
    assert_eq!(first.len(), 64, "{first}");
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
    assert_ne!(first, second, "each attempt gets its own state");
}

// ── the email account path (website-plan.md §5/§11) ──────────────────
//
// These three POSTs are the only way a merchant signs in without a browser, and
// the wizard's whole account step rests on their error mapping: a refusal has to
// arrive as a FIELD error (retype the code / the password / the address) while an
// outage has to stay an Internal, or the UI tells the operator to retype something
// that was never wrong.

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn request_web_login_code_posts_the_address_and_swallows_the_reply() {
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", r#"{"status":"sent"}"#.to_string());
    request_web_login_code(&origin, "owner@kasir.mu")
        .await
        .expect("request the sign-in code");
    let request = server.join().expect("server thread");

    assert!(
        request.starts_with(&format!("POST {WEB_OTP_REQUEST_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(
        request.contains(r#""email":"owner@kasir.mu""#),
        "the address typed in the wizard must be the one the server mails: {request}"
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn verify_web_login_code_returns_the_session_token() {
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", r#"{"token":"tok-9"}"#.to_string());
    let session = verify_web_login_code(&origin, "owner@kasir.mu", "123456")
        .await
        .expect("spend the code");
    let request = server.join().expect("server thread");

    assert_eq!(session.token, "tok-9");
    assert!(
        request.starts_with(&format!("POST {WEB_OTP_VERIFY_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(request.contains(r#""code":"123456""#), "{request}");
    // The debug impl redacts the token: a secret-named field must never print.
    assert!(!format!("{session:?}").contains("tok-9"));
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn login_web_password_posts_the_address_and_the_password() {
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", r#"{"token":"tok-pw"}"#.to_string());
    let session = login_web_password(&origin, "owner@kasir.mu", "s3cret-pw")
        .await
        .expect("password sign-in");
    let request = server.join().expect("server thread");

    assert_eq!(session.token, "tok-pw");
    assert!(
        request.starts_with(&format!("POST {WEB_LOGIN_PASSWORD_PATH} ")),
        "unexpected request line: {request}"
    );
    assert!(request.contains(r#""email":"owner@kasir.mu""#), "{request}");
    assert!(request.contains(r#""password":"s3cret-pw""#), "{request}");
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_sessionless_sign_in_success_is_refused_on_both_doors() {
    // The wizard completes the account step on any Ok and never reads
    // the token, so a 200 carrying an empty or blank token is a
    // contradictory success: it would report sign-in complete with no
    // session behind it. Internal, not a field error -- the code or
    // password may already have been accepted server-side.
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", r#"{"token":""}"#.to_string());
    let reply = verify_web_login_code(&origin, "owner@kasir.mu", "123456").await;
    server.join().expect("server thread");
    assert!(
        matches!(reply, Err(LicenseError::Internal(_))),
        "empty token must refuse: {reply:?}"
    );

    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", r#"{"token":"   "}"#.to_string());
    let reply = login_web_password(&origin, "owner@kasir.mu", "s3cret-pw").await;
    server.join().expect("server thread");
    assert!(
        matches!(reply, Err(LicenseError::Internal(_))),
        "blank token must refuse: {reply:?}"
    );
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_refused_code_or_password_maps_to_its_own_field() {
    // A wrong or spent code is something the operator can retype, so it must not
    // collapse into the generic outage message.
    let (origin, server) = one_shot_server(
        "HTTP/1.1 401 Unauthorized",
        r#"{"error":"bad code"}"#.to_string(),
    );
    match verify_web_login_code(&origin, "owner@kasir.mu", "000000").await {
        Err(LicenseError::Validation { field, message }) => {
            assert_eq!(field, "code");
            assert!(message.contains("bad code"), "{message}");
        }
        other => panic!("a refused code must be a field error, got {other:?}"),
    }
    server.join().expect("server thread");

    let (origin, server) = one_shot_server(
        "HTTP/1.1 401 Unauthorized",
        r#"{"error":"bad password"}"#.to_string(),
    );
    match login_web_password(&origin, "owner@kasir.mu", "wrong").await {
        Err(LicenseError::Validation { field, .. }) => assert_eq!(field, "password"),
        other => panic!("a refused password must be a field error, got {other:?}"),
    }
    server.join().expect("server thread");

    // 503 is "no SMTP configured": the address cannot be mailed, so the wizard
    // offers the password route instead of asking the operator to retry.
    let (origin, server) = one_shot_server(
        "HTTP/1.1 503 Service Unavailable",
        r#"{"error":"smtp off"}"#.to_string(),
    );
    match request_web_login_code(&origin, "owner@kasir.mu").await {
        Err(LicenseError::Validation { field, .. }) => assert_eq!(field, "email"),
        other => panic!("an unmailable address must be an email field error, got {other:?}"),
    }
    server.join().expect("server thread");
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_server_fault_or_a_torn_body_stays_internal() {
    // 500 is an outage, not a mistyped password: no field may be blamed.
    let (origin, server) = one_shot_server(
        "HTTP/1.1 500 Internal Server Error",
        r#"{"error":"boom"}"#.to_string(),
    );
    match login_web_password(&origin, "owner@kasir.mu", "s3cret-pw").await {
        Err(LicenseError::Internal(message)) => {
            assert!(
                message.contains("500"),
                "the status must survive: {message}"
            );
        }
        other => panic!("a 500 must stay Internal, got {other:?}"),
    }
    server.join().expect("server thread");

    // A 200 whose body is not the session it promised: the call must name what it
    // was doing rather than returning a half-parsed account.
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", "not json at all".to_string());
    match verify_web_login_code(&origin, "owner@kasir.mu", "123456").await {
        Err(LicenseError::Internal(message)) => {
            assert!(message.contains("sign-in code response"), "{message}");
        }
        other => panic!("a torn body must be Internal, got {other:?}"),
    }
    server.join().expect("server thread");

    // The password route names ITSELF in the same failure, so a log line says which
    // of the two sign-ins tore rather than leaving one message for both.
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", "[]".to_string());
    match login_web_password(&origin, "owner@kasir.mu", "s3cret-pw").await {
        Err(LicenseError::Internal(message)) => {
            assert!(message.contains("password sign-in response"), "{message}");
        }
        other => panic!("a torn password body must be Internal, got {other:?}"),
    }
    server.join().expect("server thread");

    // Nothing listening: a refused connection is an outage too, and the message has
    // to carry the base URL the wizard was configured with.
    match request_web_login_code("http://127.0.0.1:1", "owner@kasir.mu").await {
        Err(LicenseError::Internal(message)) => {
            assert!(message.contains("http://127.0.0.1:1"), "{message}");
        }
        other => panic!("a refused connection must be Internal, got {other:?}"),
    }
}

// ── pre-activation, and the outsides of the pairing calls ─────────────

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn an_unactivated_device_starts_and_finishes_a_link_without_a_key() {
    // A device that has not been activated yet has no key, and the server must be told
    // that explicitly: the flag is what lets it answer "link me first" instead of
    // reading an empty bearer as a broken tenant. Both calls carry it.
    let consent_url = producer_consent_url("state-1", "verifier-1");
    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        serde_json::json!({ "authorizeUrl": consent_url }).to_string(),
    );
    let url = start_desktop_link(
        &origin,
        "",
        "mach-1",
        "state-1",
        "verifier-1",
        "http://127.0.0.1:9/cb",
    )
    .await
    .expect("start the link");
    let request = server.join().expect("server thread");

    assert_eq!(url, consent_url);
    assert!(request.contains(r#""pre_activation":true"#), "{request}");
    assert!(
        !request.to_ascii_lowercase().contains("authorization:"),
        "there is no key to send: {request}"
    );

    let (origin, server) = one_shot_server(
        "HTTP/1.1 200 OK",
        r#"{"tenantId":"t-1","provider":"google","email":"owner@example.com"}"#.to_string(),
    );
    let account = consume_desktop_link(&origin, "", "mach-1", "code-1")
        .await
        .expect("consume the link");
    let request = server.join().expect("server thread");

    assert_eq!(account.tenant_id, "t-1");
    assert!(request.contains(r#""pre_activation":true"#), "{request}");
}

#[cfg(feature = "sync-http")]
#[tokio::test]
async fn a_torn_link_reply_or_an_unreachable_pairing_is_internal() {
    // A 200 whose body is not the reply that was promised: the error must name the
    // step, or a log line cannot tell which call broke.
    let (origin, server) = one_shot_server("HTTP/1.1 200 OK", "not json".to_string());
    match start_desktop_link(
        &origin,
        "key-abc",
        "mach-1",
        "s",
        "v",
        "http://127.0.0.1:9/cb",
    )
    .await
    {
        Err(LicenseError::Internal(message)) => {
            assert!(message.contains("link start response"), "{message}");
        }
        other => panic!("a torn start reply must be Internal, got {other:?}"),
    }
    server.join().expect("server thread");

    // Nothing listening: a refused connection must carry the deployment the wizard was
    // configured against — "error sending request" alone is unactionable in the field.
    match start_device_pairing("http://127.0.0.1:1", "mach-1", "Tablet 1").await {
        Err(LicenseError::Internal(message)) => {
            assert!(message.contains("127.0.0.1:1"), "{message}");
        }
        other => panic!("a refused pairing start must be Internal, got {other:?}"),
    }
    match poll_device_pairing("http://127.0.0.1:1", "tok-xyz").await {
        Err(LicenseError::Internal(message)) => {
            assert!(message.contains("127.0.0.1:1"), "{message}");
        }
        other => panic!("a refused pairing poll must be Internal, got {other:?}"),
    }
}
