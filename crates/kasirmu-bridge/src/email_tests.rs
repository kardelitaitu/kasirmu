//! Relocated email-command tests (Wave-F test relocation: moved out of
//! `apps/desktop-client/src/commands/email_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `email.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the bridge email fns exactly as the desktop
//! sibling module did. The desktop `tauri::test` mock app maps onto the
//! headless `TestBridge`; every assertion is unchanged.

use super::*;
use crate::testing::TestBridge;

// ── get_report_schedule ────────────────────────────────────────────

#[tokio::test]
async fn get_report_schedule_does_not_panic() {
    let tb = TestBridge::new();
    // The function should either return a default or an error — never panic.
    let _ = get_report_schedule(&tb.ctx()).await;
}

// ── send_test_report ──────────────────────────────────────────────

#[tokio::test]
async fn send_test_report_rejects_invalid_token() {
    let tb = TestBridge::new();
    let result = send_test_report(&tb.ctx(), "bogus-token").await;
    // Should fail because the session token is invalid.
    assert!(result.is_err(), "should fail with invalid session token");
}

/// Seed SMTP settings + a report schedule with `recipients` into the
/// bridge DB, returning a session token holding SETTINGS_EDIT.
async fn seed_test_report(tb: &TestBridge, recipients: Vec<String>) -> String {
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    let store = kasirmu_core::Store::new(&conn);
    store
        .save_smtp_config(&kasirmu_core::export::email_report::SmtpConfig {
            host: "127.0.0.1".into(),
            port: 2525,
            from: "sender@example.com".into(),
            ..Default::default()
        })
        .unwrap();
    store
        .save_report_schedule(&kasirmu_core::export::ReportScheduleConfig {
            recipients,
            ..Default::default()
        })
        .unwrap();
    token
}

/// Every recipient is parsed before the first send (f43aacc9d policy):
/// an invalid later address must refuse the whole test report by
/// position, never echoing any recipient address (PII) in the error.
/// The old loop sent to recipient 1 first (here: connection refused
/// on a closed loopback port) and only then discovered recipient 2,
/// embedding its address in the error string.
#[tokio::test]
async fn send_test_report_refuses_invalid_later_recipient_by_position_without_pii() {
    let tb = TestBridge::new();
    let token =
        seed_test_report(&tb, vec!["owner@example.com".into(), "not-an-email".into()]).await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
    assert!(!err.contains("not-an-email"), "{err}");
}

/// A blank later recipient is likewise refused by position before any
/// send, without echoing the earlier recipient's address.
#[tokio::test]
async fn send_test_report_refuses_blank_later_recipient_by_position_without_pii() {
    let tb = TestBridge::new();
    let token = seed_test_report(&tb, vec!["owner@example.com".into(), "  ".into()]).await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
}

// ── low15: recipient validation, schedule gates, loopback delivery ──

#[test]
fn low15_parse_recipients_validation() {
    // Empty input parses to an empty list (the caller substitutes the
    // from-address before this point; parsing itself must not invent one).
    assert_eq!(parse_recipients(&[]).unwrap(), []);

    // Trimming, display-name mailboxes, order, and duplicates preserved.
    let mailboxes = parse_recipients(&[
        "  owner@example.com ".into(),
        "Manager <manager@example.com>".into(),
        "owner@example.com".into(),
    ])
    .unwrap();
    let rendered: Vec<String> = mailboxes.iter().map(ToString::to_string).collect();
    assert_eq!(
        rendered,
        [
            "owner@example.com",
            "Manager <manager@example.com>",
            "owner@example.com"
        ]
    );

    // Failures name the position only — never the address (PII policy).
    let err = parse_recipients(&["not-an-email".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid recipient #1"), "{err}");
    assert!(!err.contains("not-an-email"), "{err}");

    let err = parse_recipients(&["owner@example.com".into(), "   ".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(err.contains("empty address"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
}

#[tokio::test]
async fn low15_report_schedule_round_trip_and_gates() {
    let tb = TestBridge::new();
    let settings_token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let reports_token = tb
        .token_granting(kasirmu_core::permissions::REPORTS_SCHEDULE)
        .await;
    let ctx = tb.ctx();

    // Nothing persisted: the gate-free read answers the default schedule.
    let default = get_report_schedule(&ctx).await.unwrap();
    assert!(!default.enabled);
    assert_eq!(default.cadence, "daily");
    assert_eq!(default.recipients, [] as [std::string::String; 0]);

    let config = kasirmu_core::export::ReportScheduleConfig {
        enabled: true,
        cadence: "weekly".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["owner@example.com".into()],
        send_at_time: "07:30".into(),
        timezone: "Asia/Jakarta".into(),
        lookback_days: 7,
    };
    save_report_schedule(&ctx, &settings_token, config.clone())
        .await
        .unwrap();

    let loaded = get_report_schedule(&ctx).await.unwrap();
    assert!(loaded.enabled);
    assert_eq!(loaded.cadence, "weekly");
    assert_eq!(loaded.recipients, ["owner@example.com"]);
    assert_eq!(loaded.send_at_time, "07:30");
    assert_eq!(loaded.timezone, "Asia/Jakarta");
    assert_eq!(loaded.lookback_days, 7);

    // The scoped read needs REPORTS_SCHEDULE specifically…
    let scoped = get_report_schedule_scoped(&ctx, &reports_token)
        .await
        .unwrap();
    assert_eq!(scoped.cadence, "weekly");
    let err = get_report_schedule_scoped(&ctx, &settings_token)
        .await
        .expect_err("settings:edit alone must not pass the reports gate");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );

    // …and saving needs SETTINGS_EDIT specifically; a denied save
    // leaves the persisted schedule untouched.
    let mut hijack = config.clone();
    hijack.cadence = "monthly".into();
    let err = save_report_schedule(&ctx, &reports_token, hijack)
        .await
        .expect_err("reports:schedule alone must not save");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    assert_eq!(get_report_schedule(&ctx).await.unwrap().cadence, "weekly");

    // Unknown sessions refuse both scoped entry points.
    assert!(matches!(
        get_report_schedule_scoped(&ctx, "low15-no-such-session").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        save_report_schedule(&ctx, "low15-no-such-session", config).await,
        Err(BridgeError::InvalidSession)
    ));
}

async fn low15_seed_report(
    tb: &TestBridge,
    smtp: kasirmu_core::export::email_report::SmtpConfig,
    recipients: Vec<String>,
) -> String {
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    let store = kasirmu_core::Store::new(&conn);
    store.save_smtp_config(&smtp).unwrap();
    store
        .save_report_schedule(&kasirmu_core::export::ReportScheduleConfig {
            recipients,
            ..Default::default()
        })
        .unwrap();
    kasirmu_core::Settings::set(&conn, "store.name", "Low15 Store").unwrap();
    token
}

fn low15_smtp(port: u16, from: &str) -> kasirmu_core::export::email_report::SmtpConfig {
    kasirmu_core::export::email_report::SmtpConfig {
        host: "127.0.0.1".into(),
        port,
        from: from.into(),
        // Plaintext loopback stub: the config default is TLS-on.
        use_tls: false,
        ..Default::default()
    }
}

#[tokio::test]
async fn low15_send_test_report_unconfigured_and_denied() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let view_token = tb
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    let ctx = tb.ctx();

    // No SMTP settings saved: a named refusal, not a connection attempt.
    let err = send_test_report(&ctx, &token)
        .await
        .expect_err("unconfigured SMTP must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("SMTP not configured")),
        "got {err:?}"
    );

    // The permission gate runs before config is even read.
    let err = send_test_report(&ctx, &view_token)
        .await
        .expect_err("sales:view must not send reports");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn low15_send_test_report_invalid_from_and_transport_refusal() {
    // Invalid from-address: refused by name of the field, before sending.
    let tb = TestBridge::new();
    let token = low15_seed_report(
        &tb,
        low15_smtp(2525, "not-an-address"),
        vec!["owner@example.com".into()],
    )
    .await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .expect_err("invalid from must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("Invalid from address")),
        "got {err:?}"
    );

    // Port 0 cannot deliver: the transport builder refusal surfaces
    // wrapped, instead of an opaque connect error at send time.
    let tb = TestBridge::new();
    let token = low15_seed_report(
        &tb,
        low15_smtp(0, "sender@example.com"),
        vec!["owner@example.com".into()],
    )
    .await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .expect_err("port 0 must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("SMTP transport failed")),
        "got {err:?}"
    );
}

// Loopback SMTP stub: plain unauthenticated SMTP on 127.0.0.1 with an
// ephemeral port — the one plaintext shape the transport builder
// permits. Captures are recorded before the stub answers, so assertions
// after a send returns never race the stub thread and never sleep.
#[derive(Debug, Clone, Default)]
struct Low15CapturedMail {
    mail_from: String,
    rcpt_to: Vec<String>,
    data: String,
}

struct Low15SmtpStub {
    port: u16,
    captured: std::sync::Arc<std::sync::Mutex<Vec<Low15CapturedMail>>>,
    rejected: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl Low15SmtpStub {
    fn low15_start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let rejected = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        let captured_thread = captured.clone();
        let rejected_thread = rejected.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let captured = captured_thread.clone();
                let rejected = rejected_thread.clone();
                std::thread::spawn(move || {
                    low15_serve_smtp(stream, &captured, &rejected);
                });
            }
        });
        Self {
            port,
            captured,
            rejected,
        }
    }

    fn low15_captured(&self) -> Vec<Low15CapturedMail> {
        self.captured.lock().unwrap().clone()
    }

    fn low15_reject(&self, address: &str) {
        self.rejected.lock().unwrap().insert(address.to_string());
    }
}

fn low15_angle_address(line: &str) -> String {
    match (line.find('<'), line.find('>')) {
        (Some(open), Some(close)) if close > open => line[open + 1..close].to_string(),
        _ => line.trim().to_string(),
    }
}

fn low15_serve_smtp(
    stream: std::net::TcpStream,
    captured: &std::sync::Arc<std::sync::Mutex<Vec<Low15CapturedMail>>>,
    rejected: &std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
) {
    use std::io::{BufRead, BufReader, Write};

    // A protocol mismatch must fail the test, not hang it.
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(15)));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    let mut writer = stream;
    let mut reply =
        |text: &str| writer.write_all(text.as_bytes()).is_ok() && writer.flush().is_ok();
    if !reply("220 low15 stub ESMTP\r\n") {
        return;
    }
    let mut current = Low15CapturedMail::default();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let upper = line.to_ascii_uppercase();
        let ok = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
            reply("250 low15 stub\r\n")
        } else if upper.starts_with("MAIL FROM:") {
            current = Low15CapturedMail {
                mail_from: low15_angle_address(&line),
                ..Low15CapturedMail::default()
            };
            reply("250 OK\r\n")
        } else if upper.starts_with("RCPT TO:") {
            let address = low15_angle_address(&line);
            if rejected.lock().unwrap().contains(&address) {
                reply("550 5.1.1 recipient rejected\r\n")
            } else {
                current.rcpt_to.push(address);
                reply("250 OK\r\n")
            }
        } else if upper.starts_with("DATA") {
            if !reply("354 End data with <CR><LF>.<CR><LF>\r\n") {
                return;
            }
            let mut data = String::new();
            loop {
                let mut data_line = String::new();
                match reader.read_line(&mut data_line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                if data_line == ".\r\n" || data_line == ".\n" {
                    break;
                }
                data.push_str(&data_line);
            }
            current.data = data;
            // Record BEFORE the 250 so the sender's return implies capture.
            captured.lock().unwrap().push(current.clone());
            reply("250 OK queued\r\n")
        } else if upper.starts_with("QUIT") {
            let _ = reply("221 Bye\r\n");
            return;
        } else if upper.starts_with("RSET") {
            current = Low15CapturedMail::default();
            reply("250 OK\r\n")
        } else {
            reply("250 OK\r\n")
        };
        if !ok {
            return;
        }
    }
}

#[tokio::test]
async fn low15_send_test_report_delivers_to_each_recipient() {
    let stub = Low15SmtpStub::low15_start();
    let tb = TestBridge::new();
    let token = low15_seed_report(
        &tb,
        low15_smtp(stub.port, "sender@example.com"),
        vec!["owner@example.com".into(), "manager@example.com".into()],
    )
    .await;

    let message = send_test_report(&tb.ctx(), &token).await.unwrap();
    assert_eq!(message, "Test report sent to 2 recipient(s)");

    let captured = stub.low15_captured();
    assert_eq!(captured.len(), 2, "one delivery per recipient");
    assert_eq!(captured[0].mail_from, "sender@example.com");
    assert_eq!(captured[0].rcpt_to, ["owner@example.com"]);
    assert_eq!(captured[1].rcpt_to, ["manager@example.com"]);
    // Multipart alternative: both bodies ride every delivery.
    let data = captured[0].data.to_ascii_lowercase();
    assert!(data.contains("subject:"), "{}", captured[0].data);
    assert!(data.contains("text/plain"), "{}", captured[0].data);
    assert!(data.contains("text/html"), "{}", captured[0].data);
}

#[tokio::test]
async fn low15_send_test_report_fallback_recipient_and_smtp_rejection() {
    // Empty schedule recipients: the report goes to the from-address.
    let stub = Low15SmtpStub::low15_start();
    let tb = TestBridge::new();
    let token = low15_seed_report(&tb, low15_smtp(stub.port, "sender@example.com"), vec![]).await;
    let message = send_test_report(&tb.ctx(), &token).await.unwrap();
    assert_eq!(message, "Test report sent to 1 recipient(s)");
    let captured = stub.low15_captured();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].rcpt_to, ["sender@example.com"]);

    // The server rejecting a recipient surfaces by position, without
    // echoing the address, and nothing is recorded as delivered.
    let stub = Low15SmtpStub::low15_start();
    stub.low15_reject("owner@example.com");
    let tb = TestBridge::new();
    let token = low15_seed_report(
        &tb,
        low15_smtp(stub.port, "sender@example.com"),
        vec!["owner@example.com".into()],
    )
    .await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .expect_err("rejected recipient must surface")
        .to_string();
    assert!(err.contains("SMTP send to recipient #1"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
    assert!(stub.low15_captured().is_empty());
}
