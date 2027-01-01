//! Unit tests for the shared self-update trust boundary.
//!
//! Moved from the tablet shell's updater tests when the guards were
//! extracted into the bridge; the shell keeps the decide-update refusals
//! and the source pins that prove its commands call these guards before
//! any network or filesystem work.

use super::*;

#[test]
fn update_urls_must_be_https_outside_loopback() {
    for trusted in [
        "https://github.com/kardelitaitu/kasirmu/releases/download/v1/a.apk",
        "https://example.com/a.apk?token=abc",
        "http://127.0.0.1:8080/a.apk",
        "http://localhost:8080/latest-android.json",
        "http://[::1]:8080/a.apk",
        // Host parsing lowercases, so the loopback name still matches.
        "http://LOCALHOST:8080/a.apk",
    ] {
        assert!(update_url_is_trusted(trusted), "{trusted} must be trusted");
        assert!(validate_update_url(trusted, "APK download").is_ok());
    }
    for refused in [
        "http://example.com/a.apk",
        "http://192.168.1.10/a.apk",
        "ftp://example.com/a.apk",
        "file:///data/local/a.apk",
        "https://user:pass@example.com/a.apk",
        // Credentials refuse even on loopback HTTP: the guard is
        // credential-free first, loopback second.
        "http://user:pass@127.0.0.1:8080/a.apk",
        // A trailing dot is not the loopback name the guard names;
        // fail closed rather than guess at resolver behaviour.
        "http://localhost.:8080/a.apk",
        "https://example.com/a.apk ",
        " https://example.com/a.apk",
        "",
        "not a url",
        "//example.com/a.apk",
    ] {
        assert!(
            !update_url_is_trusted(refused),
            "{refused:?} must be refused"
        );
        match validate_update_url(refused, "APK download") {
            Err(BridgeError::Invalid(message)) => assert_eq!(
                message,
                "Refusing APK download URL that is not HTTPS (loopback HTTP excepted)"
            ),
            other => panic!("expected Invalid for {refused:?}, got {other:?}"),
        }
    }
    let oversized = format!("https://example.com/{}.apk", "a".repeat(MAX_UPDATE_URL_LEN));
    assert!(
        !update_url_is_trusted(&oversized),
        "oversized URL must be refused"
    );
}

#[test]
fn expected_digest_must_be_sha256_hex() {
    assert!(sha256_hex_is_well_formed(&"a".repeat(64)));
    assert!(validate_expected_sha256(&"a".repeat(64)).is_ok());
    assert!(validate_expected_sha256(&"0123456789ABCDEF".repeat(4)).is_ok());
    for refused in [
        "",
        "abc",
        &"a".repeat(63),
        &"a".repeat(65),
        &"g".repeat(64),
        &"a".repeat(64).replace('a', " "),
    ] {
        assert!(!sha256_hex_is_well_formed(refused));
        match validate_expected_sha256(refused) {
            Err(BridgeError::Invalid(message)) => assert_eq!(
                message,
                "Refusing APK download without a SHA-256 hex digest"
            ),
            other => panic!("expected Invalid for digest {refused:?}, got {other:?}"),
        }
    }
}

#[test]
fn a_chunk_crossing_the_expected_size_refuses_the_download() {
    // Exactly at the bound is the finished APK; one byte past it is not.
    assert!(!download_exceeded_expected(900, 100, 1000));
    assert!(download_exceeded_expected(900, 101, 1000));
    assert!(download_exceeded_expected(1000, 1, 1000));
    assert!(!download_exceeded_expected(1000, 0, 1000));
    // A partial already longer than the APK is poisoned before any request.
    assert!(download_exceeded_expected(1001, 0, 1000));
    // No stated size: no bound to enforce, checksum stays the arbiter.
    assert!(!download_exceeded_expected(u64::MAX - 1, 100, 0));
    // Saturating, never wrapping back under the bound.
    assert!(download_exceeded_expected(u64::MAX - 1, 100, 1000));
}

// ── slice 35a: the redirect policy, through a real client ───────────
//
// `update_redirect_policy` had no bridge test at all: the tablet shell
// only source-pins that its clients carry the policy, so deleting the
// trust check inside the closure would have failed nothing. A raw
// loopback server (the pattern `offline_tests.rs` uses, chosen over a
// mock HTTP crate this crate does not depend on) drives the policy
// through reqwest itself: follow a trusted hop, refuse a hop that
// leaves the trust boundary, and refuse once the hop budget is spent.
// The initial URL is loopback HTTP, which the guard trusts, so every
// refusal below is the redirect target's doing, not the first hop's.

/// Serve `routes` (path -> (status, location, body)) on loopback until
/// aborted, recording every request path in order.
async fn redirect_fixture(
    routes: std::collections::HashMap<String, (u16, Option<String>, String)>,
) -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_server = std::sync::Arc::clone(&seen);
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut request = Vec::new();
            let mut chunk = [0_u8; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            let request = String::from_utf8_lossy(&request);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();
            seen_server.lock().unwrap().push(path.clone());
            let (status, location, body) =
                routes
                    .get(&path)
                    .cloned()
                    .unwrap_or((404, None, String::default()));
            let location = location
                .map(|target| format!("Location: {target}\r\n"))
                .unwrap_or_default();
            let response = format!(
                "HTTP/1.1 {status} X\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (base, seen, server)
}

fn update_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(update_redirect_policy())
        .build()
        .unwrap()
}

/// The refusal reason reqwest wraps: the policy's own message rides in
/// the error source chain, not necessarily the top-level Display.
fn error_chain(error: &reqwest::Error) -> String {
    let mut chain = format!("{error}");
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        chain.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    chain
}

#[tokio::test]
async fn s35a_redirect_policy_follows_a_trusted_loopback_hop() {
    let routes = std::collections::HashMap::from([
        (
            "/start".to_string(),
            (302, Some("/final".to_string()), String::default()),
        ),
        (
            "/final".to_string(),
            (200, None, "manifest-bytes".to_string()),
        ),
    ]);
    let (base, seen, server) = redirect_fixture(routes).await;

    let response = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        update_client().get(format!("{base}/start")).send(),
    )
    .await
    .expect("the trusted redirect must not hang")
    .expect("a redirect that stays on loopback must be followed");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.text().await.unwrap(), "manifest-bytes");
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["/start", "/final"],
        "exactly the initial request and the one trusted hop"
    );
    server.abort();
}

#[tokio::test]
async fn s35a_redirect_policy_refuses_a_hop_leaving_the_trust_boundary() {
    // Plain HTTP off loopback, a LAN address, and HTTPS carrying
    // credentials: each would hand the manifest (and the digest in it)
    // to a party the initial URL never named.
    for target in [
        "http://example.com/a.apk",
        "http://192.168.1.10/a.apk",
        "https://user:pass@example.com/a.apk",
    ] {
        let routes = std::collections::HashMap::from([(
            "/start".to_string(),
            (302, Some(target.to_string()), String::default()),
        )]);
        let (base, seen, server) = redirect_fixture(routes).await;

        let error = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            update_client().get(format!("{base}/start")).send(),
        )
        .await
        .expect("the refused redirect must not hang")
        .expect_err("a redirect outside the trust boundary must refuse");
        assert!(
            error_chain(&error).contains("update redirect left HTTPS"),
            "{target}: the refusal must name the boundary, got {}",
            error_chain(&error)
        );
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            ["/start"],
            "{target}: the untrusted hop must never be requested"
        );
        server.abort();
    }
}

#[tokio::test]
async fn s35a_redirect_policy_follows_five_hops_then_refuses() {
    // The policy promises at most five hops: five redirects are
    // followed (six requests in total) and the sixth is refused
    // instead of looping a manifest fetch forever.
    let routes = std::collections::HashMap::from([(
        "/loop".to_string(),
        (302, Some("/loop".to_string()), String::default()),
    )]);
    let (base, seen, server) = redirect_fixture(routes).await;

    let error = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        update_client().get(format!("{base}/loop")).send(),
    )
    .await
    .expect("the redirect loop must not hang")
    .expect_err("a redirect loop must refuse once the hop budget is spent");
    assert!(
        error_chain(&error).contains("too many update redirects"),
        "the refusal must name the budget, got {}",
        error_chain(&error)
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        6,
        "the initial request plus exactly five followed hops"
    );
    server.abort();
}
