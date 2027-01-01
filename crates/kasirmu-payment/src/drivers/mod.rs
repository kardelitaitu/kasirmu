/*
last audited 25-07-26 by RSA-Agent
crate: kasirmu-payment | status: SAFE | lint: CLEAN
findings: feature gates paddle/edc honest; live drivers mock/stripe/square/qris always compiled
next: none | perf: N/A
*/
//! Driver implementations for payment processors.
//!
//! - `mock` — in-memory mock for testing and offline demo
//! - `stripe` — live Stripe PaymentIntents integration
//! - `square` — live Square Payments API integration
//! - `qris` — Midtrans QRIS (Indonesian QR code standard)
//! - `paddle` — Paddle Billing integration (PLANNED — stub)
//!
//! Card-present terminals are not here. An EDC terminal is a device, so its
//! trait and drivers live in `kasirmu-hal` alongside every other device class;
//! see `crates/kasirmu-hal/src/traits/edc.rs`. What stays in this crate is the
//! processor layer — the acquirers and gateways above.

pub mod mock;
pub mod qris;
pub mod square;
pub mod stripe;

/// Paddle Billing payment processor — PLANNED (stub).
#[cfg(feature = "paddle")]
pub mod paddle;

/// Encode a gateway transaction/order id as ONE URL path segment.
///
/// Every driver interpolates the caller-supplied id into its request
/// path (`/payment_intents/{id}/cancel` and twins). Interpolated raw,
/// an id carrying `/capture?x=` re-aims the credentialed request at a
/// different endpoint of a different transaction — `void` POSTing to
/// the capture endpoint, the `/cancel` suffix demoted to a query
/// value — and `#` truncates the suffix the same way. Percent-encoding
/// keeps the id naming exactly one transaction: clean gateway ids
/// (Stripe `pi_…`, Square ids, Midtrans order ids) are unreserved
/// characters and pass through byte-identical, so no legitimate id
/// changes shape. A blank id refuses locally instead of addressing
/// the collection endpoint (`GET /payment_intents/`), and the dot
/// segments `.`/`..` are encoded too, since the unreserved set
/// leaves `.` bare and a bare `..` segment is path traversal the
/// URL parser normalises away before the request leaves.
pub(crate) fn gateway_id_segment(id: &str) -> Result<String, crate::error::PaymentError> {
    if foundation::identity::trimmed_identity_ref(Some(id)).is_none() {
        return Err(crate::error::PaymentError::InvalidResponse(
            "gateway transaction id is blank; refusing to address the collection endpoint".into(),
        ));
    }
    if id == "." || id == ".." {
        return Ok(id.replace('.', "%2E"));
    }
    Ok(foundation::sync_dto::encode_path_segment(id))
}

/// Build the hardened HTTP client every live gateway driver sends
/// through, or `None` when the builder itself fails.
///
/// The drivers bake the gateway credential into the client's default
/// `Authorization` header, so this client is a credential carrier:
/// `no_proxy` keeps env/system proxy config from receiving it (in
/// cleartext on an http base), and redirect `Policy::none()` keeps a
/// 3xx answer from re-aiming the charge/refund body — preserved
/// verbatim by a 307 — at a second origin (reqwest follows up to 10
/// hops by default and strips only its known sensitive headers
/// cross-host; default headers are the driver's own). The gateway
/// origin is fixed per driver; a redirect answer surfaces as its
/// status instead.
///
/// 10s connect / 30s total, the budget every driver already used:
/// timeouts are safe because charges carry idempotency keys and
/// refunds accept a caller-supplied key, so a timeout + retry cannot
/// double-charge or double-refund.
///
/// Fail-closed: a builder failure (TLS backend will not initialise)
/// is `None` and the driver's calls refuse with a network error. The
/// old fallback was a plain client — unbounded, proxy-honouring,
/// redirect-following, and missing the default auth header — so the
/// one path taken on a broken TLS stack was the path that could hand
/// the credential and body to a proxy or a redirect target.
pub(crate) fn hardened_payment_client(
    headers: reqwest::header::HeaderMap,
    driver: &'static str,
) -> Option<reqwest::Client> {
    finish_payment_client_build(
        reqwest::Client::builder()
            .default_headers(headers)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build(),
        driver,
    )
}

/// Map a builder result to the driver's client: success keeps the
/// hardened client, failure is `None` (calls refuse), never a plain
/// fallback. Split out so the failure arm the production builder
/// never takes in tests is the arm the tests pin.
fn finish_payment_client_build<E: std::fmt::Display>(
    built: Result<reqwest::Client, E>,
    driver: &'static str,
) -> Option<reqwest::Client> {
    built
        .map_err(|e| {
            tracing::error!(
                error = %e,
                driver,
                "could not build hardened HTTP client; gateway calls will refuse"
            );
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payment_clients_start_from_the_hardened_helper() {
        // Every live gateway driver (Square, Stripe, Midtrans QRIS)
        // bakes its credential into the client's default Authorization
        // header, so the shared helper is the one builder: `no_proxy`
        // + redirect `Policy::none()`, fail-closed on builder error.
        // A bare builder or plain client reappearing in a driver
        // would restore proxy honouring and redirect following for
        // the credential and the charge body. Pinned on source
        // because reqwest exposes neither config at runtime and
        // env-proxy proof would race parallel tests; the redirect
        // behaviour itself is proven live below.
        // Production slice only: this test module's own pin strings
        // would otherwise count as builder sites.
        let mod_src = include_str!("mod.rs").split("#[cfg(test)]").next().unwrap();
        assert!(
            mod_src.contains(".no_proxy()"),
            "the hardened helper must not honour env/system proxies"
        );
        assert!(
            mod_src.contains(".redirect(reqwest::redirect::Policy::none())"),
            "the hardened helper must not follow redirects"
        );
        assert_eq!(
            mod_src.matches("reqwest::Client::builder()").count(),
            1,
            "drivers/mod.rs must build clients only through the hardened helper"
        );
        for (name, src) in [
            ("square.rs", include_str!("square.rs")),
            ("stripe.rs", include_str!("stripe.rs")),
            ("qris.rs", include_str!("qris.rs")),
        ] {
            assert!(
                src.contains("super::hardened_payment_client("),
                "{name} must build its client through the hardened helper"
            );
            assert!(
                !src.contains("reqwest::Client::builder()"),
                "{name} must not build a client outside the hardened helper"
            );
            assert!(
                !src.contains("reqwest::Client::new()"),
                "{name} must not fall back to a plain Client::new()"
            );
        }
    }

    #[test]
    fn gateway_id_segment_is_always_one_segment() {
        // Deterministic generated ids over an alphabet carrying every
        // path-significant character: whatever the id, the encoded
        // form must stay one segment (no `/`, `?`, `#`, whitespace or
        // control), must not be a dot segment the URL parser would
        // normalise away, and must percent-decode back to the exact
        // id — encoding names the same transaction, never another.
        fn decode(segment: &str) -> String {
            let bytes = segment.as_bytes();
            let mut out = Vec::new();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'%' {
                    let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
                    out.push(u8::from_str_radix(hex, 16).unwrap());
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            String::from_utf8(out).unwrap()
        }
        let alphabet: &[u8] = b"ab09-._~/?#%\\ \t:@!$&'()*+,;=[]";
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for case in 0..2000 {
            let len = (next() % 24 + 1) as usize;
            let id: String = (0..len)
                .map(|_| alphabet[(next() as usize) % alphabet.len()] as char)
                .collect();
            if id.trim().is_empty() {
                assert!(gateway_id_segment(&id).is_err(), "case {case}: {id:?}");
                continue;
            }
            let segment = gateway_id_segment(&id).unwrap();
            assert!(
                !segment.is_empty() && segment != "." && segment != "..",
                "case {case}: {id:?} -> {segment:?}"
            );
            assert!(
                segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric()
                        || matches!(b, b'-' | b'.' | b'_' | b'~' | b'%')),
                "case {case}: {id:?} -> {segment:?} escapes its segment"
            );
            assert_eq!(decode(&segment), id, "case {case}");
        }
        // Clean gateway ids pass through byte-identical.
        for clean in ["pi_3N8xYz", "sq_payment-001", "QRIS-sale_001", "a.b~c"] {
            assert_eq!(gateway_id_segment(clean).unwrap(), clean);
        }
        // Dot segments and blanks: encoded or refused, never raw.
        assert_eq!(gateway_id_segment(".").unwrap(), "%2E");
        assert_eq!(gateway_id_segment("..").unwrap(), "%2E%2E");
        for blank in ["", " ", "\t\n"] {
            assert!(
                matches!(
                    gateway_id_segment(blank),
                    Err(crate::error::PaymentError::InvalidResponse(_))
                ),
                "{blank:?}"
            );
        }
    }

    #[test]
    fn every_driver_id_interpolation_goes_through_the_segment_encoder() {
        // Census pin: capture/void/refund/receipt (and QRIS status
        // polling) interpolate the id into a credentialed request
        // path in all three live drivers. A raw `/{transaction_id}`
        // or `/{order_id}` format reappearing in any driver is the
        // void-becomes-capture hole reopening on that surface, so
        // each file must route exactly its four id sites through
        // `gateway_id_segment` (plus its import).
        for (name, src) in [
            ("stripe.rs", include_str!("stripe.rs")),
            ("square.rs", include_str!("square.rs")),
            ("qris.rs", include_str!("qris.rs")),
        ] {
            assert!(
                !src.contains("/{transaction_id}") && !src.contains("/{order_id}"),
                "{name} interpolates a raw id into a request path"
            );
            assert_eq!(
                src.matches("gateway_id_segment(").count(),
                4,
                "{name} must encode all four id path sites"
            );
        }
    }

    #[test]
    fn payment_client_build_failure_fails_closed() {
        // A TLS backend that will not initialise must not fall back
        // to a plain client: unbounded, proxy-honouring and
        // redirect-following, with the gateway credential and charge
        // body re-aimable exactly when the TLS stack is broken.
        assert!(
            finish_payment_client_build::<&str>(Err("tls backend unavailable"), "Test").is_none(),
            "a builder failure must fail closed, never fall back to a plain client"
        );
        let client = finish_payment_client_build::<&str>(
            Ok(
                hardened_payment_client(reqwest::header::HeaderMap::new(), "Test")
                    .expect("the hardened client must build"),
            ),
            "Test",
        );
        assert!(client.is_some(), "a successful build keeps the client");
    }

    /// A 307 from the configured gateway origin must not re-aim the
    /// request — default Authorization header and charge body
    /// included — at a second origin.
    #[tokio::test]
    async fn hardened_payment_client_does_not_follow_redirect_to_second_origin() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        async fn capture_once(listener: tokio::net::TcpListener, response: String) -> String {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 4096];
            loop {
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf);
                        if let Some(head_end) = text.find("\r\n\r\n") {
                            let len: usize = text[..head_end]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .and_then(|v| v.trim().parse().ok())
                                })
                                .unwrap_or(0);
                            if buf.len() >= head_end + 4 + len {
                                break;
                            }
                        }
                    }
                }
            }
            let _ = sock.write_all(response.as_bytes()).await;
            let _ = sock.shutdown().await;
            String::from_utf8_lossy(&buf).into_owned()
        }

        let second = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let second_port = second.local_addr().unwrap().port();
        let second_task = tokio::spawn(capture_once(
            second,
            "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}".to_string(),
        ));
        let first = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let first_port = first.local_addr().unwrap().port();
        let first_task = tokio::spawn(capture_once(
            first,
            format!(
                "HTTP/1.1 307 Temporary Redirect\r\nlocation: http://127.0.0.1:{second_port}/charge\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            ),
        ));

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::AUTHORIZATION,
            reqwest::header::HeaderValue::from_static("Bearer gateway-key-for-redirect-test"),
        );
        let client = hardened_payment_client(headers, "Test").expect("client builds");
        let response = client
            .post(format!("http://127.0.0.1:{first_port}/charge"))
            .json(&serde_json::json!({"amount": 1000, "marker": "charge-body-marker"}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status().as_u16(),
            307,
            "a redirect answer surfaces as its status, never followed"
        );
        let first_request = first_task.await.unwrap();
        assert!(
            first_request
                .to_ascii_lowercase()
                .contains("authorization: bearer gateway-key-for-redirect-test"),
            "the charge must carry the credential to the configured origin: {first_request}"
        );
        assert!(
            first_request.contains("charge-body-marker"),
            "the charge must carry its body to the configured origin: {first_request}"
        );
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(300), second_task)
                .await
                .is_err(),
            "the second origin must receive neither credential nor body"
        );
    }
}
