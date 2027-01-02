//! ADR-89 D5/D6 sender tests: signing, per-send SSRF classification
//! with a fake resolver, and a real loopback receiver.

use super::*;
use chrono::TimeZone;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap()
}

#[derive(Clone, Default)]
struct FakeResolver {
    answers: Arc<HashMap<String, Vec<IpAddr>>>,
}

impl Resolver for FakeResolver {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        _port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, ()>> + Send + 'a>> {
        let out = self.answers.get(host).cloned().ok_or(());
        Box::pin(async move { out })
    }
}

fn req(url: &str, class: DestinationClass) -> SendRequest {
    SendRequest {
        url: url.to_string(),
        class,
        own_ports: vec![3099],
        event_type: "sale.completed".to_string(),
        event_id: "evt_1".to_string(),
        delivery_id: "del_1".to_string(),
        store_id: "store-1".to_string(),
        body: br#"{"id":"evt_1"}"#.to_vec(),
        secret: "whsec_test".to_string(),
        now: now(),
    }
}

#[test]
fn signing_is_timestamped_and_verifies_within_window() {
    let header = signature_header("whsec_test", b"body", now());
    assert!(header.starts_with(&format!("t={},v1=", now().timestamp())));
    assert!(verify_signature("whsec_test", b"body", &header, now()));
    assert!(!verify_signature("whsec_test", b"other", &header, now()));
    assert!(!verify_signature("whsec_wrong", b"body", &header, now()));
    let late = now() + chrono::Duration::seconds(301);
    assert!(!verify_signature("whsec_test", b"body", &header, late));
    // Independent wire-format pin: HMAC over "<t>.<body>" computed
    // here, not via the signer, so dropping the timestamp from the
    // signed payload cannot pass by changing both sides.
    {
        use hmac::{Hmac, KeyInit, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(b"whsec_test").unwrap();
        mac.update(format!("{}.body", now().timestamp()).as_bytes());
        let expected = format!(
            "t={},v1={}",
            now().timestamp(),
            hex::encode(mac.finalize().into_bytes())
        );
        assert_eq!(header, expected);
    }
    let later = signature_header("whsec_test", b"body", now() + chrono::Duration::seconds(60));
    assert_ne!(header, later);
}

#[test]
fn classify_answers_any_answer_rule() {
    let public: IpAddr = "93.184.216.34".parse().unwrap();
    let private: IpAddr = "192.168.1.10".parse().unwrap();
    let metadata: IpAddr = "169.254.169.254".parse().unwrap();
    assert_eq!(
        classify_answers(DestinationClass::PublicHttps, "https", &[public, private]),
        Err("address_not_allowed")
    );
    assert!(classify_answers(DestinationClass::PublicHttps, "https", &[public]).is_ok());
    assert!(classify_answers(DestinationClass::Private, "https", &[public, private]).is_ok());
    assert_eq!(
        classify_answers(DestinationClass::Private, "https", &[metadata]),
        Err("address_not_allowed")
    );
    assert_eq!(
        classify_answers(DestinationClass::Private, "http", &[metadata]),
        Err("address_not_allowed")
    );
    assert_eq!(
        classify_answers(DestinationClass::Private, "http", &[public]),
        Err("address_not_allowed")
    );
    assert!(classify_answers(DestinationClass::Private, "http", &[private]).is_ok());
    assert_eq!(
        classify_answers(DestinationClass::Private, "https", &[]),
        Err("unresolvable")
    );
}

#[tokio::test]
async fn sender_refuses_mixed_dns_and_metadata_without_connecting() {
    let mut answers = HashMap::new();
    answers.insert(
        "hooks.example.com".to_string(),
        vec![
            "93.184.216.34".parse().unwrap(),
            "127.0.0.1".parse().unwrap(),
        ],
    );
    answers.insert(
        "meta.example.com".to_string(),
        vec!["169.254.169.254".parse().unwrap()],
    );
    let sender = ReqwestSender::new(FakeResolver {
        answers: Arc::new(answers),
    });
    let out = sender
        .send(req(
            "https://hooks.example.com/hook",
            DestinationClass::PublicHttps,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::Refused {
            code: "address_not_allowed"
        }
    );
    let out = sender
        .send(req(
            "https://meta.example.com/hook",
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::Refused {
            code: "address_not_allowed"
        }
    );
    let out = sender
        .send(req("http://127.0.0.1:3099/hook", DestinationClass::Private))
        .await;
    assert_eq!(
        out,
        SendOutcome::Refused {
            code: "own_listener_port"
        }
    );
}

#[tokio::test]
async fn sender_refuses_hostname_resolving_to_loopback_on_own_listener_port() {
    // Shape validation only sees the name: a .local (or any) hostname
    // that resolves to loopback must not reach the register itself
    // merely because the loopback spelling is a DNS answer rather
    // than a literal/localhost host.
    let (port, captured) = receiver(200, "").await;
    assert_ne!(port, 3099);
    let mut answers = HashMap::new();
    answers.insert(
        "hooks.local".to_string(),
        vec!["127.0.0.1".parse().unwrap()],
    );
    let sender = ReqwestSender::new(FakeResolver {
        answers: Arc::new(answers),
    });
    let mut own = req(
        &format!("http://hooks.local:{port}/hook"),
        DestinationClass::Private,
    );
    own.own_ports = vec![port];
    let out = sender.send(own).await;
    assert_eq!(
        out,
        SendOutcome::Refused {
            code: "own_listener_port"
        }
    );
    assert!(captured.lock().unwrap().is_empty());
    // Same name and loopback answer on a non-own port still delivers:
    // the refusal is the own-listener port, not loopback itself.
    let out = sender
        .send(req(
            &format!("http://hooks.local:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(out, SendOutcome::Delivered { status: 200 });
}

async fn receiver(status: u16, extra_headers: &'static str) -> (u16, Arc<Mutex<String>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(String::default()));
    let slot = captured.clone();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            *slot.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
            let resp = format!(
                "HTTP/1.1 {status} X\r\ncontent-length: 2\r\n{extra_headers}connection: close\r\n\r\nok"
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    (port, captured)
}

#[tokio::test]
async fn sender_delivers_signed_post_to_loopback_receiver() {
    let (port, captured) = receiver(200, "").await;
    let sender = ReqwestSender::new(SystemResolver);
    let out = sender
        .send(req(
            &format!("http://127.0.0.1:{port}/hook?token=abc"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(out, SendOutcome::Delivered { status: 200 });
    let raw = captured.lock().unwrap().clone();
    assert!(raw.starts_with("POST /hook?token=abc"), "{raw}");
    assert!(raw.contains("x-oz-event: sale.completed"), "{raw}");
    assert!(raw.contains("x-oz-event-id: evt_1"), "{raw}");
    assert!(raw.contains("x-oz-delivery-id: del_1"), "{raw}");
    let sig_line = raw
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("x-oz-signature:"))
        .expect("signature header");
    let header = sig_line.split_once(':').unwrap().1.trim();
    assert!(verify_signature(
        "whsec_test",
        br#"{"id":"evt_1"}"#,
        header,
        now()
    ));
}

#[tokio::test]
async fn sender_does_not_follow_redirect_to_loopback() {
    let (port, _captured) = receiver(302, "location: http://127.0.0.1:9/evil\r\n").await;
    let sender = ReqwestSender::new(SystemResolver);
    let out = sender
        .send(req(
            &format!("http://127.0.0.1:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::HttpFailure {
            status: 302,
            retry_after: None
        }
    );
}

#[tokio::test]
async fn sender_surfaces_retry_after_on_429() {
    let (port, _c) = receiver(429, "retry-after: 120\r\n").await;
    let sender = ReqwestSender::new(SystemResolver);
    let out = sender
        .send(req(
            &format!("http://127.0.0.1:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::HttpFailure {
            status: 429,
            retry_after: Some(Duration::from_secs(120))
        }
    );
}

#[tokio::test]
async fn sender_stamps_bound_store_header_when_body_store_is_default() {
    // ADR-89 residual (2): capture can stamp the canonical body
    // store_id "default" (no sale-row store, primary location is
    // the baseline row), and the body is byte-identical across
    // attempts, so the receiver-distinguishable binding travels
    // in X-OZ-Store-Id from the endpoint's bound store instead.
    let body = br#"{"id":"evt_1","type":"sale.completed","store_id":"default","entity_id":"s1","data":{}}"#
        .to_vec();
    let sender = ReqwestSender::new(SystemResolver);
    let mut raws = Vec::new();
    for attempt in 0..2 {
        let (port, captured) = receiver(200, "").await;
        let mut request = req(
            &format!("http://127.0.0.1:{port}/hook"),
            DestinationClass::Private,
        );
        request.body = body.clone();
        request.now = now() + chrono::Duration::seconds(attempt * 3600);
        let out = sender.send(request).await;
        assert_eq!(out, SendOutcome::Delivered { status: 200 });
        raws.push(captured.lock().unwrap().clone());
    }
    for raw in &raws {
        assert!(raw.contains("x-oz-store-id: store-1"), "{raw}");
        assert!(!raw.contains("x-oz-store-id: default"), "{raw}");
        // Canonical body untouched: still reads "default".
        assert!(raw.contains(r#""store_id":"default""#), "{raw}");
    }
    // Header stable across retries; signature re-stamped per attempt.
    let sig = |raw: &str| {
        raw.lines()
            .find(|l| l.to_ascii_lowercase().starts_with("x-oz-signature:"))
            .unwrap()
            .to_string()
    };
    assert_ne!(sig(&raws[0]), sig(&raws[1]));
}

#[tokio::test]
async fn sender_refuses_unusable_store_id_without_connecting() {
    // A tampered registry row must not panic the header builder
    // or smuggle a second header: refuse before any connection.
    let sender = ReqwestSender::new(SystemResolver);
    for bad in ["", "store-1\r\nx-evil: 1"] {
        let mut request = req("http://127.0.0.1:9/hook", DestinationClass::Private);
        request.store_id = bad.to_string();
        let out = sender.send(request).await;
        assert_eq!(
            out,
            SendOutcome::Refused {
                code: "invalid_store_id"
            },
            "store_id {bad:?}"
        );
    }
}

// ── Coverage slice B: refusal/error arms ─────────────────────────

#[test]
fn send_request_debug_redacts_url_and_secret() {
    let mut request = req(
        "https://hooks.example.com/hook?token=query-secret",
        DestinationClass::PublicHttps,
    );
    request.secret = "whsec_do_not_log".to_string();
    let debug = format!("{request:?}");
    assert!(!debug.contains("query-secret"), "{debug}");
    assert!(!debug.contains("hooks.example.com"), "{debug}");
    assert!(!debug.contains("whsec_do_not_log"), "{debug}");
    assert!(debug.contains("sale.completed"), "{debug}");
    assert!(debug.contains("store-1"), "{debug}");
    assert!(debug.contains("body_len"), "{debug}");
}

#[test]
fn error_code_is_stable_per_outcome() {
    assert_eq!(SendOutcome::Delivered { status: 204 }.error_code(), None);
    assert_eq!(
        SendOutcome::HttpFailure {
            status: 503,
            retry_after: None
        }
        .error_code()
        .as_deref(),
        Some("http_503")
    );
    assert_eq!(
        SendOutcome::Refused {
            code: "address_not_allowed"
        }
        .error_code()
        .as_deref(),
        Some("address_not_allowed")
    );
    assert_eq!(
        SendOutcome::Transport { code: "timeout" }
            .error_code()
            .as_deref(),
        Some("timeout")
    );
}

#[test]
fn verify_signature_rejects_malformed_headers_and_window_edges() {
    let header = signature_header("whsec_test", b"body", now());
    // Exactly at the ±300 s window edge still verifies; one
    // second past it does not, in either direction.
    for offset in [-300, 300] {
        assert!(
            verify_signature(
                "whsec_test",
                b"body",
                &header,
                now() + chrono::Duration::seconds(offset)
            ),
            "offset {offset}"
        );
    }
    for offset in [-301, 301] {
        assert!(
            !verify_signature(
                "whsec_test",
                b"body",
                &header,
                now() + chrono::Duration::seconds(offset)
            ),
            "offset {offset}"
        );
    }
    let v1 = header.split("v1=").nth(1).unwrap();
    for bad in [
        String::default(),
        "garbage".to_string(),
        format!("v1={v1}"),                             // no timestamp
        format!("t={}", now().timestamp()),             // no signature
        format!("t=notanumber,v1={v1}"),                // unparseable t
        format!("t={},v1=", now().timestamp()),         // empty v1
        format!("t={},v1=abcd", now().timestamp()),     // short v1
        format!("t={},v1={}00", now().timestamp(), v1), // long v1
        // A later unparseable t overwrites the good one: refuse.
        format!("t={},v1={v1},t=oops", now().timestamp()),
        // Extreme timestamps refuse, never overflow the window
        // subtraction (release overflow-checks panicked on it).
        format!("t={},v1={v1}", i64::MIN),
        format!("t={},v1={v1}", i64::MAX),
    ] {
        assert!(
            !verify_signature("whsec_test", b"body", &bad, now()),
            "header {bad:?} must not verify"
        );
    }
    // Unknown extra parts are ignored (forward compatibility),
    // the signed parts still decide.
    assert!(verify_signature(
        "whsec_test",
        b"body",
        &format!("{header},v0=legacy"),
        now()
    ));
}

#[test]
fn verify_signature_refuses_duplicate_timestamp_and_signature_keys() {
    // Twin of the cloud Stripe verifier fix (b8c4c91f5): this sender
    // emits exactly one `t=` and one `v1=` -- there is no rotation
    // duplication in this scheme -- so a second copy of either key is
    // an ambiguous header. Last-wins silently picks which timestamp
    // freshness and the HMAC preimage are judged against (and which
    // signature is compared), a parser differential against any other
    // reader of the header. Refuse the ambiguity outright, in either
    // order and even when both copies agree; the genuine single-key
    // header still verifies.
    let header = signature_header("whsec_test", b"body", now());
    let t = now().timestamp();
    let v1 = header.split("v1=").nth(1).unwrap();
    assert!(verify_signature("whsec_test", b"body", &header, now()));
    for bad in [
        // Stale first, fresh (signed) last: last-wins accepted this.
        format!("t={},t={t},v1={v1}", t - 3600),
        // Fresh (signed) first, stale last.
        format!("t={t},t={},v1={v1}", t - 3600),
        // Both copies identical and correctly signed: still a shape
        // the sender never emits.
        format!("t={t},t={t},v1={v1}"),
        // An unparseable first `t` must not be overwritten by a good
        // second one.
        format!("t=oops,t={t},v1={v1}"),
        // Duplicate `v1`: a wrong first copy must not be overwritten
        // by the good one, nor identical copies accepted.
        format!("t={t},v1={},v1={v1}", "0".repeat(64)),
        format!("t={t},v1={v1},v1={v1}"),
    ] {
        assert!(
            !verify_signature("whsec_test", b"body", &bad, now()),
            "duplicate key must refuse: {bad:?}"
        );
    }
}

#[test]
fn classify_answers_table_across_classes_and_schemes() {
    let cases: &[(&str, DestinationClass, &str, bool)] = &[
        // PublicHttps: only public answers, any scheme string.
        (
            "93.184.216.34",
            DestinationClass::PublicHttps,
            "https",
            true,
        ),
        ("10.0.0.5", DestinationClass::PublicHttps, "https", false),
        ("127.0.0.1", DestinationClass::PublicHttps, "https", false),
        ("[::1]", DestinationClass::PublicHttps, "https", false),
        ("100.64.1.1", DestinationClass::PublicHttps, "https", false),
        ("0.0.0.0", DestinationClass::PublicHttps, "https", false),
        ("224.0.0.1", DestinationClass::PublicHttps, "https", false),
        // Private + https: public and private both allowed,
        // always-blocked never.
        ("93.184.216.34", DestinationClass::Private, "https", true),
        ("172.16.0.9", DestinationClass::Private, "https", true),
        ("[fd00::1]", DestinationClass::Private, "https", true),
        ("169.254.169.254", DestinationClass::Private, "https", false),
        ("[fe80::1]", DestinationClass::Private, "https", false),
        // Private + http: private/loopback only — a public answer
        // is a rebind, blocked space stays blocked.
        ("127.0.0.1", DestinationClass::Private, "http", true),
        ("192.168.0.2", DestinationClass::Private, "http", true),
        ("[::1]", DestinationClass::Private, "http", true),
        ("93.184.216.34", DestinationClass::Private, "http", false),
        ("100.64.1.1", DestinationClass::Private, "http", false),
        // IPv4-mapped IPv6 classifies as the embedded IPv4.
        (
            "[::ffff:127.0.0.1]",
            DestinationClass::Private,
            "http",
            true,
        ),
        (
            "[::ffff:169.254.169.254]",
            DestinationClass::Private,
            "https",
            false,
        ),
    ];
    for (raw, class, scheme, allowed) in cases {
        let ip: IpAddr = raw.trim_matches(['[', ']']).parse().unwrap();
        let verdict = classify_answers(*class, scheme, &[ip]);
        assert_eq!(
            verdict.is_ok(),
            *allowed,
            "{raw} class {class:?} scheme {scheme}: {verdict:?}"
        );
        if !allowed {
            assert_eq!(verdict, Err("address_not_allowed"));
        }
    }
    // One blocked answer anywhere in the set refuses the whole
    // send, even trailing a good first answer (any-answer rule).
    let good: IpAddr = "93.184.216.34".parse().unwrap();
    let blocked: IpAddr = "169.254.169.254".parse().unwrap();
    assert_eq!(
        classify_answers(DestinationClass::Private, "https", &[good, blocked]),
        Err("address_not_allowed")
    );
}

#[test]
fn parse_retry_after_delta_date_and_garbage() {
    assert_eq!(
        parse_retry_after("120", now()),
        Some(Duration::from_secs(120))
    );
    assert_eq!(parse_retry_after(" 0 ", now()), Some(Duration::ZERO));
    // HTTP-date form, future and past.
    let future = (now() + chrono::Duration::seconds(90)).to_rfc2822();
    assert_eq!(
        parse_retry_after(&future, now()),
        Some(Duration::from_secs(90))
    );
    let past = (now() - chrono::Duration::seconds(90)).to_rfc2822();
    assert_eq!(parse_retry_after(&past, now()), None);
    assert_eq!(
        parse_retry_after(&now().to_rfc2822(), now()),
        Some(Duration::ZERO)
    );
    for garbage in ["", "soon", "-5", "1.5", "120s"] {
        assert_eq!(parse_retry_after(garbage, now()), None, "{garbage:?}");
    }
}

#[tokio::test]
async fn system_resolver_resolves_localhost_and_refuses_unknown() {
    let answers = SystemResolver.resolve("localhost", 443).await.unwrap();
    assert!(!answers.is_empty());
    assert!(
        answers.iter().all(|ip| ip.is_loopback()),
        "localhost answers: {answers:?}"
    );
    assert!(
        SystemResolver
            .resolve("no-such-host.invalid", 443)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn sender_dns_failures_are_transport_not_refusal() {
    // Resolver error and empty answer set both surface as the
    // retryable `unresolvable` transport code, never a policy
    // refusal (the ledger code stays honest).
    let mut answers = HashMap::new();
    answers.insert("empty.example.com".to_string(), Vec::new());
    let sender = ReqwestSender::new(FakeResolver {
        answers: Arc::new(answers),
    });
    for host in ["missing.example.com", "empty.example.com"] {
        let out = sender
            .send(req(
                &format!("https://{host}/hook"),
                DestinationClass::PublicHttps,
            ))
            .await;
        assert_eq!(
            out,
            SendOutcome::Transport {
                code: "unresolvable"
            },
            "{host}"
        );
    }
}

#[tokio::test]
async fn sender_refuses_shape_and_blank_store_before_dns() {
    // Shape refusal passes the destination code through; a
    // whitespace-only store id is a valid header value but not a
    // usable binding, so it refuses too. Neither touches DNS:
    // the resolver table is empty and would answer Err.
    let sender = ReqwestSender::new(FakeResolver::default());
    let out = sender
        .send(req(
            "ftp://hooks.example.com/hook",
            DestinationClass::Private,
        ))
        .await;
    assert!(
        matches!(out, SendOutcome::Refused { .. }),
        "shape refusal expected, got {out:?}"
    );
    let mut request = req("http://127.0.0.1:9/hook", DestinationClass::Private);
    request.store_id = "   ".to_string();
    assert_eq!(
        sender.send(request).await,
        SendOutcome::Refused {
            code: "invalid_store_id"
        }
    );
}

#[tokio::test]
async fn sender_pins_vetted_hostname_answers() {
    // A hostname (not a literal) resolving to loopback in the
    // private class delivers through the pinned client; duplicate
    // answers dedupe instead of breaking the pin.
    let (port, captured) = receiver(204, "").await;
    let mut answers = HashMap::new();
    answers.insert(
        "hooks.local".to_string(),
        vec!["127.0.0.1".parse().unwrap(), "127.0.0.1".parse().unwrap()],
    );
    let sender = ReqwestSender::new(FakeResolver {
        answers: Arc::new(answers),
    });
    let out = sender
        .send(req(
            &format!("http://hooks.local:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(out, SendOutcome::Delivered { status: 204 });
    assert!(captured.lock().unwrap().contains("host: hooks.local"));
}

#[tokio::test]
async fn sender_connect_refused_is_transport_failure() {
    // Bind then drop to get a port nothing listens on.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let sender = ReqwestSender::new(SystemResolver);
    let out = sender
        .send(req(
            &format!("http://127.0.0.1:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::Transport {
            code: "connect_failed"
        }
    );
}

#[tokio::test]
async fn sender_caps_response_body_and_ignores_garbage_retry_after() {
    // A body far past the 64 KiB cap is read to the cap and
    // discarded; status still decides. A garbage Retry-After on
    // a 503 parses to None rather than failing the attempt.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let _ = sock.read(&mut buf).await;
            let body = "x".repeat(256 * 1024);
            let resp = format!(
                "HTTP/1.1 503 X\r\ncontent-length: {}\r\nretry-after: soon\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    let sender = ReqwestSender::new(SystemResolver);
    let out = sender
        .send(req(
            &format!("http://127.0.0.1:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::HttpFailure {
            status: 503,
            retry_after: None
        }
    );
}

#[tokio::test]
async fn sender_surfaces_retry_after_http_date() {
    let when = (now() + chrono::Duration::seconds(180)).to_rfc2822();
    // Leak is fine in a test: receiver wants a 'static header.
    let header: &'static str = Box::leak(format!("retry-after: {when}\r\n").into_boxed_str());
    let (port, _c) = receiver(503, header).await;
    let sender = ReqwestSender::new(SystemResolver);
    let out = sender
        .send(req(
            &format!("http://127.0.0.1:{port}/hook"),
            DestinationClass::Private,
        ))
        .await;
    assert_eq!(
        out,
        SendOutcome::HttpFailure {
            status: 503,
            retry_after: Some(Duration::from_secs(180))
        }
    );
}

/// Resolver that hangs forever (`delay: None`) or answers after a
/// scripted delay — the DNS-stall seam for the bound pins below.
struct ScriptedResolver {
    delay: Option<Duration>,
    answers: Vec<IpAddr>,
}

impl Resolver for ScriptedResolver {
    fn resolve<'a>(
        &'a self,
        _host: &'a str,
        _port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, ()>> + Send + 'a>> {
        let delay = self.delay;
        let answers = self.answers.clone();
        Box::pin(async move {
            match delay {
                Some(d) => tokio::time::sleep(d).await,
                None => std::future::pending::<()>().await,
            }
            Ok(answers)
        })
    }
}

/// A resolver that never answers must not stall delivery: DNS runs
/// BEFORE the reqwest client exists, so the client's 10 s timeout
/// does not cover it, and the drain awaits every claimed send — one
/// hanging lookup would hold the whole drain (and its 60 s leases)
/// indefinitely. The lookup itself must be bounded and fail with
/// the same classification as any other resolution failure.
#[tokio::test(start_paused = true)]
async fn hanging_dns_resolution_is_bounded_and_unresolvable() {
    let sender = ReqwestSender::new(ScriptedResolver {
        delay: None,
        answers: Vec::new(),
    });
    let task = tokio::spawn(async move {
        sender
            .send(req(
                "https://slow.example.com/hook",
                DestinationClass::PublicHttps,
            ))
            .await
    });
    // Let the spawned task register its DNS timer before advancing
    // paused time, or the bound starts after the advance.
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    // Just past the 5 s DNS bound (itself inside the 10 s HTTP
    // client timeout): DNS must have given up by now.
    tokio::time::advance(Duration::from_secs(6)).await;
    let out = tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .expect("send must give up on hanging DNS within its bound")
        .expect("send task panicked");
    assert_eq!(
        out,
        SendOutcome::Transport {
            code: "unresolvable"
        }
    );
}

/// The paired half: a slow resolver that answers inside the bound
/// still resolves — the fix must bound hanging DNS, not refuse
/// merely slow DNS. A blocked answer proves resolution completed
/// (refusal, not the `unresolvable` timeout classification)
/// without touching the network.
#[tokio::test(start_paused = true)]
async fn slow_dns_within_the_bound_still_resolves() {
    let sender = ReqwestSender::new(ScriptedResolver {
        delay: Some(Duration::from_secs(2)),
        answers: vec!["169.254.169.254".parse().unwrap()],
    });
    let task = tokio::spawn(async move {
        sender
            .send(req(
                "https://slow.example.com/hook",
                DestinationClass::PublicHttps,
            ))
            .await
    });
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    // At 1.5 s the 2 s lookup is still in flight: an over-tight
    // bound would already have refused it as `unresolvable`.
    tokio::time::advance(Duration::from_millis(1500)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(
        !task.is_finished(),
        "slow DNS must not be refused before it answers"
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    let out = tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .expect("slow-but-answering DNS must complete")
        .expect("send task panicked");
    assert_eq!(
        out,
        SendOutcome::Refused {
            code: "address_not_allowed"
        }
    );
}
