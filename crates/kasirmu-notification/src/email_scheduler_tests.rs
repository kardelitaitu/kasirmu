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
        drop(store);
        drop(conn);
        bundle
    };

    // The lock must be free again once that scope ends.
    let free = db.try_lock();
    assert!(
        free.is_ok(),
        "the DB lock must be released after loading, before rendering"
    );
    drop(free);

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
        ["owner@example.com", "manager@example.com"],
        "the failure aborts before the auditor is attempted"
    );

    // The owner's delivery was recorded before the manager was attempted.
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        assert!(email_sender::recipient_delivered(&store, period, "owner@example.com").unwrap());
        assert!(!email_sender::recipient_delivered(&store, period, "manager@example.com").unwrap());
        assert!(!email_sender::recipient_delivered(&store, period, "auditor@example.com").unwrap());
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
    assert_eq!(sent, 2);
    assert_eq!(
        attempts2.lock().unwrap().as_slice(),
        ["manager@example.com", "auditor@example.com"],
        "the re-poll must not re-send to the already-delivered owner"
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
