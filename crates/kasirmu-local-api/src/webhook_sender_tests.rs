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

async fn receiver(status: u16, extra_headers: &'static str) -> (u16, Arc<Mutex<String>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(String::new()));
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
