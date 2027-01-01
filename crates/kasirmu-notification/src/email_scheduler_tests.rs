use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use rusqlite::Connection;

fn test_db() -> Arc<tokio::sync::Mutex<Connection>> {
    let conn = migrations::fresh_db();
    Arc::new(tokio::sync::Mutex::new(conn))
}

#[tokio::test]
async fn skips_when_no_smtp_config() {
    let db = test_db();
    let result = try_send_scheduled(&db).await;
    assert!(
        result.is_ok(),
        "should return Ok when SMTP is not configured"
    );
}

#[tokio::test]
async fn skips_when_schedule_disabled() {
    let db = test_db();

    // Seed SMTP config so it doesn't bail at that gate.
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        store
            .set_setting("smtp.host", "localhost")
            .expect("set smtp host");
        store
            .set_setting("smtp.port", "587")
            .expect("set smtp port");
        store
            .set_setting("smtp.username", "user")
            .expect("set smtp user");
        store
            .set_setting("smtp.password", "pass")
            .expect("set smtp pass");
        store
            .set_setting("smtp.from", "pos@example.com")
            .expect("set smtp from");
        // No report schedule set — get_report_schedule returns None.
    }

    let result = try_send_scheduled(&db).await;
    assert!(
        result.is_ok(),
        "should return Ok when no report schedule is configured"
    );
}

#[tokio::test]
async fn error_from_db_is_propagated() {
    let db = test_db();

    // Corrupt the settings table so get_smtp_config fails.
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE settings")
            .expect("drop settings");
    }

    let result = try_send_scheduled(&db).await;
    assert!(result.is_err(), "should propagate DB errors");
}

// ── O-H23: the DB lock is released before the report is rendered ──────

/// The render half must be callable with NO lock held.
///
/// **The O-H23 regression guard.** The scheduler used to hold
/// `db.lock().await` across `generate_filtered_report_email`, which runs
/// ten sequential aggregates *and* builds the HTML and text bodies. The
/// connection is the process-wide mutex shared with every UI command and
/// both sync daemons, so rendering — pure, and needing no database at all —
/// blocked the whole till for its duration.
///
/// This test pins the split by proving the render is reachable while the
/// lock is free. `try_lock` is the assertion that matters: it succeeds
/// only if nothing holds the mutex, so a future edit that folded the
/// render back inside the locked scope would fail here rather than
/// silently reintroduce the stall.
#[tokio::test]
async fn render_is_reachable_without_holding_the_db_lock() {
    let db = test_db();

    let schedule = kasirmu_core::export::ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["owner@example.com".into()],
        send_at_time: "08:00".into(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };

    // Load under the lock, exactly as the scheduler does.
    //
    // The guard is dropped explicitly inside the scope: `Store::new(&conn)`
    // borrows the guard, and under temporary-lifetime extension that borrow
    // would otherwise keep the lock alive until the end of the OUTER block —
    // which is the very stall this test exists to catch. Dropping it here
    // mirrors what the scheduler's own scope does.
    let bundle = {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let bundle = kasirmu_core::export::email_sender::load_analytics_bundle(
            &store,
            &schedule,
            "Test Store",
        )
        .expect("analytics bundle loads from a fresh database");
        drop(store); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        bundle
    };

    // The lock must be free again once that scope ends.
    let free = db.try_lock();
    assert!(
        free.is_ok(),
        "the DB lock must be released after loading, before rendering"
    );
    drop(free); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Rendering must work with no lock held at all.
    let report =
        kasirmu_core::export::email_sender::render_report_email(bundle, &schedule, "Test Store");
    assert!(
        !report.subject.is_empty(),
        "the rendered report must carry a subject"
    );
}

/// The one-call convenience path still works unchanged.
///
/// `generate_filtered_report_email` is kept for callers that own their
/// database exclusively; the split must not have altered its result. This
/// pins that the refactor was behaviour-preserving for that entry point.
#[tokio::test]
async fn convenience_path_still_produces_a_report() {
    let db = test_db();
    let conn = db.lock().await;
    let store = Store::new(&conn);

    let schedule = kasirmu_core::export::ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into(), "top_products".into()],
        recipients: vec!["owner@example.com".into()],
        send_at_time: "08:00".into(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };

    let report = kasirmu_core::export::email_sender::generate_filtered_report_email(
        &store,
        &schedule,
        "Test Store",
    )
    .expect("the convenience path still generates a report");
    assert!(!report.subject.is_empty());
}

#[test]
fn invalid_later_recipient_refuses_before_any_send() {
    // The send loop used to deliver to recipient 1, then discover
    // recipient 2 was invalid; the error left the sent-timestamp
    // unrecorded, so every 60s poll re-sent to recipient 1 forever.
    // try_send_scheduled now parses (and ledger-filters) the whole
    // list before loading, rendering, or sending anything, so this
    // refusal is reached with zero deliveries made. The error must
    // not echo recipient addresses (PII in logs).
    let recipients = vec!["owner@example.com".to_string(), "not-an-email".to_string()];
    let err = parse_recipients(&recipients).unwrap_err();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
    assert!(!err.contains("not-an-email"), "{err}");
}

#[test]
fn parse_recipients_dedupes_and_refuses_blanks() {
    let parsed = parse_recipients(&[
        "owner@example.com".to_string(),
        " owner@example.com ".to_string(),
        "manager@example.com".to_string(),
    ])
    .unwrap();
    assert_eq!(parsed.len(), 2);
    let err = parse_recipients(&["owner@example.com".to_string(), "  ".to_string()]).unwrap_err();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
}

// ── Per-recipient dedup: partial failure must not re-send ────────────
//
// SMTP accepts recipient 1, fails on recipient 2: the sent-timestamp
// stays unrecorded, so the next 60s poll runs again. Without a
// per-recipient ledger that poll re-sends to recipient 1 (and every
// poll after, until the whole list succeeds). The ledger records each
// delivery immediately after its send, before the next recipient, and
// the re-poll filters to the undelivered remainder.

async fn record_delivery(
    db: &Arc<tokio::sync::Mutex<Connection>>,
    period: &str,
    email: String,
) -> Result<(), String> {
    let conn = db.lock().await;
    let store = Store::new(&conn);
    email_sender::record_recipient_delivered(&store, period, &email).map_err(|e| e.to_string())
}

fn undelivered(
    db: &Arc<tokio::sync::Mutex<Connection>>,
    period: &str,
    recipients: Vec<lettre::message::Mailbox>,
) -> Vec<lettre::message::Mailbox> {
    let conn = db.try_lock().expect("test db lock is free");
    let store = Store::new(&conn);
    filter_undelivered(&store, period, recipients).expect("ledger filter")
}

#[tokio::test]
async fn partial_failure_then_repoll_sends_only_undelivered() {
    let db = test_db();
    let period = "2026-12-25";
    let all = parse_recipients(&[
        "owner@example.com".to_string(),
        "manager@example.com".to_string(),
        "auditor@example.com".to_string(),
    ])
    .unwrap();

    // First poll: SMTP accepts the owner, refuses the manager.
    let attempts = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let attempts_send = attempts.clone();
    let db_record = db.clone();
    let period_record = period.to_string();
    let err = deliver_recipients(
        undelivered(&db, period, all.clone()),
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts_send.clone();
            async move {
                let email = mailbox.email.to_string();
                attempts.lock().unwrap().push(email.clone());
                if email == "manager@example.com" {
                    Err("smtp refused".to_string())
                } else {
                    Ok(())
                }
            }
        },
        move |email: String| {
            let db = db_record.clone();
            let period = period_record.clone();
            async move { record_delivery(&db, &period, email).await }
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("recipient #2"), "{err}");
    assert!(!err.contains('@'), "errors must not carry addresses: {err}");
    assert_eq!(
        attempts.lock().unwrap().as_slice(),
        [
            "owner@example.com",
            "manager@example.com",
            "auditor@example.com"
        ],
        "a per-recipient send failure must not starve later recipients"
    );

    // The owner's delivery was recorded before the manager was attempted.
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        assert!(email_sender::recipient_delivered(&store, period, "owner@example.com").unwrap());
        assert!(!email_sender::recipient_delivered(&store, period, "manager@example.com").unwrap());
        assert!(email_sender::recipient_delivered(&store, period, "auditor@example.com").unwrap());
    }

    // Re-poll (sent-timestamp still unrecorded): only the undelivered
    // remainder is sent. The owner must NOT receive a second copy.
    let attempts2 = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let attempts2_send = attempts2.clone();
    let db_record = db.clone();
    let period_record = period.to_string();
    let sent = deliver_recipients(
        undelivered(&db, period, all),
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts2_send.clone();
            async move {
                attempts.lock().unwrap().push(mailbox.email.to_string());
                Ok(())
            }
        },
        move |email: String| {
            let db = db_record.clone();
            let period = period_record.clone();
            async move { record_delivery(&db, &period, email).await }
        },
    )
    .await
    .unwrap();
    assert_eq!(sent, 1);
    assert_eq!(
        attempts2.lock().unwrap().as_slice(),
        ["manager@example.com"],
        "the re-poll must not re-send to already-delivered recipients"
    );
}

#[tokio::test]
async fn timestamp_record_failure_does_not_resend_delivered_recipients() {
    // Every recipient delivered, then recording the final
    // sent-timestamp failed: last_report_sent_at is absent, so
    // should_send_scheduled says "send" again on the next poll. The
    // ledger alone must stop the re-send.
    let db = test_db();
    let period = "2026-12-25";
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        email_sender::record_recipient_delivered(&store, period, "owner@example.com").unwrap();
        email_sender::record_recipient_delivered(&store, period, "manager@example.com").unwrap();
        assert!(
            store
                .get_setting(email_sender::LAST_SENT_KEY)
                .unwrap()
                .is_none(),
            "the timestamp record is simulated as failed/absent"
        );
    }

    let all = parse_recipients(&[
        "owner@example.com".to_string(),
        "manager@example.com".to_string(),
    ])
    .unwrap();
    let remaining = undelivered(&db, period, all);
    assert!(
        remaining.is_empty(),
        "delivered recipients are filtered even with no sent-timestamp"
    );

    let sent = deliver_recipients(
        remaining,
        |_mailbox: lettre::message::Mailbox| async { Err("must not send".to_string()) },
        |_email: String| async { Err("must not record".to_string()) },
    )
    .await
    .unwrap();
    assert_eq!(sent, 0);
}

#[tokio::test]
async fn all_delivered_repoll_records_timestamp_without_smtp() {
    // End to end through try_send_scheduled: schedule due now, SMTP
    // unreachable, but every recipient already in the ledger for this
    // period (a previous poll delivered them and then failed to record
    // the timestamp). The poll must succeed without touching SMTP and
    // must finally record the timestamp.
    let db = test_db();
    let schedule = kasirmu_core::export::ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["owner@example.com".into(), "manager@example.com".into()],
        send_at_time: email_sender::resolve_now_in_timezone("UTC")
            .format("%H:%M")
            .to_string(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        store
            .save_smtp_config(&kasirmu_core::export::email_report::SmtpConfig {
                host: "127.0.0.1".into(),
                port: 1,
                username: None,
                password: None,
                from: "pos@example.com".into(),
                use_tls: false,
            })
            .expect("seed smtp config");
        store
            .save_report_schedule(&schedule)
            .expect("seed schedule");
        let period = email_sender::delivery_period(&schedule);
        for recipient in &schedule.recipients {
            email_sender::record_recipient_delivered(&store, &period, recipient).unwrap();
        }
    }

    try_send_scheduled(&db)
        .await
        .expect("all-delivered re-poll must not attempt SMTP");

    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert!(
        store
            .get_setting(email_sender::LAST_SENT_KEY)
            .unwrap()
            .is_some(),
        "the re-poll records the sent-timestamp it previously failed to write"
    );
}

// ── Loopback SMTP stub + end-to-end scheduler pins ───────────────────
//
// `send_email_via_smtp` and the happy path of `try_send_scheduled` were
// previously unexercised: every test stopped at a gate before SMTP, or
// drove `deliver_recipients` with a closure. The stub below is a plain
// (unauthenticated, no-TLS) SMTP server on 127.0.0.1 with an ephemeral
// port — the one plaintext shape `build_smtp_transport` permits — so
// the real lettre transport, message builder, per-recipient ledger
// recording, and sent-timestamp close-out all run end to end with no
// external network and no credentials. Captures are recorded BEFORE
// the stub answers `250` to DATA, and RCPT attempts before it answers
// at all, so assertions after a send returns never race the stub
// thread and never need a sleep.

#[derive(Debug, Clone, Default)]
struct CapturedMail {
    mail_from: String,
    rcpt_to: Vec<String>,
    data: String,
}

#[derive(Clone)]
struct SmtpStub {
    port: u16,
    captured: Arc<std::sync::Mutex<Vec<CapturedMail>>>,
    rcpt_attempts: Arc<std::sync::Mutex<Vec<String>>>,
    rejected: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl SmtpStub {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback SMTP stub");
        let port = listener.local_addr().expect("stub addr").port();
        let stub = Self {
            port,
            captured: Arc::new(std::sync::Mutex::new(Vec::new())),
            rcpt_attempts: Arc::new(std::sync::Mutex::new(Vec::new())),
            rejected: Arc::new(std::sync::Mutex::new(std::collections::HashSet::new())),
        };
        let captured = stub.captured.clone();
        let rcpt_attempts = stub.rcpt_attempts.clone();
        let rejected = stub.rejected.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let captured = captured.clone();
                let rcpt_attempts = rcpt_attempts.clone();
                let rejected = rejected.clone();
                std::thread::spawn(move || {
                    serve_smtp_conn(stream, &captured, &rcpt_attempts, &rejected);
                });
            }
        });
        stub
    }

    fn config(&self) -> kasirmu_core::export::email_report::SmtpConfig {
        smtp_config(self.port)
    }

    fn captured(&self) -> Vec<CapturedMail> {
        self.captured.lock().unwrap().clone()
    }

    fn rcpt_attempts(&self) -> Vec<String> {
        self.rcpt_attempts.lock().unwrap().clone()
    }

    fn reject(&self, address: &str) {
        self.rejected.lock().unwrap().insert(address.to_string());
    }

    fn accept_all(&self) {
        self.rejected.lock().unwrap().clear();
    }
}

fn smtp_config(port: u16) -> kasirmu_core::export::email_report::SmtpConfig {
    kasirmu_core::export::email_report::SmtpConfig {
        host: "127.0.0.1".into(),
        port,
        username: None,
        password: None,
        from: "pos@example.com".into(),
        use_tls: false,
    }
}

/// Extract the address inside `<...>` from a MAIL FROM / RCPT TO line.
fn angle_address(line: &str) -> String {
    match (line.find('<'), line.find('>')) {
        (Some(open), Some(close)) if close > open => line[open + 1..close].to_string(),
        _ => line.trim().to_string(),
    }
}

fn serve_smtp_conn(
    stream: std::net::TcpStream,
    captured: &Arc<std::sync::Mutex<Vec<CapturedMail>>>,
    rcpt_attempts: &Arc<std::sync::Mutex<Vec<String>>>,
    rejected: &Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
) {
    use std::io::{BufRead, BufReader, Write};

    // A protocol mismatch must fail the test, not hang it.
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(15)));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    let mut writer = stream;
    let reply = |writer: &mut std::net::TcpStream, text: &str| -> bool {
        writer.write_all(text.as_bytes()).is_ok() && writer.flush().is_ok()
    };
    if !reply(&mut writer, "220 stub ESMTP\r\n") {
        return;
    }
    let mut current = CapturedMail::default();
    let mut line = String::default();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let upper = line.to_ascii_uppercase();
        let ok = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
            // Single-line greeting: no STARTTLS/AUTH extensions offered.
            reply(&mut writer, "250 stub\r\n")
        } else if upper.starts_with("MAIL FROM:") {
            current = CapturedMail {
                mail_from: angle_address(&line),
                ..CapturedMail::default()
            };
            reply(&mut writer, "250 OK\r\n")
        } else if upper.starts_with("RCPT TO:") {
            let address = angle_address(&line);
            rcpt_attempts.lock().unwrap().push(address.clone());
            if rejected.lock().unwrap().contains(&address) {
                reply(&mut writer, "550 5.1.1 recipient rejected\r\n")
            } else {
                current.rcpt_to.push(address);
                reply(&mut writer, "250 OK\r\n")
            }
        } else if upper.starts_with("DATA") {
            if !reply(&mut writer, "354 End data with <CR><LF>.<CR><LF>\r\n") {
                return;
            }
            let mut data = String::default();
            loop {
                let mut data_line = String::default();
                match reader.read_line(&mut data_line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                if data_line == ".\r\n" || data_line == ".\n" {
                    break;
                }
                // Undo SMTP dot-stuffing.
                data.push_str(data_line.strip_prefix('.').unwrap_or(&data_line));
            }
            current.data = data;
            // Record BEFORE the 250: the sender unblocks on our reply,
            // so the capture must already be visible when it returns.
            captured.lock().unwrap().push(current.clone());
            current = CapturedMail::default();
            reply(&mut writer, "250 OK queued\r\n")
        } else if upper.starts_with("RSET") {
            current = CapturedMail::default();
            reply(&mut writer, "250 OK\r\n")
        } else if upper.starts_with("QUIT") {
            reply(&mut writer, "221 Bye\r\n");
            return;
        } else if upper.starts_with("NOOP") {
            reply(&mut writer, "250 OK\r\n")
        } else {
            reply(&mut writer, "502 command not implemented\r\n")
        };
        if !ok {
            return;
        }
    }
}

fn due_schedule(recipients: Vec<&str>) -> kasirmu_core::export::ReportScheduleConfig {
    kasirmu_core::export::ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: recipients.into_iter().map(str::to_string).collect(),
        send_at_time: email_sender::resolve_now_in_timezone("UTC")
            .format("%H:%M")
            .to_string(),
        timezone: "UTC".into(),
        lookback_days: 7,
    }
}

async fn seed_scheduler(
    db: &Arc<tokio::sync::Mutex<Connection>>,
    config: &kasirmu_core::export::email_report::SmtpConfig,
    schedule: &kasirmu_core::export::ReportScheduleConfig,
) {
    let conn = db.lock().await;
    let store = Store::new(&conn);
    store.save_smtp_config(config).expect("seed smtp config");
    store.save_report_schedule(schedule).expect("seed schedule");
}

async fn exec_sql(db: &Arc<tokio::sync::Mutex<Connection>>, sql: &str) {
    let conn = db.lock().await;
    conn.execute_batch(sql).expect("exec test sql");
}

async fn last_sent_at(db: &Arc<tokio::sync::Mutex<Connection>>) -> Option<String> {
    let conn = db.lock().await;
    let store = Store::new(&conn);
    store
        .get_setting(email_sender::LAST_SENT_KEY)
        .expect("read last sent")
}

async fn delivered_in_period(
    db: &Arc<tokio::sync::Mutex<Connection>>,
    period: &str,
    email: &str,
) -> bool {
    let conn = db.lock().await;
    let store = Store::new(&conn);
    email_sender::recipient_delivered(&store, period, email).expect("ledger lookup")
}

async fn delivered_now(
    db: &Arc<tokio::sync::Mutex<Connection>>,
    schedule: &kasirmu_core::export::ReportScheduleConfig,
    email: &str,
) -> bool {
    delivered_in_period(db, &email_sender::delivery_period(schedule), email).await
}

/// Replace `settings` with a view whose `value` projection raises a
/// SQLite integer-overflow error for rows matching `failing_condition`,
/// so one chosen settings read fails while the config reads before it
/// still succeed — the selective DB failure the scheduler's error
/// propagation must survive without guessing.
async fn replace_settings_with_failing_view(
    db: &Arc<tokio::sync::Mutex<Connection>>,
    failing_condition: &str,
) {
    exec_sql(
        db,
        &format!(
            "ALTER TABLE settings RENAME TO settings_real; \
             CREATE VIEW settings AS SELECT key, \
             CASE WHEN {failing_condition} \
             THEN abs(-9223372036854775807 - 1) ELSE value END AS value, \
             updated_at, origin_created_at, origin_terminal_id \
             FROM settings_real;"
        ),
    )
    .await;
}

#[tokio::test]
async fn happy_path_sends_to_each_recipient_and_records_ledger_and_timestamp() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com", "manager@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    // A stale ledger row from an old period must be pruned by the poll.
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        email_sender::record_recipient_delivered(&store, "2000-01-01", "owner@example.com")
            .unwrap();
    }

    try_send_scheduled(&db)
        .await
        .expect("due schedule with a reachable stub sends");

    let captured = stub.captured();
    assert_eq!(captured.len(), 2, "one message per recipient");
    assert_eq!(captured[0].mail_from, "pos@example.com");
    assert_eq!(captured[0].rcpt_to, ["owner@example.com"]);
    assert_eq!(captured[1].rcpt_to, ["manager@example.com"]);
    for mail in &captured {
        assert!(
            mail.data.contains("multipart/alternative"),
            "report mail carries text+html alternatives: {}",
            mail.data
        );
        assert!(mail.data.contains("text/plain"), "{}", mail.data);
        assert!(mail.data.contains("text/html"), "{}", mail.data);
    }
    assert!(delivered_now(&db, &schedule, "owner@example.com").await);
    assert!(delivered_now(&db, &schedule, "manager@example.com").await);
    assert!(
        !delivered_in_period(&db, "2000-01-01", "owner@example.com").await,
        "the poll prunes stale-period ledger rows"
    );
    assert!(last_sent_at(&db).await.is_some(), "period is closed");

    // A second poll inside the send window must not re-send: the
    // recorded timestamp deduplicates the period.
    try_send_scheduled(&db).await.expect("re-poll is a no-op");
    assert_eq!(stub.captured().len(), 2, "no duplicate report");
}

#[tokio::test]
async fn smtp_failure_mid_list_records_only_delivered_then_repoll_completes() {
    let stub = SmtpStub::start();
    stub.reject("manager@example.com");
    let db = test_db();
    let schedule = due_schedule(vec![
        "owner@example.com",
        "manager@example.com",
        "auditor@example.com",
    ]);
    seed_scheduler(&db, &stub.config(), &schedule).await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("recipient #2"), "{err}");
    assert!(
        !err.contains("manager@example.com"),
        "errors must not carry addresses: {err}"
    );
    assert_eq!(
        stub.rcpt_attempts(),
        [
            "owner@example.com",
            "manager@example.com",
            "auditor@example.com"
        ],
        "a per-recipient send failure must not starve later recipients"
    );
    assert_eq!(stub.captured().len(), 2);
    assert!(delivered_now(&db, &schedule, "owner@example.com").await);
    assert!(!delivered_now(&db, &schedule, "manager@example.com").await);
    assert!(delivered_now(&db, &schedule, "auditor@example.com").await);
    assert!(
        last_sent_at(&db).await.is_none(),
        "a partial send must not close the period"
    );

    // The relay recovers: the next poll sends only the remainder.
    stub.accept_all();
    try_send_scheduled(&db)
        .await
        .expect("re-poll completes the remainder");
    let captured = stub.captured();
    assert_eq!(captured.len(), 3);
    assert_eq!(captured[2].rcpt_to, ["manager@example.com"]);
    assert!(delivered_now(&db, &schedule, "manager@example.com").await);
    assert!(delivered_now(&db, &schedule, "auditor@example.com").await);
    assert!(last_sent_at(&db).await.is_some());
}

#[tokio::test]
async fn timestamp_record_failure_after_send_repoll_closes_without_resend() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com", "manager@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    exec_sql(
        &db,
        "CREATE TRIGGER block_last_sent BEFORE INSERT ON settings \
         WHEN NEW.key = 'last_report_sent_at' \
         BEGIN SELECT RAISE(ABORT, 'timestamp blocked'); END;",
    )
    .await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("Record timestamp"), "{err}");
    assert_eq!(stub.captured().len(), 2, "both reports were delivered");
    assert!(delivered_now(&db, &schedule, "owner@example.com").await);
    assert!(delivered_now(&db, &schedule, "manager@example.com").await);
    assert!(last_sent_at(&db).await.is_none());

    // Once the write works again, the re-poll finds an empty remainder
    // and only records the timestamp — nobody gets a second copy.
    exec_sql(&db, "DROP TRIGGER block_last_sent;").await;
    try_send_scheduled(&db)
        .await
        .expect("re-poll closes the period");
    assert_eq!(stub.captured().len(), 2, "no re-send after recovery");
    assert!(last_sent_at(&db).await.is_some());
}

#[tokio::test]
async fn all_delivered_timestamp_failure_errors_without_smtp() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let period = email_sender::delivery_period(&schedule);
        email_sender::record_recipient_delivered(&store, &period, "owner@example.com").unwrap();
    }
    exec_sql(
        &db,
        "CREATE TRIGGER block_last_sent BEFORE INSERT ON settings \
         WHEN NEW.key = 'last_report_sent_at' \
         BEGIN SELECT RAISE(ABORT, 'timestamp blocked'); END;",
    )
    .await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("Record timestamp"), "{err}");
    assert!(
        stub.captured().is_empty() && stub.rcpt_attempts().is_empty(),
        "closing a delivered period must not touch SMTP"
    );
}

#[tokio::test]
async fn prune_failure_does_not_block_the_send() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        email_sender::record_recipient_delivered(&store, "2000-01-01", "owner@example.com")
            .unwrap();
    }
    exec_sql(
        &db,
        "CREATE TRIGGER block_prune BEFORE DELETE ON settings \
         BEGIN SELECT RAISE(ABORT, 'prune blocked'); END;",
    )
    .await;

    try_send_scheduled(&db)
        .await
        .expect("housekeeping failure must not block the report");
    assert_eq!(stub.captured().len(), 1);
    assert!(delivered_now(&db, &schedule, "owner@example.com").await);
    assert!(
        delivered_in_period(&db, "2000-01-01", "owner@example.com").await,
        "the stale row survives the failed prune"
    );
    assert!(last_sent_at(&db).await.is_some());
}

#[tokio::test]
async fn ledger_lookup_failure_refuses_to_send() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let period = email_sender::delivery_period(&schedule);
        email_sender::record_recipient_delivered(&store, &period, "owner@example.com").unwrap();
    }
    replace_settings_with_failing_view(&db, "key LIKE 'report_delivery:%'").await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("Delivery ledger lookup"), "{err}");
    assert!(
        stub.captured().is_empty() && stub.rcpt_attempts().is_empty(),
        "an unreadable ledger must never be guessed as undelivered"
    );
}

#[tokio::test]
async fn schedule_check_failure_is_propagated() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        store
            .set_setting(email_sender::LAST_SENT_KEY, "2000-01-01T00:00:00Z")
            .expect("seed last sent");
    }
    replace_settings_with_failing_view(&db, "key = 'last_report_sent_at'").await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("Schedule check"), "{err}");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
}

#[tokio::test]
async fn report_load_failure_is_propagated_without_sending() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    // The analytics bundle reads `sales` first; renaming it makes the
    // load fail after every settings gate has already passed.
    exec_sql(&db, "ALTER TABLE sales RENAME TO sales_gone;").await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("Report gen"), "{err}");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
    assert!(
        !delivered_now(&db, &schedule, "owner@example.com").await,
        "nothing is recorded as delivered when generation fails"
    );
    assert!(last_sent_at(&db).await.is_none());
}

#[tokio::test]
async fn skips_when_schedule_present_but_disabled() {
    let stub = SmtpStub::start();
    let db = test_db();
    let mut schedule = due_schedule(vec!["owner@example.com"]);
    schedule.enabled = false;
    seed_scheduler(&db, &stub.config(), &schedule).await;

    try_send_scheduled(&db)
        .await
        .expect("a disabled schedule is a quiet skip");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
    assert!(last_sent_at(&db).await.is_none());
}

#[tokio::test]
async fn skips_when_not_due_yet() {
    let stub = SmtpStub::start();
    let db = test_db();
    let mut schedule = due_schedule(vec!["owner@example.com"]);
    // Six hours from now is outside the two-minute send window at any
    // wall-clock time this test can run.
    let now = email_sender::resolve_now_in_timezone("UTC");
    let hour: u32 = now.format("%H").to_string().parse().unwrap();
    schedule.send_at_time = format!("{:02}:{}", (hour + 6) % 24, now.format("%M"));
    seed_scheduler(&db, &stub.config(), &schedule).await;

    try_send_scheduled(&db)
        .await
        .expect("not due is a quiet skip");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
    assert!(last_sent_at(&db).await.is_none());
}

#[tokio::test]
async fn empty_recipients_skips_without_closing_the_period() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec![]);
    seed_scheduler(&db, &stub.config(), &schedule).await;

    try_send_scheduled(&db)
        .await
        .expect("no recipients is a quiet skip");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
    assert!(
        last_sent_at(&db).await.is_none(),
        "skipping for empty recipients must not mark the period sent"
    );
}

#[tokio::test]
async fn invalid_recipient_end_to_end_refuses_before_smtp() {
    let stub = SmtpStub::start();
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com", "not-an-email"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
    assert!(
        stub.captured().is_empty() && stub.rcpt_attempts().is_empty(),
        "validation of the whole list precedes any send"
    );
    assert!(!delivered_now(&db, &schedule, "owner@example.com").await);
    assert!(last_sent_at(&db).await.is_none());
}

#[tokio::test]
async fn corrupt_schedule_is_a_db_error() {
    let stub = SmtpStub::start();
    let db = test_db();
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        store.save_smtp_config(&stub.config()).expect("seed smtp");
        store
            .set_setting("report_schedule", "{not json")
            .expect("seed corrupt schedule");
    }

    let err = try_send_scheduled(&db).await.unwrap_err();
    assert!(err.contains("DB error"), "{err}");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
}

fn report_email() -> kasirmu_core::export::email_report::ReportEmail {
    kasirmu_core::export::email_report::ReportEmail {
        subject: "Scheduled report subject".into(),
        html_body: "<p>html body</p>".into(),
        text_body: "plain body line".into(),
    }
}

#[tokio::test]
async fn send_email_via_smtp_delivers_multipart_and_records_each_recipient() {
    let stub = SmtpStub::start();
    let recipients = parse_recipients(&[
        "owner@example.com".to_string(),
        "manager@example.com".to_string(),
    ])
    .unwrap();
    let recorded = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let recorded_sink = recorded.clone();

    let sent = send_email_via_smtp(&stub.config(), &report_email(), recipients, move |email| {
        let recorded = recorded_sink.clone();
        async move {
            recorded.lock().unwrap().push(email);
            Ok(())
        }
    })
    .await
    .expect("stub accepts both recipients");

    assert_eq!(sent, 2);
    assert_eq!(
        recorded.lock().unwrap().as_slice(),
        ["owner@example.com", "manager@example.com"],
        "each delivery is recorded, in send order"
    );
    let captured = stub.captured();
    assert_eq!(captured.len(), 2);
    for mail in &captured {
        assert_eq!(mail.mail_from, "pos@example.com");
        assert!(
            mail.data.contains("Subject: Scheduled report subject"),
            "{}",
            mail.data
        );
        assert!(mail.data.contains("plain body line"), "{}", mail.data);
        assert!(mail.data.contains("<p>html body</p>"), "{}", mail.data);
        assert!(mail.data.contains("multipart/alternative"), "{}", mail.data);
    }
}

#[tokio::test]
async fn send_email_via_smtp_with_no_recipients_sends_nothing() {
    let stub = SmtpStub::start();
    let sent = send_email_via_smtp(
        &stub.config(),
        &report_email(),
        Vec::new(),
        |_email| async { Err("must not record".to_string()) },
    )
    .await
    .expect("zero recipients is a zero send");
    assert_eq!(sent, 0);
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
}

#[tokio::test]
async fn send_email_via_smtp_invalid_from_refuses_before_transport() {
    let stub = SmtpStub::start();
    let mut config = stub.config();
    config.from = "not-an-address".into();
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();

    let err = send_email_via_smtp(&config, &report_email(), recipients, |_email| async {
        Err("must not record".to_string())
    })
    .await
    .unwrap_err();
    assert!(err.contains("Invalid from address"), "{err}");
    assert!(stub.captured().is_empty() && stub.rcpt_attempts().is_empty());
}

#[tokio::test]
async fn send_email_via_smtp_credentialed_plaintext_refuses() {
    let stub = SmtpStub::start();
    let mut config = stub.config();
    config.username = Some("smtp-user".into());
    config.password = Some("smtp-secret".into());
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();

    let err = send_email_via_smtp(&config, &report_email(), recipients, |_email| async {
        Err("must not record".to_string())
    })
    .await
    .unwrap_err();
    assert!(
        err.contains("plaintext SMTP cannot be used with credentials"),
        "{err}"
    );
    assert!(
        stub.captured().is_empty() && stub.rcpt_attempts().is_empty(),
        "credentials must never reach a plaintext relay"
    );
}

#[tokio::test]
async fn send_email_via_smtp_record_failure_aborts_before_next_recipient() {
    let stub = SmtpStub::start();
    let recipients = parse_recipients(&[
        "owner@example.com".to_string(),
        "manager@example.com".to_string(),
    ])
    .unwrap();

    let err = send_email_via_smtp(
        &stub.config(),
        &report_email(),
        recipients,
        |_email| async { Err("ledger write failed".to_string()) },
    )
    .await
    .unwrap_err();
    assert!(err.contains("Record delivery for recipient #1"), "{err}");
    assert_eq!(stub.captured().len(), 1);
    assert_eq!(
        stub.rcpt_attempts(),
        ["owner@example.com"],
        "continuing would deliver reports the ledger cannot prove"
    );
}

#[tokio::test]
async fn send_email_via_smtp_unreachable_server_errors_without_recording() {
    // Port 1 on loopback: nothing listens there (binding it needs
    // privilege), so the connect is refused deterministically.
    let config = smtp_config(1);
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();
    let recorded = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let recorded_sink = recorded.clone();

    let err = send_email_via_smtp(&config, &report_email(), recipients, move |email| {
        let recorded = recorded_sink.clone();
        async move {
            recorded.lock().unwrap().push(email);
            Ok(())
        }
    })
    .await
    .unwrap_err();
    assert!(err.contains("SMTP send to recipient #1"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
    assert!(recorded.lock().unwrap().is_empty());
}

#[tokio::test]
async fn send_email_via_smtp_newline_subject_cannot_inject_headers() {
    // The subject embeds the store name, which is operator-controlled.
    // lettre RFC 2047-encodes the newline-bearing segment instead of
    // emitting it raw, so no injected header line reaches the wire;
    // pin that, since a lettre upgrade must not silently change it.
    let stub = SmtpStub::start();
    let mut email = report_email();
    email.subject = "Report\nBcc: injected@example.com".into();
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();

    let sent = send_email_via_smtp(&stub.config(), &email, recipients, |_email| async {
        Ok(())
    })
    .await
    .expect("encoded subject still sends");
    assert_eq!(sent, 1);
    let captured = stub.captured();
    assert_eq!(captured.len(), 1);
    assert!(
        !captured[0].data.contains("\r\nBcc:"),
        "no injected Bcc header line: {}",
        captured[0].data
    );
    assert!(
        captured[0].data.contains("Subject: =?utf-8?"),
        "the newline segment is encoded, not raw: {}",
        captured[0].data
    );
}

#[test]
fn parse_recipients_dedupes_case_insensitively_and_keeps_display_names() {
    let parsed = parse_recipients(&[
        "Owner@Example.com".to_string(),
        "owner@example.com".to_string(),
        "Manager <manager@example.com>".to_string(),
    ])
    .unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[1].email.to_string(), "manager@example.com");
}

#[test]
fn filter_undelivered_ledger_error_is_not_treated_as_undelivered() {
    let db = test_db();
    let conn = db.try_lock().expect("test db lock is free");
    conn.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    let store = Store::new(&conn);
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();

    let err = filter_undelivered(&store, "2026-12-26", recipients).unwrap_err();
    assert!(err.contains("Delivery ledger lookup"), "{err}");
}

#[tokio::test]
async fn poll_once_swallows_scheduler_errors() {
    // A failed poll must be logged and swallowed — if it propagated
    // or panicked, the scheduler loop would die on its first
    // transient DB error and no report would ever send again. The
    // next poll must then still do its work: swallowing is only
    // correct if recovery follows.
    //
    // This test used to assert nothing (two bare poll_once calls), so
    // a no-op poll_once passed it (mutation-proven). The observable
    // work here is the all-delivered close-out: ledger already covers
    // the recipient, so a healthy poll records the sent-timestamp
    // without touching SMTP. A trigger blocks that record on the
    // first poll (the swallowed error); dropping it lets the second
    // poll close the period.
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &smtp_config(1), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let period = email_sender::delivery_period(&schedule);
        email_sender::record_recipient_delivered(&store, &period, "owner@example.com")
            .expect("seed delivered ledger row");
    }
    exec_sql(
        &db,
        "CREATE TRIGGER block_last_sent BEFORE INSERT ON settings \
         WHEN NEW.key = 'last_report_sent_at' \
         BEGIN SELECT RAISE(ABORT, 'timestamp blocked'); END;",
    )
    .await;

    poll_once(&db).await;
    assert!(
        last_sent_at(&db).await.is_none(),
        "the failed poll must not close the period"
    );

    exec_sql(&db, "DROP TRIGGER block_last_sent;").await;
    poll_once(&db).await;
    assert!(
        last_sent_at(&db).await.is_some(),
        "the poll after a swallowed error must still close the period"
    );

    // The healthy no-config poll is likewise a quiet no-op.
    let db = test_db();
    poll_once(&db).await;
    assert!(last_sent_at(&db).await.is_none());
}

/// The production loop itself: first poll after 60s (not before),
/// then it repeats every 60s indefinitely.
///
/// Every other test drives poll_once/try_send_scheduled
/// directly, so the loop wrapper — the only entry point production
/// actually spawns — was unexercised: a wrong interval, a poll
/// before the first sleep, or a loop that exits after one poll
/// would all have shipped silently. Paused tokio time makes the
/// 60s cadence deterministic; the observable poll effect is the
/// all-delivered close-out (ledger already covers the recipient,
/// SMTP unreachable), which records the sent-timestamp without
/// touching the network. Clearing that timestamp between cycles
/// makes the second poll observable the same way.
#[tokio::test(start_paused = true)]
async fn scheduler_loop_polls_every_sixty_seconds_and_repeats() {
    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &smtp_config(1), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let period = email_sender::delivery_period(&schedule);
        email_sender::record_recipient_delivered(&store, &period, "owner@example.com")
            .expect("seed delivered ledger row");
    }
    assert!(last_sent_at(&db).await.is_none(), "period starts open");

    let handle = tokio::spawn(run_scheduler_loop(db.clone()));
    // Let the spawned loop reach its first sleep before advancing
    // the paused clock, so the deadline is anchored at t=0.
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }

    tokio::time::advance(std::time::Duration::from_secs(59)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert!(
        last_sent_at(&db).await.is_none(),
        "no poll before the first 60s interval elapses"
    );

    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert!(
        last_sent_at(&db).await.is_some(),
        "the poll at 60s closes the all-delivered period"
    );
    assert!(
        !handle.is_finished(),
        "the loop does not exit after one poll"
    );

    // Re-open the period: only a second poll, one interval later,
    // may close it again.
    exec_sql(
        &db,
        &format!(
            "DELETE FROM settings WHERE key = '{}';",
            email_sender::LAST_SENT_KEY
        ),
    )
    .await;
    tokio::time::advance(std::time::Duration::from_secs(59)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert!(
        last_sent_at(&db).await.is_none(),
        "no second poll before the next 60s interval elapses"
    );

    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert!(
        last_sent_at(&db).await.is_some(),
        "the second poll repeats the close-out"
    );

    handle.abort();
}

/// Failure injection: a panic inside one poll (a render/transport
/// unwrap on poisoned report data) must not kill the scheduler.
/// `poll_once` swallows `Err`, but a panic unwinds straight through
/// it and out of the loop, and the daemon watchdog only reports the
/// dead loop — it never restarts it, so no scheduled report would
/// send again until the app restarts. The loop must isolate each
/// poll and keep its cadence: the poll after a panicking one still
/// runs (the delivery ledger makes that retry safe).
#[tokio::test(start_paused = true)]
async fn scheduler_loop_survives_a_panicking_poll() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let poll_calls = Arc::clone(&calls);
    let handle = tokio::spawn(scheduler_loop(test_db(), move |_db| {
        let calls = Arc::clone(&poll_calls);
        async move {
            if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                panic!("injected poll panic");
            }
        }
    }));
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }

    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "first poll ran (and panicked)"
    );
    assert!(
        !handle.is_finished(),
        "a panicking poll must not kill the scheduler loop"
    );

    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the poll after a panicking one still runs"
    );
    assert!(!handle.is_finished(), "loop keeps its cadence");
    handle.abort();
}

/// Mutation pin (2026-12-29 slice): swapping the multipart parts
/// (HTML before plain text) survived — the captured mail was only
/// asserted to contain both bodies. In multipart/alternative the
/// LAST part is the preferred rendering, so plain text must come
/// first and HTML last or mail clients show the text part and the
/// HTML report is effectively lost.
#[tokio::test]
async fn send_email_via_smtp_multipart_orders_text_before_html() {
    let stub = SmtpStub::start();
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();

    let sent = send_email_via_smtp(
        &stub.config(),
        &report_email(),
        recipients,
        |_email| async { Ok(()) },
    )
    .await
    .expect("stub accepts the recipient");
    assert_eq!(sent, 1);

    let captured = stub.captured();
    assert_eq!(captured.len(), 1);
    let data = &captured[0].data;
    let text_at = data.find("plain body line").expect("text body present");
    let html_at = data.find("<p>html body</p>").expect("html body present");
    assert!(
        text_at < html_at,
        "multipart/alternative must order text before html: {data}"
    );
    let plain_type_at = data
        .to_ascii_lowercase()
        .find("text/plain")
        .expect("text/plain part present");
    let html_type_at = data
        .to_ascii_lowercase()
        .find("text/html")
        .expect("text/html part present");
    assert!(
        plain_type_at < html_type_at,
        "text/plain part must precede text/html part: {data}"
    );
}

/// Mutation pins (2026-12-30 slice): seven mutants survived the
/// existing suite — dedupe keyed on the full mailbox string instead
/// of the bare address, delivery recorded under the display-name
/// form, recipient/From trimming dropped, the empty-recipient check
/// dropped, and the store name read from a wrong key or defaulted
/// blank. Each pin below kills one of those shapes.
#[test]
fn parse_recipients_dedupes_display_name_against_bare_address() {
    // The same person configured once with a display name and once
    // bare (or in different case) is one recipient, not two reports.
    let parsed = parse_recipients(&[
        "Manager <manager@example.com>".to_string(),
        "manager@example.com".to_string(),
        "MANAGER@example.com".to_string(),
    ])
    .unwrap();
    assert_eq!(parsed.len(), 1, "display-name and bare forms dedupe");
    assert_eq!(parsed[0].name.as_deref(), Some("Manager"));
    assert_eq!(parsed[0].email.to_string(), "manager@example.com");

    // Surrounding whitespace (tabs/newlines from a pasted config
    // value) is trimmed before parsing, for bare and display forms.
    let parsed = parse_recipients(&[
        "\t owner@example.com \r\n".to_string(),
        " Manager <manager@example.com>\n".to_string(),
    ])
    .unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].email.to_string(), "owner@example.com");
    assert_eq!(parsed[1].email.to_string(), "manager@example.com");

    // A blank entry is refused as empty, naming its position only.
    let err = parse_recipients(&["owner@example.com".to_string(), " \t ".to_string()]).unwrap_err();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(err.contains("empty address"), "{err}");
}

#[tokio::test]
async fn deliver_recipients_records_bare_address_for_display_name() {
    // The ledger is keyed by the bare address the filter looks up.
    // Recording the display-name form would hash to a different
    // ledger row, so the re-poll would send a second copy.
    let db = test_db();
    let period = "2026-12-30";
    let all = parse_recipients(&["Manager <manager@example.com>".to_string()]).unwrap();

    let db_record = db.clone();
    let period_record = period.to_string();
    let sent = deliver_recipients(
        all.clone(),
        |_mailbox: lettre::message::Mailbox| async { Ok(()) },
        move |email: String| {
            let db = db_record.clone();
            let period = period_record.clone();
            async move { record_delivery(&db, &period, email).await }
        },
    )
    .await
    .unwrap();
    assert_eq!(sent, 1);
    assert!(
        undelivered(&db, period, all).is_empty(),
        "a display-name recipient recorded as delivered must filter out on re-poll"
    );
}

#[tokio::test]
async fn send_email_via_smtp_trims_padded_from_address() {
    // A From value pasted with surrounding whitespace still sends
    // from the bare address; only the ends are trimmed. lettre
    // itself tolerates space/tab/CRLF padding, so the pin uses
    // vertical-tab/NBSP/form-feed padding that only trim removes.
    let stub = SmtpStub::start();
    let mut config = stub.config();
    config.from = "\u{b}\u{a0}pos@example.com\u{a0}\u{c}".into();
    let recipients = parse_recipients(&["owner@example.com".to_string()]).unwrap();

    let sent = send_email_via_smtp(&config, &report_email(), recipients, |_email| async {
        Ok(())
    })
    .await
    .expect("padded from address is trimmed and sends");
    assert_eq!(sent, 1);
    let captured = stub.captured();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].mail_from, "pos@example.com");
    assert_eq!(captured[0].rcpt_to, ["owner@example.com"]);
}

#[tokio::test]
async fn scheduled_report_carries_configured_store_name_or_default() {
    // The report must name the configured store; with none
    // configured it falls back to the kasir.mu Store default rather
    // than rendering a blank name.
    let stub = SmtpStub::start();

    let db = test_db();
    let schedule = due_schedule(vec!["owner@example.com"]);
    seed_scheduler(&db, &stub.config(), &schedule).await;
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        store.set_store_name("Toko Uji").expect("set store name");
    }
    try_send_scheduled(&db)
        .await
        .expect("configured store name sends");
    let captured = stub.captured();
    assert_eq!(captured.len(), 1);
    assert!(
        captured[0].data.contains("Toko Uji"),
        "report carries the configured store name: {}",
        captured[0].data
    );

    let db = test_db();
    seed_scheduler(&db, &stub.config(), &schedule).await;
    try_send_scheduled(&db)
        .await
        .expect("default store name sends");
    let captured = stub.captured();
    assert_eq!(captured.len(), 2);
    assert!(
        captured[1].data.contains("kasir.mu Store"),
        "report falls back to the default store name: {}",
        captured[1].data
    );
}

#[tokio::test]
async fn delivered_ledger_matches_recipient_case_insensitively_across_polls() {
    // parse_recipients treats case variants of an address as one
    // recipient; the delivery ledger must use the same identity.
    // Otherwise a recipient delivered as "Owner@Example.com" whose
    // configured address is later written "owner@example.com" (or
    // the reverse) is sent the same period's report again on the
    // re-poll after a partial failure.
    let db = test_db();
    let period = "2026-12-31";
    let first = parse_recipients(&["Owner@Example.com".to_string()]).unwrap();
    let db_record = db.clone();
    let period_record = period.to_string();
    let sent = deliver_recipients(
        first,
        |_mailbox: lettre::message::Mailbox| async { Ok(()) },
        move |email: String| {
            let db = db_record.clone();
            let period = period_record.clone();
            async move { record_delivery(&db, &period, email).await }
        },
    )
    .await
    .unwrap();
    assert_eq!(sent, 1);
    let repoll = parse_recipients(&["owner@example.com".to_string()]).unwrap();
    assert!(
        undelivered(&db, period, repoll).is_empty(),
        "case-variant of a delivered recipient must filter out on re-poll"
    );

    // Ledger rows written before canonicalisation (mixed case as
    // recorded) must still match a lowercase-configured recipient.
    record_delivery(&db, period, "Legacy@Example.com".to_string())
        .await
        .unwrap();
    let repoll = parse_recipients(&["legacy@example.com".to_string()]).unwrap();
    assert!(
        undelivered(&db, period, repoll).is_empty(),
        "legacy mixed-case ledger row must filter out on re-poll"
    );
}

#[tokio::test]
async fn permanently_rejected_recipient_does_not_starve_later_recipients() {
    // A recipient the relay permanently refuses (typo'd domain, dead
    // mailbox) must not starve everyone after them: aborting on the
    // first send failure meant later recipients were never attempted
    // on ANY poll, period after period, while the ledger correctly
    // kept the delivered ones from being re-sent. Send failures are
    // per-recipient; only a ledger-record failure may abort the list.
    let db = test_db();
    let period = "2027-01-01";
    let all = parse_recipients(&[
        "dead@example.com".to_string(),
        "manager@example.com".to_string(),
        "auditor@example.com".to_string(),
    ])
    .unwrap();

    for poll in 0..2 {
        let attempts = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let attempts_send = attempts.clone();
        let db_record = db.clone();
        let period_record = period.to_string();
        let err = deliver_recipients(
            undelivered(&db, period, all.clone()),
            move |mailbox: lettre::message::Mailbox| {
                let attempts = attempts_send.clone();
                async move {
                    let email = mailbox.email.to_string();
                    attempts.lock().unwrap().push(email.clone());
                    if email == "dead@example.com" {
                        Err("smtp refused".to_string())
                    } else {
                        Ok(())
                    }
                }
            },
            move |email: String| {
                let db = db_record.clone();
                let period = period_record.clone();
                async move { record_delivery(&db, &period, email).await }
            },
        )
        .await
        .unwrap_err();
        assert!(err.contains("recipient #1"), "poll {poll}: {err}");
        assert!(!err.contains('@'), "errors must not carry addresses: {err}");
        let expected: &[&str] = if poll == 0 {
            &[
                "dead@example.com",
                "manager@example.com",
                "auditor@example.com",
            ]
        } else {
            // Re-poll: delivered recipients are filtered by the ledger,
            // only the permanently rejected one is retried.
            &["dead@example.com"]
        };
        assert_eq!(
            attempts.lock().unwrap().as_slice(),
            expected,
            "poll {poll} attempts"
        );
    }

    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert!(!email_sender::recipient_delivered(&store, period, "dead@example.com").unwrap());
    assert!(email_sender::recipient_delivered(&store, period, "manager@example.com").unwrap());
    assert!(email_sender::recipient_delivered(&store, period, "auditor@example.com").unwrap());
}
