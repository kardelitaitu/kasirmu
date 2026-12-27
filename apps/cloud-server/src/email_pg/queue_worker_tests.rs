//! Tests for the scheduled-report period key and the zone it is resolved in.
//!
//! `period_for_schedule` decides the `(tenant, period)` claim slot that makes a
//! scheduled delivery exactly-once, and `resolve_now_in_timezone` decides which
//! wall clock that period is computed against. Both were untested: the claim key
//! would change shape silently for a merchant whose `timezone` the resolver does
//! not recognise, and the monthly key could name the previous month.
//!
//! REPORT-SCHEDULE-ZONE-FALLBACK-01 pins the current boundary here without
//! changing it — the ruling (widen the table, validate at the door, or adopt
//! `chrono-tz`) belongs to the owner.

use super::*;
use chrono::{FixedOffset, TimeZone, Utc};

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn schedule(cadence: &str, timezone: &str) -> ReportScheduleConfig {
    ReportScheduleConfig {
        enabled: true,
        cadence: cadence.into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["owner@example.test".into()],
        send_at_time: "08:00".into(),
        timezone: timezone.into(),
        lookback_days: 1,
    }
}

#[test]
fn a_monthly_period_key_is_the_month_in_the_schedule_zone() {
    // 2026-01-01T00:30+07:00 is still 2025-12-31 in UTC.
    let local = FixedOffset::east_opt(7 * 3600).unwrap();
    let now = Utc
        .with_ymd_and_hms(2025, 12, 31, 17, 30, 0)
        .unwrap()
        .with_timezone(&local);
    assert_eq!(
        period_for_schedule(&schedule("monthly", "Asia/Jakarta"), now),
        "2026-01",
        "the claim slot must be the merchant's month, never the UTC month"
    );
}

#[test]
fn a_weekly_period_key_anchors_on_that_zones_monday() {
    // 2026-01-01 is a Thursday; the Monday of that week is 2025-12-29.
    let local = FixedOffset::east_opt(7 * 3600).unwrap();
    let now = Utc
        .with_ymd_and_hms(2025, 12, 31, 17, 30, 0)
        .unwrap()
        .with_timezone(&local);
    assert_eq!(
        period_for_schedule(&schedule("weekly", "Asia/Jakarta"), now),
        "2025-12-29"
    );
}

/// REPORT-SCHEDULE-ZONE-FALLBACK-01 — CLOSED round 243 (2026-12-24).
///
/// This pin used to assert the DEFECT: the scheduler carried its own zone table,
/// so `Asia/Bangkok` fell back to UTC and a +07 merchant opening January at
/// 00:00 local computed December and claimed a slot already shipped. The
/// scheduler now resolves through `crate::timezone`, the same table the report
/// bucketing query uses, and the table lists Bangkok at +07:00.
#[test]
fn a_zone_the_scheduler_once_did_not_know_offsets_the_schedule_now() {
    let bangkok = resolve_now_in_timezone("Asia/Bangkok");
    assert_eq!(
        bangkok.offset().local_minus_utc(),
        7 * 3600,
        "Asia/Bangkok must resolve to +07:00, not fall back to UTC"
    );
    let listed = resolve_now_in_timezone("Asia/Jakarta");
    assert_eq!(
        listed.offset().local_minus_utc(),
        7 * 3600,
        "the two +07 zones must agree"
    );

    // The merchant's own midnight, and the month it must claim.
    let bangkok_midnight = Utc
        .with_ymd_and_hms(2025, 12, 31, 17, 0, 0)
        .unwrap()
        .with_timezone(bangkok.offset());
    assert_eq!(
        period_for_schedule(&schedule("monthly", "Asia/Bangkok"), bangkok_midnight),
        "2026-01",
        "a merchant opening January must claim the January slot"
    );
}

/// REPORT-SCHEDULE-ZONE-FALLBACK-01, second spelling — CLOSED round 243.
///
/// The report parser accepts an ISO fixed offset (`+07:00`) and the scheduler
/// used to read the same saved string as UTC, so one value bucketed a report at
/// +07 and scheduled it at +00. Both engines now resolve it identically.
#[test]
fn both_engines_read_the_iso_offset_spelling_the_same_way() {
    let iso = resolve_now_in_timezone("+07:00");
    assert_eq!(
        iso.offset().local_minus_utc(),
        7 * 3600,
        "the ISO spelling must resolve to +07:00"
    );
    let utc_plus = resolve_now_in_timezone("UTC+7");
    assert_eq!(
        utc_plus.offset().local_minus_utc(),
        iso.offset().local_minus_utc(),
        "both spellings of the same offset must agree"
    );
    let january_first = Utc
        .with_ymd_and_hms(2025, 12, 31, 17, 0, 0)
        .unwrap()
        .with_timezone(iso.offset());
    assert_eq!(
        period_for_schedule(&schedule("monthly", "+07:00"), january_first),
        "2026-01"
    );
}

// ── Per-recipient delivery ledger (cloud mirror of desktop e34133a5f) ──

#[test]
fn parse_recipients_pg_validates_and_dedupes_before_any_send() {
    let parsed = parse_recipients_pg(&[
        " Owner@Example.test ".to_string(),
        "owner@example.test".to_string(),
        "second@example.test".to_string(),
    ])
    .unwrap();
    let emails: Vec<String> = parsed.iter().map(|m| m.email.to_string()).collect();
    assert_eq!(emails, ["Owner@Example.test", "second@example.test"]);

    // An invalid later recipient must refuse the whole list up front,
    // naming the position and never the address (PII).
    let err = parse_recipients_pg(&[
        "owner@example.test".to_string(),
        "not-an-address".to_string(),
    ])
    .unwrap_err();
    assert!(err.contains("#2"), "error names the position: {err}");
    assert!(
        !err.contains("not-an-address"),
        "error must not leak the address: {err}"
    );
}

#[test]
fn delivery_ledger_key_is_hashed_and_tenant_scoped() {
    let key = delivery_ledger_key_pg("tenant-a", "2026-01-15", " Owner@Example.test ");
    assert!(key.starts_with("report_delivery:2026-01-15:"), "{key}");
    assert!(key.ends_with(":tenant-a"), "{key}");
    assert!(
        !key.to_ascii_lowercase().contains("owner@example.test"),
        "recipient PII must not appear in the key: {key}"
    );
    // Normalisation matches the desktop ledger, and tenants never share.
    assert_eq!(
        key,
        delivery_ledger_key_pg("tenant-a", "2026-01-15", "owner@example.test")
    );
    assert_ne!(
        key,
        delivery_ledger_key_pg("tenant-b", "2026-01-15", "owner@example.test")
    );
}

#[tokio::test]
async fn partial_failure_repoll_sends_only_undelivered_pg() {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;

    let attempts: Rc<RefCell<Vec<String>>> = Rc::default();
    let ledger: Rc<RefCell<HashSet<String>>> = Rc::default();
    let recipients = parse_recipients_pg(&[
        "first@example.test".to_string(),
        "second@example.test".to_string(),
    ])
    .unwrap();

    // First poll: first recipient delivered + recorded, second refused.
    let attempts_send = attempts.clone();
    let ledger_record = ledger.clone();
    let result = deliver_and_close_pg(
        recipients.clone(),
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts_send.clone();
            async move {
                let email = mailbox.email.to_string();
                attempts.borrow_mut().push(email.clone());
                if email.starts_with("second@") {
                    Err("SMTP refused".to_string())
                } else {
                    Ok(())
                }
            }
        },
        move |email: String| {
            let ledger = ledger_record.clone();
            async move {
                ledger.borrow_mut().insert(email);
                Ok(())
            }
        },
        || async { Ok(()) },
    )
    .await;
    assert!(result.is_err(), "partial failure must surface");
    assert_eq!(ledger.borrow().len(), 1, "first delivery is recorded");

    // Re-poll: the ledger filters the delivered recipient out BEFORE
    // any send, so only the undelivered remainder is attempted.
    let ledger_lookup = ledger.clone();
    let undelivered = filter_undelivered_with(recipients, move |email: String| {
        let ledger = ledger_lookup.clone();
        async move { Ok(ledger.borrow().contains(&email)) }
    })
    .await
    .unwrap();
    assert_eq!(undelivered.len(), 1);

    let attempts_send = attempts.clone();
    let ledger_record = ledger.clone();
    let sent = deliver_and_close_pg(
        undelivered,
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts_send.clone();
            async move {
                attempts.borrow_mut().push(mailbox.email.to_string());
                Ok(())
            }
        },
        move |email: String| {
            let ledger = ledger_record.clone();
            async move {
                ledger.borrow_mut().insert(email);
                Ok(())
            }
        },
        || async { Ok(()) },
    )
    .await
    .unwrap();
    assert_eq!(sent, 1);
    assert_eq!(
        attempts.borrow().as_slice(),
        [
            "first@example.test",
            "second@example.test",
            "second@example.test"
        ],
        "the delivered recipient is never re-sent"
    );
    assert_eq!(ledger.borrow().len(), 2);
}

#[tokio::test]
async fn timestamp_failure_repoll_sends_nobody_pg() {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;

    let attempts: Rc<RefCell<Vec<String>>> = Rc::default();
    let ledger: Rc<RefCell<HashSet<String>>> = Rc::default();
    let recipients = parse_recipients_pg(&[
        "first@example.test".to_string(),
        "second@example.test".to_string(),
    ])
    .unwrap();

    // Every recipient delivered and recorded, then recording the
    // sent-timestamp fails — the period looks unsent to the scheduler.
    let attempts_send = attempts.clone();
    let ledger_record = ledger.clone();
    let result = deliver_and_close_pg(
        recipients.clone(),
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts_send.clone();
            async move {
                attempts.borrow_mut().push(mailbox.email.to_string());
                Ok(())
            }
        },
        move |email: String| {
            let ledger = ledger_record.clone();
            async move {
                ledger.borrow_mut().insert(email);
                Ok(())
            }
        },
        || async { Err("settings write failed".to_string()) },
    )
    .await;
    assert!(result.is_err());
    assert_eq!(attempts.borrow().len(), 2);

    // Re-poll: remainder is empty, so only the timestamp is recorded —
    // nobody is sent the report again.
    let ledger_lookup = ledger.clone();
    let undelivered = filter_undelivered_with(recipients, move |email: String| {
        let ledger = ledger_lookup.clone();
        async move { Ok(ledger.borrow().contains(&email)) }
    })
    .await
    .unwrap();
    assert_eq!(undelivered, []);

    let attempts_send = attempts.clone();
    let sent = deliver_and_close_pg(
        undelivered,
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts_send.clone();
            async move {
                attempts.borrow_mut().push(mailbox.email.to_string());
                Ok(())
            }
        },
        |_email: String| async { Ok(()) },
        || async { Ok(()) },
    )
    .await
    .unwrap();
    assert_eq!(sent, 0);
    assert_eq!(
        attempts.borrow().len(),
        2,
        "timestamp-failure re-poll must not touch SMTP"
    );
}

#[tokio::test]
async fn record_failure_aborts_before_next_recipient_pg() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let attempts: Rc<RefCell<Vec<String>>> = Rc::default();
    let recipients = parse_recipients_pg(&[
        "first@example.test".to_string(),
        "second@example.test".to_string(),
    ])
    .unwrap();
    let attempts_send = attempts.clone();
    let result = deliver_and_close_pg(
        recipients,
        move |mailbox: lettre::message::Mailbox| {
            let attempts = attempts_send.clone();
            async move {
                attempts.borrow_mut().push(mailbox.email.to_string());
                Ok(())
            }
        },
        |_email: String| async { Err("ledger write failed".to_string()) },
        || async { Ok(()) },
    )
    .await;
    assert!(result.is_err());
    assert_eq!(
        attempts.borrow().as_slice(),
        ["first@example.test"],
        "continuing would deliver reports the ledger cannot prove"
    );
}

#[tokio::test]
async fn ledger_lookup_failure_errors_instead_of_guessing_pg() {
    let recipients = parse_recipients_pg(&["first@example.test".to_string()]).unwrap();
    let result = filter_undelivered_with(recipients, |_email: String| async {
        Err("DB error: connection reset".to_string())
    })
    .await;
    assert!(
        result.is_err(),
        "a failed lookup is unknown, never undelivered"
    );
}

// ── Tenant ordering, recipient refusal arms, period edges ──────────

#[test]
fn active_tenants_default_first_then_alphabetical_deduped() {
    assert_eq!(
        order_active_tenants(vec![
            "zeta".into(),
            "".into(),
            "alpha".into(),
            "zeta".into(),
            "default".into(),
            "alpha".into(),
        ]),
        ["default", "alpha", "zeta"]
    );
    // Fresh deployment: no tenant rows at all still serves `default`
    // (bare-key config), and empties never become a tenant cycle.
    assert_eq!(order_active_tenants(vec![]), ["default"]);
    assert_eq!(
        order_active_tenants(vec!["".into(), "".into()]),
        ["default"]
    );
    // A tenant literally named like the default only appears once.
    assert_eq!(
        order_active_tenants(vec!["default".into(), "default".into()]),
        ["default"]
    );
}

#[test]
fn parse_recipients_pg_refuses_blank_entries_by_position() {
    let err =
        parse_recipients_pg(&["owner@example.test".to_string(), "   ".to_string()]).unwrap_err();
    assert!(err.contains("#2"), "{err}");
    assert!(err.contains("empty"), "{err}");
    // Empty list is not an error here; the caller warns and skips.
    assert_eq!(parse_recipients_pg(&[]).unwrap(), []);
    // Display-name form dedupes against the bare canonical address.
    let parsed = parse_recipients_pg(&[
        "Owner <owner@example.test>".to_string(),
        "OWNER@example.test".to_string(),
    ])
    .unwrap();
    assert_eq!(parsed.len(), 1);
}

#[test]
fn period_keys_daily_unknown_and_week_edges() {
    let local = FixedOffset::east_opt(7 * 3600).unwrap();
    // 2026-01-04 is a Sunday; its Monday-start week began 2025-12-29.
    let sunday = Utc
        .with_ymd_and_hms(2026, 1, 4, 1, 0, 0)
        .unwrap()
        .with_timezone(&local);
    assert_eq!(
        period_for_schedule(&schedule("weekly", "Asia/Jakarta"), sunday),
        "2025-12-29"
    );
    // Monday itself anchors on itself.
    let monday = Utc
        .with_ymd_and_hms(2025, 12, 29, 1, 0, 0)
        .unwrap()
        .with_timezone(&local);
    assert_eq!(
        period_for_schedule(&schedule("weekly", "Asia/Jakarta"), monday),
        "2025-12-29"
    );
    assert_eq!(
        period_for_schedule(&schedule("daily", "Asia/Jakarta"), sunday),
        "2026-01-04"
    );
    // Unknown cadence falls back to the daily bucket (pinned hazard:
    // a typo'd cadence claims daily slots, never a shared empty key).
    assert_eq!(
        period_for_schedule(&schedule("hourly", "Asia/Jakarta"), sunday),
        "2026-01-04"
    );
    assert_eq!(
        period_for_schedule(&schedule("monthly", "Asia/Jakarta"), sunday),
        "2026-01"
    );
}

#[tokio::test]
async fn deliver_errors_name_position_never_the_address() {
    let recipients = parse_recipients_pg(&["first@example.test".to_string()]).unwrap();
    let err = deliver_and_close_pg(
        recipients,
        |_mailbox: lettre::message::Mailbox| async { Err("SMTP refused".to_string()) },
        |_email: String| async { Ok(()) },
        || async { Ok(()) },
    )
    .await
    .unwrap_err();
    assert!(err.contains("recipient #1"), "{err}");
    assert!(!err.contains("first@example.test"), "PII leak: {err}");

    // Stamp failure surfaces as its own named error after sends.
    let recipients = parse_recipients_pg(&["first@example.test".to_string()]).unwrap();
    let err = deliver_and_close_pg(
        recipients,
        |_mailbox: lettre::message::Mailbox| async { Ok(()) },
        |_email: String| async { Ok(()) },
        || async { Err("settings write failed".to_string()) },
    )
    .await
    .unwrap_err();
    assert!(err.contains("sent-timestamp"), "{err}");
}

#[tokio::test]
async fn advisory_guard_without_connection_releases_as_noop() {
    // release() after take()/already-released, and Drop with no
    // connection, must be quiet no-ops for both acquired states.
    for acquired in [true, false] {
        let mut guard = AdvisoryLockGuard {
            conn: None,
            acquired,
            tenant: "tenant-a".into(),
        };
        guard.release().await;
        guard.release().await;
        // Implicit drop at the end of the iteration: also a quiet no-op.
    }
}

#[tokio::test]
async fn filter_undelivered_preserves_order_and_drops_delivered() {
    let recipients = parse_recipients_pg(&[
        "a@example.test".to_string(),
        "b@example.test".to_string(),
        "c@example.test".to_string(),
    ])
    .unwrap();
    let undelivered = filter_undelivered_with(recipients, |email: String| async move {
        Ok(email.starts_with('b'))
    })
    .await
    .unwrap();
    let emails: Vec<String> = undelivered.iter().map(|m| m.email.to_string()).collect();
    assert_eq!(emails, ["a@example.test", "c@example.test"]);
}

// ── Whole-cycle + refusal arms on Postgres ─────────────────────────
//
// `try_send_scheduled_pg` (the per-cycle tenant walk) had no executed
// test: every PG test drove the per-tenant inner cycle directly, so a
// per-tenant error aborting the walk — one tenant's bad recipient list
// silently stopping every later tenant's report — would ship unseen.
// The inner refusal arms (empty recipients, invalid SMTP config,
// invalid from-address, not-due) were likewise unexecuted: each must
// refuse/skip BEFORE the period claim, or a misconfiguration would
// burn the period and the corrected config could never send.

async fn queue_worker_pg_pool() -> Option<Pool> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => Some(pool),
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG queue-worker integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    }
}

/// Seed a daily schedule (due at `send_at_time` UTC) + SMTP config for
/// `tenant`. Returns the period a due cycle would claim.
async fn seed_queue_tenant(
    pool: &Pool,
    tenant: &str,
    send_at_time: String,
    recipients: Vec<String>,
    smtp_host: &str,
    smtp_from: &str,
) -> String {
    use kasirmu_core::export::REPORT_SCHEDULE_SETTINGS_KEY;
    use kasirmu_core::export::email_report::{SMTP_CONFIG_SETTINGS_KEY, SmtpConfig};

    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients,
        send_at_time,
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    let period = period_for_schedule(&schedule, resolve_now_in_timezone(&schedule.timezone));
    set_setting_scoped_pg(
        pool,
        SMTP_CONFIG_SETTINGS_KEY,
        &serde_json::to_string(&SmtpConfig {
            host: smtp_host.into(),
            port: 2525,
            username: None,
            password: None,
            from: smtp_from.into(),
            use_tls: false,
        })
        .unwrap(),
        tenant,
    )
    .await
    .unwrap();
    set_setting_scoped_pg(
        pool,
        REPORT_SCHEDULE_SETTINGS_KEY,
        &serde_json::to_string(&schedule).unwrap(),
        tenant,
    )
    .await
    .unwrap();
    period
}

async fn queue_claim_count(pool: &Pool, tenant: &str) -> i64 {
    pool.get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM sent_reports WHERE tenant_id = $1",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0)
}

async fn cleanup_queue_tenant(pool: &Pool, tenant: &str) {
    let client = pool.get().await.unwrap();
    // Scoped settings keys and delivery-ledger keys both end `:{tenant}`.
    client
        .execute("DELETE FROM settings WHERE key LIKE '%:' || $1", &[&tenant])
        .await
        .unwrap();
    client
        .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
    client
        .execute("DELETE FROM tenant_plans WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
}

/// One tenant's refusal must not abort the cycle: the bad tenant sorts
/// first, errors on its invalid recipient before claiming, and the
/// later tenant still closes its period (ledger-complete, so it stamps
/// the sent-timestamp without touching SMTP). The cycle itself is Ok —
/// only enumeration-level DB failure aborts it.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_cycle_continues_past_a_tenant_refusal() {
    let Some(pool) = queue_worker_pg_pool().await else {
        return;
    };
    let bad = format!("aaa-pg-cycle-bad-{}", uuid::Uuid::now_v7());
    let good = format!("zzz-pg-cycle-good-{}", uuid::Uuid::now_v7());
    let due_now = Utc::now().format("%H:%M").to_string();

    seed_queue_tenant(
        &pool,
        &bad,
        due_now.clone(),
        vec!["not-an-address".into()],
        "127.0.0.1",
        "reports@example.test",
    )
    .await;
    let good_period = seed_queue_tenant(
        &pool,
        &good,
        due_now,
        vec!["owner@example.test".into()],
        "127.0.0.1",
        "reports@example.test",
    )
    .await;
    // The good tenant's sole recipient already has this period's
    // report; its cycle must close the period with the stamp alone.
    record_recipient_delivered_pg(&pool, &good, &good_period, "owner@example.test")
        .await
        .unwrap();
    for tenant in [&bad, &good] {
        pool.get()
            .await
            .unwrap()
            .execute(
                "INSERT INTO tenant_plans (tenant_id, plan, updated_at) \
                 VALUES ($1, 'free', now()::text) ON CONFLICT DO NOTHING",
                &[tenant],
            )
            .await
            .unwrap();
    }

    try_send_scheduled_pg(&pool)
        .await
        .expect("a per-tenant refusal is logged, never cycle-aborting");

    assert_eq!(
        queue_claim_count(&pool, &bad).await,
        0,
        "an invalid recipient refuses before the period claim"
    );
    assert!(
        get_setting_scoped_pg(&pool, LAST_SENT_KEY, &bad)
            .await
            .unwrap()
            .is_none(),
        "the refused tenant stamps nothing"
    );
    assert!(
        get_setting_scoped_pg(&pool, LAST_SENT_KEY, &good)
            .await
            .unwrap()
            .is_some(),
        "the later tenant still ran and closed its period"
    );
    assert_eq!(
        queue_claim_count(&pool, &good).await,
        0,
        "a ledger-complete period closes without a fresh claim"
    );

    cleanup_queue_tenant(&pool, &bad).await;
    cleanup_queue_tenant(&pool, &good).await;
}

/// One refusal-arm case: `(label, send_at, recipients, host, from,
/// expected error fragment)`. Named because the six-field tuple trips
/// `clippy::type_complexity` under `-D warnings`, and the name keeps
/// which `&str` is the host and which the from-address readable at the
/// table below.
type RefusalArmCase<'a> = (
    &'a str,
    String,
    Vec<String>,
    &'a str,
    &'a str,
    Option<&'a str>,
);

/// Misconfiguration and not-due arms refuse/skip before any claim, so
/// fixing the config inside the window can still send: empty recipient
/// list and a not-due schedule are quiet no-ops; an empty SMTP host
/// and a from-address the mailbox parser rejects are named errors.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_refusal_arms_never_burn_the_period() {
    let Some(pool) = queue_worker_pg_pool().await else {
        return;
    };
    let due_now = Utc::now().format("%H:%M").to_string();
    let not_due = (Utc::now() + chrono::Duration::hours(6))
        .format("%H:%M")
        .to_string();

    let cases: Vec<RefusalArmCase<'_>> = vec![
        (
            "empty-recipients",
            due_now.clone(),
            vec![],
            "127.0.0.1",
            "reports@example.test",
            None,
        ),
        (
            "not-due",
            not_due,
            vec!["owner@example.test".into()],
            "127.0.0.1",
            "reports@example.test",
            None,
        ),
        (
            "empty-host",
            due_now.clone(),
            vec!["owner@example.test".into()],
            "",
            "reports@example.test",
            Some("Invalid SMTP config"),
        ),
        (
            "bad-from",
            due_now,
            vec!["owner@example.test".into()],
            "127.0.0.1",
            "reports@.test",
            Some("Invalid from address"),
        ),
    ];
    for (label, send_at, recipients, host, from, expected_err) in cases {
        let tenant = format!("pg-refusal-{label}-{}", uuid::Uuid::now_v7());
        seed_queue_tenant(&pool, &tenant, send_at, recipients, host, from).await;

        let result = try_send_scheduled_tenant_inner_pg(&pool, &tenant).await;
        match expected_err {
            None => result.unwrap_or_else(|e| panic!("{label} must be a quiet no-op: {e}")),
            Some(fragment) => {
                let err = result.expect_err(&format!("{label} must refuse"));
                assert!(err.contains(fragment), "{label}: {err}");
            }
        }
        assert_eq!(
            queue_claim_count(&pool, &tenant).await,
            0,
            "{label} must not burn the period claim"
        );
        assert!(
            get_setting_scoped_pg(&pool, LAST_SENT_KEY, &tenant)
                .await
                .unwrap()
                .is_none(),
            "{label} must not stamp a send that never happened"
        );
        cleanup_queue_tenant(&pool, &tenant).await;
    }
}
