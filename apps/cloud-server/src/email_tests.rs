use super::*;
use chrono::Timelike;
use kasirmu_core::export::ReportScheduleConfig;
use kasirmu_core::migrations;
use std::sync::Arc;

#[tokio::test]
async fn generate_report_email_smoke() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    let schedule = ReportScheduleConfig {
        enabled: true,
        lookback_days: 7,
        ..ReportScheduleConfig::default()
    };

    let store_name = "Test Store";
    let result = email_sender::generate_filtered_report_email(&store, &schedule, store_name);
    assert!(result.is_ok(), "should generate email: {:?}", result.err());
    let email = result.unwrap();
    assert!(email.subject.contains("kasir.mu Report"));
    assert!(email.html_body.contains("<table") || email.html_body.contains("<p>"));
    assert!(email.text_body.contains("kasir.mu Report"));
}

#[tokio::test]
async fn generate_report_email_empty_db() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    let schedule = ReportScheduleConfig::default();
    let result = email_sender::generate_filtered_report_email(&store, &schedule, "Store");
    assert!(
        result.is_ok(),
        "empty DB should still generate: {:?}",
        result.err()
    );
}

#[tokio::test]
async fn send_test_report_fails_without_smtp_config() {
    let conn = migrations::fresh_db();
    let db = Arc::new(tokio::sync::Mutex::new(conn));
    let result = send_test_report(db).await;
    assert!(result.is_err(), "should fail without SMTP config");
    assert!(result.unwrap_err().contains("SMTP not configured"));
}

// ── D7 outbox dispatch ──────────────────────────────────────────────

#[tokio::test]
async fn deliver_outbox_entry_unknown_topic_returns_error() {
    let conn = Arc::new(tokio::sync::Mutex::new(migrations::fresh_db()));
    let result = deliver_outbox_entry(conn, "nonexistent", "{}").await;
    assert!(result.is_err(), "unknown topic must return error");
    assert!(result.unwrap_err().contains("unknown outbox topic"));
}

#[tokio::test]
async fn deliver_outbox_entry_email_report_fails_without_smtp_config() {
    let conn = Arc::new(tokio::sync::Mutex::new(migrations::fresh_db()));
    let payload = r#"{"recipients":["a@b.c"],"report":{"subject":"t","html_body":"<p>hi</p>","text_body":"hi"}}"#;
    let result = deliver_outbox_entry(conn, "email_report", payload).await;
    assert!(result.is_err(), "should fail without SMTP config");
    assert!(result.unwrap_err().contains("SMTP not configured"));
}

#[tokio::test]
async fn deliver_outbox_entry_rejects_malformed_json() {
    let conn = Arc::new(tokio::sync::Mutex::new(migrations::fresh_db()));
    let result = deliver_outbox_entry(conn, "email_report", "not json").await;
    assert!(result.is_err(), "malformed JSON must return error");
    assert!(result.unwrap_err().contains("invalid email payload"));
}

#[tokio::test]
async fn scheduled_report_enqueues_outbox_entry_when_due() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    // Set up SMTP and schedule so the loop thinks it should send.
    let smtp = SmtpConfig {
        host: "localhost".into(),
        port: 25,
        username: None,
        password: None,
        from: "test@example.com".into(),
        use_tls: false,
    };
    store.save_smtp_config(&smtp).unwrap();

    // Set send_at_time to the current hour:minute so the 2-min window
    // always matches during the test.
    let now = chrono::Utc::now();
    let send_at_time = format!("{:02}:{:02}", now.hour(), now.minute());
    let schedule = kasirmu_core::export::ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        send_at_time,
        recipients: vec!["admin@example.com".into()],
        ..kasirmu_core::export::ReportScheduleConfig::default()
    };
    store.save_report_schedule(&schedule).unwrap();

    let db = Arc::new(tokio::sync::Mutex::new(conn));
    try_send_scheduled(db.clone()).await.unwrap();

    // Verify an outbox entry was enqueued (instead of being sent directly).
    let outbox_count = {
        let db = db.lock().await;
        db.query_row(
            "SELECT COUNT(*) FROM outbox WHERE topic = 'email_report' AND status = 'pending'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0)
    };
    assert_eq!(
        outbox_count, 1,
        "a scheduled report must enqueue an outbox entry"
    );
}

// -- Recipient PII + transport reuse --------------------------------

fn stub_smtp_config() -> SmtpConfig {
    SmtpConfig {
        host: "localhost".into(),
        port: 25,
        username: None,
        password: None,
        from: "reports@example.com".into(),
        use_tls: false,
    }
}

fn stub_report() -> ReportEmail {
    ReportEmail {
        subject: "kasir.mu Report".into(),
        html_body: "<p>hi</p>".into(),
        text_body: "hi".into(),
    }
}

#[tokio::test]
async fn send_email_invalid_recipient_error_names_position_not_address() {
    // Recipient addresses are PII and this error lands in logs via the
    // callers: it must name the position, never the address itself.
    let err = send_email(
        &stub_smtp_config(),
        &stub_report(),
        &["secret-person@@".to_string()],
    )
    .await
    .expect_err("invalid recipient must fail");
    assert!(err.contains("Invalid recipient #1"), "{err}");
    assert!(!err.contains("secret-person"), "address leaked: {err}");
}

#[test]
fn sent_log_line_names_position_and_count_only() {
    // The helper takes no address, so the info log cannot carry
    // recipient PII; pin the exact shape so a future edit that adds
    // the address back has to change this test deliberately.
    assert_eq!(sent_log_line(2, 3), "Report email sent to recipient 2 of 3");
    assert_eq!(sent_log_line(1, 1), "Report email sent to recipient 1 of 1");
}

#[tokio::test]
async fn send_email_with_transport_reuses_one_transport_across_recipients() {
    // The Postgres ledger loop sends one recipient at a time over a
    // transport built once: two calls on the same transport instance
    // must both deliver through it (2 messages in its log), and a
    // multi-recipient call must deliver to each address in order.
    let transport = lettre::transport::stub::AsyncStubTransport::new_ok();
    let config = stub_smtp_config();
    let report = stub_report();

    send_email_with_transport(
        &transport,
        &config,
        &report,
        &["first@example.com".to_string()],
    )
    .await
    .unwrap();
    send_email_with_transport(
        &transport,
        &config,
        &report,
        &["second@example.com".to_string()],
    )
    .await
    .unwrap();
    send_email_with_transport(
        &transport,
        &config,
        &report,
        &[
            "third@example.com".to_string(),
            "fourth@example.com".to_string(),
        ],
    )
    .await
    .unwrap();

    let messages = transport.messages().await;
    let delivered_to: Vec<String> = messages
        .iter()
        .flat_map(|(envelope, _)| envelope.to().iter().map(ToString::to_string))
        .collect();
    assert_eq!(
        delivered_to,
        [
            "first@example.com",
            "second@example.com",
            "third@example.com",
            "fourth@example.com"
        ]
    );
}

#[tokio::test]
async fn send_email_with_transport_rejects_invalid_later_recipient_before_any_send() {
    // All recipients parse before the first send: an invalid second
    // address must not strand a delivery to the first, and the error
    // names the position, never the address.
    let transport = lettre::transport::stub::AsyncStubTransport::new_ok();
    let err = send_email_with_transport(
        &transport,
        &stub_smtp_config(),
        &stub_report(),
        &[
            "first@example.com".to_string(),
            "secret-person@@".to_string(),
        ],
    )
    .await
    .expect_err("invalid recipient must fail");
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("secret-person"), "address leaked: {err}");
    assert!(
        transport.messages().await.is_empty(),
        "no recipient may be sent to when a later address is invalid"
    );
}

// -- Refusal arms: empty/blank recipients, invalid config/from ---------

#[tokio::test]
async fn send_email_refuses_empty_recipient_list() {
    // An empty recipient list must refuse before any transport is built:
    // silently succeeding would mark a report delivered to nobody.
    let err = send_email(&stub_smtp_config(), &stub_report(), &[])
        .await
        .expect_err("empty recipients must fail");
    assert!(err.contains("No recipients"), "{err}");

    let transport = lettre::transport::stub::AsyncStubTransport::new_ok();
    let err = send_email_with_transport(&transport, &stub_smtp_config(), &stub_report(), &[])
        .await
        .expect_err("empty recipients must fail on the shared-transport path too");
    assert!(err.contains("No recipients"), "{err}");
    assert_eq!(transport.messages().await, []);
}

#[tokio::test]
async fn send_email_with_transport_refuses_blank_recipient_by_position() {
    // A whitespace-only entry is an empty address, refused by position
    // before the valid first recipient is sent to.
    let transport = lettre::transport::stub::AsyncStubTransport::new_ok();
    let err = send_email_with_transport(
        &transport,
        &stub_smtp_config(),
        &stub_report(),
        &["first@example.com".to_string(), "   ".to_string()],
    )
    .await
    .expect_err("blank recipient must fail");
    assert!(err.contains("Invalid recipient #2: empty address"), "{err}");
    assert!(
        transport.messages().await.is_empty(),
        "no recipient may be sent to when a later address is blank"
    );
}

#[tokio::test]
async fn send_email_refuses_invalid_smtp_config_before_sending() {
    // Port 0 cannot deliver; both entry points name the config as the
    // problem instead of surfacing an opaque connection error.
    let mut config = stub_smtp_config();
    config.port = 0;
    let err = match build_email_transport(&config) {
        Ok(_) => panic!("port 0 must fail validation"),
        Err(e) => e,
    };
    assert!(err.contains("Invalid SMTP config"), "{err}");

    let transport = lettre::transport::stub::AsyncStubTransport::new_ok();
    let err = send_email_with_transport(
        &transport,
        &config,
        &stub_report(),
        &["first@example.com".to_string()],
    )
    .await
    .expect_err("invalid config must fail before sending");
    assert!(err.contains("Invalid SMTP config"), "{err}");
    assert_eq!(transport.messages().await, []);
}

#[tokio::test]
async fn send_email_with_transport_refuses_unparseable_from_address() {
    // This from passes the shallow validate() shape check (it contains
    // '@' and '.') but is not a mailbox: the parse refusal must fire
    // before any send, naming the from address as the problem.
    let mut config = stub_smtp_config();
    config.from = "reports@@example.com".into();
    let transport = lettre::transport::stub::AsyncStubTransport::new_ok();
    let err = send_email_with_transport(
        &transport,
        &config,
        &stub_report(),
        &["first@example.com".to_string()],
    )
    .await
    .expect_err("unparseable from must fail");
    assert!(err.contains("Invalid from address"), "{err}");
    assert_eq!(transport.messages().await, []);
}

// -- Scheduled-send gates: nothing enqueued when not due ---------------

async fn outbox_email_count(db: &Arc<tokio::sync::Mutex<rusqlite::Connection>>) -> i64 {
    let db = db.lock().await;
    db.query_row(
        "SELECT COUNT(*) FROM outbox WHERE topic = 'email_report'",
        [],
        |row| row.get::<_, i64>(0),
    )
    .unwrap_or(0)
}

#[tokio::test]
async fn try_send_scheduled_without_smtp_enqueues_nothing() {
    // Without SMTP the enqueued report would only dead-letter, so the
    // tick is a quiet no-op even with an enabled, due schedule.
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let now = chrono::Utc::now();
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        send_at_time: format!("{:02}:{:02}", now.hour(), now.minute()),
        recipients: vec!["admin@example.com".into()],
        ..ReportScheduleConfig::default()
    };
    store.save_report_schedule(&schedule).unwrap();
    let db = Arc::new(tokio::sync::Mutex::new(conn));
    try_send_scheduled(db.clone()).await.unwrap();
    assert_eq!(outbox_email_count(&db).await, 0);
}

#[tokio::test]
async fn try_send_scheduled_disabled_or_not_due_enqueues_nothing() {
    // SMTP present but schedule disabled: no-op. Enabled but hours
    // away from the send window: also no-op, nothing enqueued early.
    for (enabled, send_at_time) in [
        (false, {
            let now = chrono::Utc::now();
            format!("{:02}:{:02}", now.hour(), now.minute())
        }),
        (true, {
            let later = chrono::Utc::now() + chrono::Duration::hours(3);
            format!("{:02}:{:02}", later.hour(), later.minute())
        }),
    ] {
        let conn = migrations::fresh_db();
        let store = Store::new(&conn);
        store.save_smtp_config(&stub_smtp_config()).unwrap();
        let schedule = ReportScheduleConfig {
            enabled,
            cadence: "daily".into(),
            send_at_time,
            recipients: vec!["admin@example.com".into()],
            ..ReportScheduleConfig::default()
        };
        store.save_report_schedule(&schedule).unwrap();
        let db = Arc::new(tokio::sync::Mutex::new(conn));
        try_send_scheduled(db.clone()).await.unwrap();
        assert_eq!(
            outbox_email_count(&db).await,
            0,
            "enabled={enabled} must not enqueue"
        );
    }
}

// -- Outbox delivery + test report against a refused SMTP port ---------

fn refused_smtp_config() -> SmtpConfig {
    // Port 1 on loopback refuses immediately: the send path runs for
    // real and fails at connect, without touching any external host.
    SmtpConfig {
        host: "127.0.0.1".into(),
        port: 1,
        username: None,
        password: None,
        from: "reports@example.com".into(),
        use_tls: false,
    }
}

#[tokio::test]
async fn deliver_email_report_with_smtp_but_no_recipients_refuses() {
    // SMTP configured, payload well-formed, but the recipient list is
    // empty: delivery must refuse rather than report success, so the
    // outbox row retries/dead-letters loudly instead of vanishing.
    let conn = migrations::fresh_db();
    Store::new(&conn)
        .save_smtp_config(&refused_smtp_config())
        .unwrap();
    let db = Arc::new(tokio::sync::Mutex::new(conn));
    let payload =
        r#"{"recipients":[],"report":{"subject":"t","html_body":"<p>hi</p>","text_body":"hi"}}"#;
    let err = deliver_outbox_entry(db, "email_report", payload)
        .await
        .expect_err("empty recipients must fail delivery");
    assert!(err.contains("No recipients"), "{err}");
}

#[tokio::test]
async fn send_test_report_surfaces_smtp_connect_failure() {
    // With SMTP saved and schedule recipients set, the test report is
    // generated and the connect failure surfaces as an error — never
    // a false "sent" confirmation. The empty-recipients schedule
    // falls back to the from address and fails the same way.
    for recipients in [vec!["admin@example.com".to_string()], Vec::new()] {
        let conn = migrations::fresh_db();
        let store = Store::new(&conn);
        store.save_smtp_config(&refused_smtp_config()).unwrap();
        let schedule = ReportScheduleConfig {
            recipients,
            ..ReportScheduleConfig::default()
        };
        store.save_report_schedule(&schedule).unwrap();
        let db = Arc::new(tokio::sync::Mutex::new(conn));
        let err = send_test_report(db)
            .await
            .expect_err("refused SMTP port must fail the test report");
        assert!(err.contains("SMTP send failed"), "{err}");
    }
}

#[test]
fn get_store_name_defaults_then_reads_setting() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    assert_eq!(get_store_name(&store).unwrap(), "kasir.mu Store");
    kasirmu_core::settings::Settings::set(&conn, "store.name", "Toko Uji").unwrap();
    assert_eq!(get_store_name(&store).unwrap(), "Toko Uji");
}
