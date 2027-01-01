use super::*;
use crate::SettingsStore;
use crate::test_support::{FakeSettings, test_offset_resolver};

#[test]
fn should_send_daily_within_window() {
    let store = FakeSettings::default();
    // send_at_time to current UTC time ± 1 min (within 2-min window)
    let now = Utc::now();
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: now.format("%H:%M").to_string(),
        timezone: "UTC".to_string(),
        ..ReportScheduleConfig::default()
    };

    // Should return true (no last_sent_at record yet)
    let result = should_send_scheduled(&store, &schedule, test_offset_resolver).unwrap();
    assert!(
        result,
        "should send when within time window and no prior send"
    );
}

#[test]
fn should_send_daily_outside_window() {
    let store = FakeSettings::default();
    // Set a time far from now (3 hours before current)
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: Utc::now()
            .checked_sub_signed(chrono::Duration::hours(3))
            .unwrap()
            .format("%H:%M")
            .to_string(),
        timezone: "UTC".to_string(),
        ..ReportScheduleConfig::default()
    };

    let result = should_send_scheduled(&store, &schedule, test_offset_resolver).unwrap();
    assert!(!result, "should NOT send when outside time window");
}

#[test]
fn dedup_blocks_same_day() {
    let store = FakeSettings::default();

    // Record a send "today"
    record_sent_timestamp(&store).unwrap();

    let now = Utc::now();
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: now.format("%H:%M").to_string(),
        timezone: "UTC".to_string(),
        ..ReportScheduleConfig::default()
    };

    let result = should_send_scheduled(&store, &schedule, test_offset_resolver).unwrap();
    assert!(!result, "dedup should block same-day resend");
}

#[test]
fn dedup_blocks_a_resend_when_the_utc_date_differs_from_the_store_date() {
    // SCHED-01: Asia/Jakarta is UTC+7, so a 06:00 store-time send on the
    // 10th is 23:00 UTC on the 9th. record_sent_timestamp stores the UTC
    // instant, so the old date-prefix dedup compared the 9th with the
    // store-local 10th, read the send as "not yet today", and re-sent the
    // report on every poll inside the two-minute window.
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: "06:00".to_string(),
        timezone: "Asia/Jakarta".to_string(),
        ..ReportScheduleConfig::default()
    };
    let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 9, 23, 0, 0).unwrap();
    let last_sent = Some("2026-12-09T23:00:00Z".to_string());

    let result = should_send_scheduled_at(&schedule, last_sent, now, test_offset_resolver).unwrap();
    assert!(
        !result,
        "the same store-local day must not resend a daily report"
    );
}

#[test]
fn dedup_blocks_a_resend_when_the_store_date_is_behind_utc() {
    // America/New_York is UTC-05:00: 20:00 store time on the 10th is 01:00
    // UTC on the 11th, so the stored stamp is a day AHEAD of the local day.
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: "20:00".to_string(),
        timezone: "America/New_York".to_string(),
        ..ReportScheduleConfig::default()
    };
    let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 11, 1, 0, 0).unwrap();
    let last_sent = Some("2026-12-11T01:00:00Z".to_string());

    let result = should_send_scheduled_at(&schedule, last_sent, now, test_offset_resolver).unwrap();
    assert!(
        !result,
        "a stamp one UTC day ahead must still cover the store-local day"
    );
}

#[test]
fn dedup_still_sends_for_a_previous_store_local_day() {
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: "06:00".to_string(),
        timezone: "Asia/Jakarta".to_string(),
        ..ReportScheduleConfig::default()
    };
    let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 9, 23, 0, 0).unwrap();
    // 2026-12-08T23:00Z is 09:00 on the 9th in Jakarta - a previous day.
    let last_sent = Some("2026-12-08T23:00:00Z".to_string());

    let result = should_send_scheduled_at(&schedule, last_sent, now, test_offset_resolver).unwrap();
    assert!(result, "a new store-local day must send");
}

#[test]
fn dedup_treats_an_unparseable_stamp_as_unsent() {
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".to_string(),
        send_at_time: "06:00".to_string(),
        timezone: "Asia/Jakarta".to_string(),
        ..ReportScheduleConfig::default()
    };
    let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 9, 23, 0, 0).unwrap();

    let result = should_send_scheduled_at(
        &schedule,
        Some("not-a-timestamp".to_string()),
        now,
        test_offset_resolver,
    )
    .unwrap();
    assert!(result, "an unreadable stamp must not silence the report");
}

#[test]
fn weekly_blocks_non_monday() {
    let store = FakeSettings::default();
    // Set send time to current time so time check passes
    let now = Utc::now();
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "weekly".to_string(),
        send_at_time: now.format("%H:%M").to_string(),
        timezone: "UTC".to_string(),
        ..ReportScheduleConfig::default()
    };

    let result = should_send_scheduled(&store, &schedule, test_offset_resolver).unwrap();

    // Only true if today is Monday AND time window matches
    let is_monday = now.weekday() == chrono::Weekday::Mon;
    assert_eq!(result, is_monday, "weekly should only send on Mondays");
}

#[test]
fn monthly_blocks_non_first() {
    let store = FakeSettings::default();
    let now = Utc::now();
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "monthly".to_string(),
        send_at_time: now.format("%H:%M").to_string(),
        timezone: "UTC".to_string(),
        ..ReportScheduleConfig::default()
    };

    let result = should_send_scheduled(&store, &schedule, test_offset_resolver).unwrap();
    let is_first = now.day() == 1;
    assert_eq!(result, is_first, "monthly should only send on the 1st");
}

#[test]
fn filter_removes_unchecked_types() {
    use crate::ExportMetadata;

    let mut bundle = AnalyticsBundle {
        metadata: ExportMetadata {
            exported_at: String::default(),
            tenant_id: String::default(),
            store_name: String::default(),
            version: String::default(),
        },
        daily_revenue: vec![crate::rows::DailyRevenueRow {
            date: "2026-01-01".into(),
            total_minor: 1000,
            currency: "USD".into(),
            sale_count: 1,
            cogs_minor: 0,
            gross_profit_minor: 1000,
            gross_margin_percent: 100.0,
            refund_minor: 0,
            net_revenue_minor: 0,
        }],
        weekly_revenue: vec![crate::rows::WeeklyRevenueRow {
            week_start: "2026-01-01".into(),
            total_minor: 1000,
            currency: "USD".into(),
            sale_count: 1,
            cogs_minor: 0,
            gross_profit_minor: 1000,
            gross_margin_percent: 100.0,
            refund_minor: 0,
            net_revenue_minor: 0,
        }],
        monthly_revenue: vec![],
        top_products: vec![],
        hourly_heatmap: vec![],
        category_breakdown: vec![],
        low_stock_alerts: vec![],
        active_stock_alerts: vec![],
        category_popularity: vec![],
        category_forecast: vec![],
    };

    // Only include weekly_revenue
    let types = vec!["weekly_revenue".to_string()];
    filter_analytics_bundle(&mut bundle, &types);

    assert!(
        bundle.daily_revenue.is_empty(),
        "daily_revenue should be filtered out"
    );
    assert!(
        !bundle.weekly_revenue.is_empty(),
        "weekly_revenue should be kept"
    );
}

#[test]
fn record_and_read_timestamp() {
    let store = FakeSettings::default();

    record_sent_timestamp(&store).unwrap();
    let val = store.get_setting(LAST_SENT_KEY).unwrap();
    assert!(val.is_some());
    assert!(val.unwrap().starts_with("20")); // ISO-8601 year
}
// ── COR-34: credentialed plaintext SMTP is refused (fail-closed) ──────────
//
// `build_smtp_transport` is the ONE implementation used by the cloud server, the
// desktop commands and the desktop scheduler (README at email_sender.rs:17-19). Its
// plaintext branch used to hand lettre `builder_dangerous` whatever credentials it had,
// which puts the SMTP username and password on the wire in clear. COR-34 made that an
// error; the module header records the fix and, until this test, nothing else did --
// `grep build_smtp_transport *_tests.rs` returned zero refs, so a regression here would
// silently downgrade every deployment to cleartext credentials and no gate would notice.
//
// The three cases below are the whole truth table of the guard:
//   1. plaintext + credentials            -> Err   (the leak COR-34 closes)
//   2. plaintext + NO credentials         -> Ok    (a local unauthenticated relay)
//   3. TLS + credentials                  -> Ok    (the intended authenticated path)
// Case 2 is the control. Without it, a guard that refused EVERY plaintext config would
// pass case 1 and quietly break every local relay deployment.

fn smtp(port: u16, use_tls: bool, creds: Option<(&str, &str)>) -> SmtpConfig {
    SmtpConfig {
        host: "localhost".to_string(),
        port,
        username: creds.map(|(u, _)| u.to_string()),
        password: creds.map(|(_, p)| p.to_string()),
        from: "reports@example.com".to_string(),
        use_tls,
    }
}

#[test]
fn plaintext_smtp_with_credentials_is_refused() {
    let err = build_smtp_transport(&smtp(587, false, Some(("user", "secret"))))
        .expect_err("credentialed plaintext SMTP must be refused, not built");
    assert!(
        err.contains("plaintext") && err.contains("credentials"),
        "the refusal must name the reason so an operator can act on it; got: {err}"
    );
}

#[test]
fn plaintext_smtp_without_credentials_is_allowed() {
    // The control case. A local relay that takes no credentials is legitimate, and
    // refusing it would be a regression dressed as a security fix.
    assert!(
        build_smtp_transport(&smtp(25, false, None)).is_ok(),
        "unauthenticated plaintext SMTP must still build"
    );
}

#[test]
fn tls_smtp_with_credentials_is_allowed() {
    assert!(
        build_smtp_transport(&smtp(587, true, Some(("user", "secret")))).is_ok(),
        "credentialed SMTP over STARTTLS is the intended path and must build"
    );
}

#[test]
fn implicit_tls_port_465_needs_no_use_tls_flag() {
    // email_sender.rs:66 treats port 465 as implicit TLS even when use_tls is false,
    // so credentials on 465 must NOT hit the refusal. This is the case a naive fix
    // ("refuse whenever use_tls is false") would break.
    assert!(
        build_smtp_transport(&smtp(465, false, Some(("user", "secret")))).is_ok(),
        "port 465 is implicit TLS; credentials there must build"
    );
}

// ── Per-recipient delivery ledger ────────────────────────────────────
//
// The sent-timestamp alone cannot express a partial delivery: if SMTP
// accepts recipient 1 and fails on recipient 2, the timestamp stays
// unrecorded and the next 60s poll re-sends to recipient 1. The ledger
// records each recipient immediately after their send succeeds, keyed
// by schedule period + a hash of the address (the address itself is PII
// and must not land in a settings key).

#[test]
fn delivery_ledger_records_and_checks_per_recipient() {
    let store = FakeSettings::default();

    assert!(
        !recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap(),
        "nothing is delivered before it is recorded"
    );
    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();
    assert!(
        recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap(),
        "a recorded recipient reads back as delivered"
    );
    // Recording twice (a re-poll racing itself) is idempotent.
    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();
    assert!(recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap());
}

#[test]
fn delivery_ledger_isolates_periods_and_recipients() {
    let store = FakeSettings::default();

    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();

    assert!(
        !recipient_delivered(&store, "2026-12-26", "owner@example.com").unwrap(),
        "a new period must send again"
    );
    assert!(
        !recipient_delivered(&store, "2026-12-25", "manager@example.com").unwrap(),
        "another recipient in the same period is not covered"
    );
    assert!(
        recipient_delivered(&store, "2026-12-25", " Owner@Example.COM ").unwrap(),
        "case and surrounding whitespace must not defeat dedup"
    );
}

#[test]
fn delivery_ledger_key_does_not_contain_the_recipient() {
    let store = FakeSettings::default();

    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();

    let keys = store.keys();
    assert!(
        !keys[0].contains("owner") && !keys[0].contains('@'),
        "the ledger key must hash the address, not embed it: {}",
        keys[0]
    );
    assert!(
        keys[0].starts_with("report_delivery:2026-12-25:"),
        "the key carries the period so stale rows can be pruned: {}",
        keys[0]
    );
}

#[test]
fn prune_stale_deliveries_keeps_only_the_current_period() {
    let store = FakeSettings::default();

    record_recipient_delivered(&store, "2026-12-24", "owner@example.com").unwrap();
    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();
    record_recipient_delivered(&store, "2026-12-25", "manager@example.com").unwrap();

    let pruned = prune_stale_deliveries(&store, "2026-12-25").unwrap();
    assert_eq!(pruned, 1, "only the stale-period row is pruned");
    assert!(!recipient_delivered(&store, "2026-12-24", "owner@example.com").unwrap());
    assert!(recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap());
    assert!(recipient_delivered(&store, "2026-12-25", "manager@example.com").unwrap());
}

#[test]
fn delivery_period_matches_the_schedule_cadence_and_timezone() {
    // 2026-12-09T23:00Z is already 2026-12-10 in Asia/Jakarta (UTC+7):
    // the ledger period must be the store-local period should_send uses,
    // or a re-poll would look up a different period than the send wrote.
    let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 9, 23, 0, 0).unwrap();
    let daily = ReportScheduleConfig {
        cadence: "daily".to_string(),
        timezone: "Asia/Jakarta".to_string(),
        ..ReportScheduleConfig::default()
    };
    assert_eq!(
        delivery_period_at(&daily, now, test_offset_resolver),
        "2026-12-10"
    );

    let monthly = ReportScheduleConfig {
        cadence: "monthly".to_string(),
        ..daily.clone()
    };
    assert_eq!(
        delivery_period_at(&monthly, now, test_offset_resolver),
        "2026-12"
    );

    // 2026-12-10 is a Thursday in ISO week 50 of 2026.
    let weekly = ReportScheduleConfig {
        cadence: "weekly".to_string(),
        ..daily
    };
    assert_eq!(
        delivery_period_at(&weekly, now, test_offset_resolver),
        "2026-W50"
    );
}

// ── SMTP transport refusal matrix ────────────────────────────────────
//
// `build_smtp_transport` is the shared choke point (cloud validates via
// `SmtpConfig::validate` first; the desktop command and the background
// scheduler do not), so the builder itself must fail closed on a config
// that cannot possibly deliver: a blank or whitespace-bearing host, port
// 0, or half a credential pair. Before this matrix, plaintext
// `builder_dangerous` happily built a transport for host "" / port 0 /
// "not a host", and a username with no password (or the reverse) was
// silently treated as NO credentials — an authenticated relay config
// downgraded to unauthenticated plaintext with no error anywhere.

fn smtp_full(
    host: &str,
    port: u16,
    use_tls: bool,
    username: Option<&str>,
    password: Option<&str>,
) -> SmtpConfig {
    SmtpConfig {
        host: host.to_string(),
        port,
        username: username.map(str::to_string),
        password: password.map(str::to_string),
        from: "reports@example.com".to_string(),
        use_tls,
    }
}

#[test]
fn blank_smtp_host_is_refused_in_every_mode() {
    for host in ["", "   ", "\t\n"] {
        for (port, use_tls) in [(25, false), (587, true), (465, false)] {
            let err = build_smtp_transport(&smtp_full(host, port, use_tls, None, None))
                .expect_err("a blank SMTP host must be refused, not built");
            assert!(
                err.contains("host"),
                "the refusal must name the host field; got: {err}"
            );
        }
    }
}

#[test]
fn smtp_host_with_embedded_whitespace_is_refused() {
    // A pasted "smtp example.com" is a config typo, not a relay. The TLS
    // path already refused it inside lettre; the plaintext path built it
    // and failed later with an opaque DNS error at send time.
    for use_tls in [false, true] {
        let err = build_smtp_transport(&smtp_full("smtp example.com", 587, use_tls, None, None))
            .expect_err("a host containing whitespace must be refused");
        assert!(err.contains("host"), "got: {err}");
    }
}

#[test]
fn smtp_host_surrounding_whitespace_is_trimmed() {
    // The mirror image: padding around an otherwise valid host (the
    // classic copy-paste) is recoverable, and `validate()` already lets
    // it through, so the builder trims rather than refusing.
    for (port, use_tls) in [(25, false), (587, true)] {
        assert!(
            build_smtp_transport(&smtp_full("  localhost  ", port, use_tls, None, None)).is_ok(),
            "a padded host must build after trimming (port {port}, tls {use_tls})"
        );
    }
}

#[test]
fn smtp_port_zero_is_refused_in_every_mode() {
    for (use_tls, creds) in [
        (false, (None, None)),
        (true, (None, None)),
        (true, (Some("user"), Some("secret"))),
        (false, (Some("user"), Some("secret"))),
    ] {
        let err = build_smtp_transport(&smtp_full("localhost", 0, use_tls, creds.0, creds.1))
            .expect_err("port 0 is not a deliverable SMTP port");
        assert!(
            err.contains("port"),
            "the refusal must name the port field; got: {err}"
        );
    }
}

#[test]
fn smtp_boundary_ports_build() {
    // Controls for the port-0 refusal: the ends of the u16 range are
    // legitimate configs (a local relay on port 1 is odd, not invalid).
    for port in [1, 65535] {
        assert!(
            build_smtp_transport(&smtp_full("localhost", port, false, None, None)).is_ok(),
            "port {port} must build"
        );
    }
}

#[test]
fn half_an_smtp_credential_pair_is_refused() {
    // Username without password and password without username both mean
    // "the admin configured authentication and half of it was lost"
    // (a masked-field save, a merge bug). Treating either as "no
    // credentials" silently downgrades to unauthenticated sending —
    // over plaintext, exactly the COR-34 shape with the guard bypassed.
    let halves = [
        (Some("user"), None),
        (None, Some("secret")),
        (Some("user"), Some("")),
        (Some(""), Some("secret")),
        (Some("   "), Some("secret")),
    ];
    for (username, password) in halves {
        for (port, use_tls) in [(25, false), (587, true), (465, false)] {
            let err =
                build_smtp_transport(&smtp_full("localhost", port, use_tls, username, password))
                    .expect_err("half a credential pair must be refused, not dropped");
            assert!(
                err.contains("credentials"),
                "the refusal must name the credentials; got: {err}"
            );
        }
    }
}

#[test]
fn empty_smtp_credentials_mean_no_credentials() {
    // The control: explicitly cleared fields (the keep-on-blank merge's
    // "clear it" signal) are an unauthenticated relay, not half a pair.
    for (username, password) in [
        (None, None),
        (Some(""), None),
        (None, Some("")),
        (Some(""), Some("")),
    ] {
        assert!(
            build_smtp_transport(&smtp_full("localhost", 25, false, username, password)).is_ok(),
            "empty credentials ({username:?}/{password:?}) must build as unauthenticated"
        );
    }
}

#[test]
fn tls_and_implicit_tls_without_credentials_build() {
    // An IP-allowlisted relay needs no auth even over TLS; the refusal
    // matrix must not turn "no credentials" into an error on its own.
    assert!(build_smtp_transport(&smtp(587, true, None)).is_ok());
    assert!(build_smtp_transport(&smtp(465, false, None)).is_ok());
}

#[test]
fn plaintext_refusal_also_covers_padded_username() {
    // A username with padding is still a credential: COR-34 must fire
    // on it exactly as on the unpadded form.
    let err = build_smtp_transport(&smtp_full(
        "localhost",
        587,
        false,
        Some(" user "),
        Some("secret"),
    ))
    .expect_err("credentialed plaintext SMTP must be refused");
    assert!(err.contains("plaintext"), "got: {err}");
}

// ── Schedule window / cadence / timezone edges ───────────────────────
//
// Deterministic pins via `should_send_scheduled_at` (2026-12-07 is a
// Monday, 2026-12-01 a Tuesday, 2026-12-10 a Thursday in ISO week 50).
// These exist so a mutation to the window comparison, the cadence
// match, the malformed-time default, or the UTC fallback turns a test
// red instead of silently shifting when reports go out.

fn schedule_at(cadence: &str, send_at_time: &str, timezone: &str) -> ReportScheduleConfig {
    ReportScheduleConfig {
        enabled: true,
        cadence: cadence.to_string(),
        send_at_time: send_at_time.to_string(),
        timezone: timezone.to_string(),
        ..ReportScheduleConfig::default()
    }
}

fn utc_at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> chrono::DateTime<Utc> {
    chrono::TimeZone::with_ymd_and_hms(&Utc, y, mo, d, h, mi, s).unwrap()
}

fn sends_at(
    schedule: &ReportScheduleConfig,
    last_sent: Option<&str>,
    now: chrono::DateTime<Utc>,
) -> bool {
    should_send_scheduled_at(
        schedule,
        last_sent.map(str::to_string),
        now,
        test_offset_resolver,
    )
    .unwrap()
}

#[test]
fn send_window_is_two_minutes_either_side_inclusive() {
    let schedule = schedule_at("daily", "08:00", "UTC");
    for (h, mi, expected) in [
        (7, 57, false),
        (7, 58, true),
        (7, 59, true),
        (8, 0, true),
        (8, 1, true),
        (8, 2, true),
        (8, 3, false),
    ] {
        assert_eq!(
            sends_at(&schedule, None, utc_at(2026, 12, 7, h, mi, 0)),
            expected,
            "daily 08:00 evaluated at {h:02}:{mi:02}"
        );
    }
}

#[test]
fn send_window_ignores_seconds_within_the_minute() {
    // The comparison truncates both sides to whole minutes, so the
    // trailing edge stretches to 08:02:59 while 07:57:59 (121 real
    // seconds early) is already outside. Pinned as-is: the scheduler
    // polls every 60s, so either reading still lands a poll inside.
    let schedule = schedule_at("daily", "08:00", "UTC");
    assert!(sends_at(&schedule, None, utc_at(2026, 12, 7, 8, 2, 59)));
    assert!(!sends_at(&schedule, None, utc_at(2026, 12, 7, 7, 57, 59)));
}

#[test]
fn send_window_does_not_wrap_across_midnight() {
    // A 23:59 send evaluated at 00:01 the next day, and a 00:00 send
    // evaluated at 23:59 the day before, are both outside: wrapping
    // would fire tomorrow's report today and fight the period dedup.
    // The cost (a poll gap straddling midnight skips the day) is the
    // documented INFO in the module header.
    let late = schedule_at("daily", "23:59", "UTC");
    assert!(sends_at(&late, None, utc_at(2026, 12, 7, 23, 59, 0)));
    assert!(!sends_at(&late, None, utc_at(2026, 12, 8, 0, 1, 0)));
    let early = schedule_at("daily", "00:00", "UTC");
    assert!(sends_at(&early, None, utc_at(2026, 12, 8, 0, 0, 0)));
    assert!(!sends_at(&early, None, utc_at(2026, 12, 7, 23, 59, 0)));
}

#[test]
fn weekly_sends_on_monday_and_dedups_by_iso_week() {
    let schedule = schedule_at("weekly", "08:00", "UTC");
    let monday = utc_at(2026, 12, 7, 8, 0, 0);
    assert!(
        sends_at(&schedule, None, monday),
        "Monday is the weekly slot"
    );
    assert!(
        !sends_at(&schedule, None, utc_at(2026, 12, 8, 8, 0, 0)),
        "Tuesday is not"
    );
    assert!(
        sends_at(&schedule, Some("2026-12-06T08:00:00Z"), monday),
        "a stamp from the previous ISO week (Sunday) must not block Monday"
    );
    assert!(
        !sends_at(&schedule, Some("2026-12-07T00:30:00Z"), monday),
        "a stamp earlier the same ISO week blocks the resend"
    );
}

#[test]
fn monthly_sends_on_the_first_and_dedups_by_year_month() {
    let schedule = schedule_at("monthly", "08:00", "UTC");
    let first = utc_at(2026, 12, 1, 8, 0, 0);
    assert!(
        sends_at(&schedule, None, first),
        "the 1st is the monthly slot"
    );
    assert!(
        !sends_at(&schedule, None, utc_at(2026, 12, 2, 8, 0, 0)),
        "the 2nd is not"
    );
    assert!(
        sends_at(&schedule, Some("2026-11-30T08:00:00Z"), first),
        "a stamp from the previous month must not block the 1st"
    );
    assert!(
        !sends_at(&schedule, Some("2026-12-01T00:30:00Z"), first),
        "a stamp earlier the same month blocks the resend"
    );
    // Year boundary: 2027-01-01 is a Friday and still the monthly slot.
    assert!(sends_at(
        &schedule,
        Some("2026-12-01T08:00:00Z"),
        utc_at(2027, 1, 1, 8, 0, 0)
    ));
}

#[test]
fn unknown_or_miscased_cadence_is_treated_as_daily() {
    // The cadence match is exact and lowercase; anything else falls
    // through to the daily arm (and the daily dedup period). Pinned so
    // a config typo degrades to daily reports, never to silence — and
    // so "fixing" the match to be case-insensitive is a deliberate,
    // test-visible change.
    for cadence in ["yearly", "DAILY", "Weekly", ""] {
        let schedule = schedule_at(cadence, "08:00", "UTC");
        // Tuesday: a real weekly schedule would not send here.
        assert!(
            sends_at(&schedule, None, utc_at(2026, 12, 8, 8, 0, 0)),
            "cadence {cadence:?} must behave as daily"
        );
        assert!(
            !sends_at(
                &schedule,
                Some("2026-12-08T01:00:00Z"),
                utc_at(2026, 12, 8, 8, 0, 0)
            ),
            "cadence {cadence:?} must dedup by day"
        );
    }
}

#[test]
fn malformed_send_at_time_defaults_to_0800() {
    for bad in ["25:00", "08:60", "banana", "", "8am", "08:00:00"] {
        let schedule = schedule_at("daily", bad, "UTC");
        assert!(
            sends_at(&schedule, None, utc_at(2026, 12, 7, 8, 0, 0)),
            "send_at_time {bad:?} must fall back to 08:00"
        );
        assert!(
            !sends_at(&schedule, None, utc_at(2026, 12, 7, 9, 0, 0)),
            "send_at_time {bad:?} must not send at 09:00"
        );
    }
}

#[test]
fn single_digit_hour_send_at_time_parses() {
    // "9:05" is not the 08:00 default: it must send at 09:05, proving
    // the parser accepted it rather than the fallback firing.
    let schedule = schedule_at("daily", "9:05", "UTC");
    assert!(sends_at(&schedule, None, utc_at(2026, 12, 7, 9, 5, 0)));
    assert!(!sends_at(&schedule, None, utc_at(2026, 12, 7, 8, 0, 0)));
}

#[test]
fn empty_last_sent_stamp_means_unsent() {
    let schedule = schedule_at("daily", "08:00", "UTC");
    let now = utc_at(2026, 12, 7, 8, 0, 0);
    assert!(sends_at(&schedule, Some(""), now));
    assert!(sends_at(&schedule, Some("   "), now));
}

#[test]
fn unrecognised_timezone_falls_back_to_utc() {
    let schedule = schedule_at("daily", "08:00", "Mars/Olympus");
    assert!(
        sends_at(&schedule, None, utc_at(2026, 12, 7, 8, 0, 0)),
        "08:00 UTC is the slot when the zone is unknown"
    );
    assert!(
        !sends_at(&schedule, None, utc_at(2026, 12, 7, 15, 0, 0)),
        "15:00 UTC would be 08:00 in a UTC-7 zone; fallback is UTC, not a guess"
    );
    assert_eq!(
        delivery_period_at(
            &schedule,
            utc_at(2026, 12, 7, 23, 30, 0),
            test_offset_resolver
        ),
        "2026-12-07",
        "the ledger period falls back to the UTC date with the schedule"
    );
}

#[test]
fn resolve_now_in_timezone_reports_the_resolved_offset() {
    use chrono::Offset as _;
    assert_eq!(
        resolve_now_in_timezone("Asia/Jakarta", test_offset_resolver)
            .offset()
            .fix()
            .local_minus_utc(),
        7 * 3600
    );
    assert_eq!(
        resolve_now_in_timezone("America/New_York", test_offset_resolver)
            .offset()
            .fix()
            .local_minus_utc(),
        -5 * 3600
    );
    assert_eq!(
        resolve_now_in_timezone("Nowhere/Special", test_offset_resolver)
            .offset()
            .fix()
            .local_minus_utc(),
        0,
        "an unknown zone resolves to UTC, never to a guessed offset"
    );
}

#[test]
fn delivery_period_for_unknown_cadence_is_the_daily_period() {
    let schedule = schedule_at("fortnightly", "08:00", "Asia/Jakarta");
    assert_eq!(
        delivery_period_at(
            &schedule,
            utc_at(2026, 12, 9, 23, 0, 0),
            test_offset_resolver
        ),
        "2026-12-10"
    );
}

#[test]
fn wall_clock_wrappers_agree_with_the_deterministic_core() {
    // `should_send_scheduled_with_last_sent` and `delivery_period` are
    // the Utc::now() shells the cloud loop calls; pin them against the
    // same instant read either side so a swapped argument cannot hide.
    let now = Utc::now();
    let schedule = schedule_at("daily", &now.format("%H:%M").to_string(), "UTC");
    assert!(
        should_send_scheduled_with_last_sent(&schedule, None, test_offset_resolver).unwrap(),
        "no stamp inside the window must send"
    );
    assert!(
        !should_send_scheduled_with_last_sent(
            &schedule,
            Some(now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            test_offset_resolver,
        )
        .unwrap(),
        "a stamp from this instant must dedup"
    );
    let before = Utc::now().format("%Y-%m-%d").to_string();
    let period = delivery_period(&schedule, test_offset_resolver);
    let after = Utc::now().format("%Y-%m-%d").to_string();
    assert!(
        period == before || period == after,
        "daily UTC period {period} must be today's UTC date"
    );
}

// ── Delivery-ledger / settings error propagation ─────────────────────
//
// Every ledger entry point documents that a store error must surface
// (never read as "undelivered", never swallowed), because each caller
// decision — send, stop sending, log-and-continue — depends on seeing
// it. A store that fails every operation proves none of them converts
// the error into a plausible-looking success value.

struct FailingSettings;

impl SettingsStore for FailingSettings {
    type Error = ExportError;

    fn get_setting(&self, _key: &str) -> Result<Option<String>, ExportError> {
        Err(ExportError::Internal("settings read exploded".into()))
    }

    fn set_setting(&self, _key: &str, _value: &str) -> Result<(), ExportError> {
        Err(ExportError::Internal("settings write exploded".into()))
    }

    fn delete_settings_with_prefix_except(
        &self,
        _prefix: &str,
        _keep_prefix: &str,
    ) -> Result<usize, ExportError> {
        Err(ExportError::Internal("settings delete exploded".into()))
    }
}

#[test]
fn ledger_lookup_error_is_not_read_as_undelivered() {
    let err = recipient_delivered(&FailingSettings, "2026-12-25", "owner@example.com")
        .expect_err("a failed lookup must surface, not read as undelivered");
    assert!(
        err.to_string().contains("settings read exploded"),
        "got: {err}"
    );
}

#[test]
fn ledger_record_error_surfaces_to_the_sender() {
    let err = record_recipient_delivered(&FailingSettings, "2026-12-25", "owner@example.com")
        .expect_err("a failed ledger write must surface so sending stops");
    assert!(
        err.to_string().contains("settings write exploded"),
        "got: {err}"
    );
}

#[test]
fn ledger_prune_error_surfaces_to_the_caller() {
    let err = prune_stale_deliveries(&FailingSettings, "2026-12-25")
        .expect_err("a failed prune must surface for log-and-continue");
    assert!(
        err.to_string().contains("settings delete exploded"),
        "got: {err}"
    );
}

#[test]
fn sent_timestamp_record_error_surfaces() {
    let err = record_sent_timestamp(&FailingSettings)
        .expect_err("a failed sent-timestamp write must surface");
    assert!(
        err.to_string().contains("settings write exploded"),
        "got: {err}"
    );
}

#[test]
fn schedule_check_propagates_the_settings_read_error() {
    let schedule = schedule_at("daily", "08:00", "UTC");
    let err = should_send_scheduled(&FailingSettings, &schedule, test_offset_resolver)
        .expect_err("a failed last-sent read must not read as unsent");
    assert!(
        err.to_string().contains("settings read exploded"),
        "got: {err}"
    );
}

#[test]
fn prune_leaves_unrelated_settings_and_current_period_alone() {
    let store = FakeSettings::default();
    store.set_setting("store.name", "Corner Shop").unwrap();
    store
        .set_setting(LAST_SENT_KEY, "2026-12-25T08:00:00Z")
        .unwrap();
    record_recipient_delivered(&store, "2026-12-24", "owner@example.com").unwrap();
    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();

    assert_eq!(prune_stale_deliveries(&store, "2026-12-25").unwrap(), 1);
    assert_eq!(
        store.get_setting("store.name").unwrap().as_deref(),
        Some("Corner Shop"),
        "prune must only touch ledger rows"
    );
    assert!(store.get_setting(LAST_SENT_KEY).unwrap().is_some());
    assert!(recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap());
    // A second prune is a no-op, not an error.
    assert_eq!(prune_stale_deliveries(&store, "2026-12-25").unwrap(), 0);
}

#[test]
fn prune_period_prefix_cannot_keep_a_longer_period_by_accident() {
    // The keep-prefix ends in ':', so pruning for "2026-12-2" must not
    // keep "2026-12-25" rows (and "2026-W5" must not keep "2026-W50").
    // Without the colon, a truncated period would pin stale rows forever.
    let store = FakeSettings::default();
    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();
    record_recipient_delivered(&store, "2026-W50", "owner@example.com").unwrap();

    assert_eq!(prune_stale_deliveries(&store, "2026-12-2").unwrap(), 2);
    assert_eq!(store.keys(), [] as [std::string::String; 0]);
}

#[test]
fn delivery_key_shape_is_prefix_period_and_sha256_hex() {
    let key = delivery_key("2026-12-25", "owner@example.com");
    let suffix = key
        .strip_prefix("report_delivery:2026-12-25:")
        .expect("key carries prefix and period in clear for pruning");
    assert_eq!(suffix.len(), 64, "SHA-256 hex digest: {key}");
    assert!(
        suffix
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    // Normalisation is part of the key contract (the cloud loop builds
    // byte-identical rows through this function).
    assert_eq!(key, delivery_key("2026-12-25", "  Owner@Example.COM\t"));
    assert_ne!(key, delivery_key("2026-12-26", "owner@example.com"));
    assert_ne!(key, delivery_key("2026-12-25", "manager@example.com"));
    // Even an empty recipient hashes to the same shape, never a bare key.
    assert_eq!(
        delivery_key("2026-12-25", "").len(),
        "report_delivery:2026-12-25:".len() + 64
    );
}

#[test]
fn recorded_timestamps_are_parseable_rfc3339() {
    // The dedup parser reads these back with parse_from_rfc3339; a
    // format drift here would read as "unparseable stamp" and resend.
    let store = FakeSettings::default();
    record_sent_timestamp(&store).unwrap();
    record_recipient_delivered(&store, "2026-12-25", "owner@example.com").unwrap();
    for key in store.keys() {
        let value = store.get_setting(&key).unwrap().unwrap();
        assert!(
            chrono::DateTime::parse_from_rfc3339(&value).is_ok(),
            "{key} value {value:?} must round-trip through the dedup parser"
        );
    }
}

// ── Report-type filtering + load/render/generate pipeline ────────────
//
// `filter_analytics_bundle` is the only thing standing between the
// checkbox list and the email body: a section it fails to clear is
// mailed to every recipient, and a section it clears wrongly is a
// silently missing report. The pipeline tests pin the lookback window
// arithmetic, the error wrapping, and that filtering actually reaches
// the rendered subject/body.

fn full_bundle() -> AnalyticsBundle {
    use crate::ExportMetadata;
    use crate::rows::*;
    AnalyticsBundle {
        metadata: ExportMetadata {
            exported_at: String::default(),
            tenant_id: String::default(),
            store_name: "Corner Shop".into(),
            version: String::default(),
        },
        daily_revenue: vec![DailyRevenueRow {
            date: "2026-01-01".into(),
            total_minor: 1000,
            currency: "USD".into(),
            sale_count: 1,
            cogs_minor: 0,
            gross_profit_minor: 1000,
            gross_margin_percent: 100.0,
            refund_minor: 0,
            net_revenue_minor: 1000,
        }],
        weekly_revenue: vec![WeeklyRevenueRow {
            week_start: "2026-01-01".into(),
            total_minor: 1000,
            currency: "USD".into(),
            sale_count: 1,
            cogs_minor: 0,
            gross_profit_minor: 1000,
            gross_margin_percent: 100.0,
            refund_minor: 0,
            net_revenue_minor: 1000,
        }],
        monthly_revenue: vec![MonthlyRevenueRow {
            month: "2026-01".into(),
            total_minor: 1000,
            currency: "USD".into(),
            sale_count: 1,
            cogs_minor: 0,
            gross_profit_minor: 1000,
            gross_margin_percent: 100.0,
            refund_minor: 0,
            net_revenue_minor: 1000,
        }],
        top_products: vec![TopProductRow {
            currency: "USD".into(),
            product_id: "p1".into(),
            sku: "SKU-1".into(),
            name: "Widget".into(),
            total_qty: 2,
            total_minor: 1000,
            cogs_minor: 0,
            gross_profit_minor: 1000,
            gross_margin_percent: 100.0,
        }],
        hourly_heatmap: vec![HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 9,
            total_minor: 1000,
            sale_count: 1,
        }],
        category_breakdown: vec![CategoryBreakdownRow {
            currency: "USD".into(),
            category_id: Some("c1".into()),
            category_name: "Gadgets".into(),
            total_minor: 1000,
            sale_count: 1,
            percentage: 100.0,
        }],
        low_stock_alerts: vec![LowStockAlert {
            product_id: "p1".into(),
            sku: "SKU-1".into(),
            name: "Widget".into(),
            current_qty: 1,
            threshold: 5,
            currency: "USD".into(),
            price_minor: 500,
            cost_minor: 250,
        }],
        active_stock_alerts: vec![StockAlertEvent {
            id: "a1".into(),
            threshold_id: "t1".into(),
            product_id: "p1".into(),
            location_id: "loc1".into(),
            current_qty: 1,
            threshold: 5,
            status: "active".into(),
            triggered_at: "2026-01-01T00:00:00Z".into(),
            acknowledged_at: None,
            resolved_at: None,
            acknowledged_by: None,
            product_sku: "SKU-1".into(),
            product_name: "Widget".into(),
        }],
        category_popularity: vec![CategoryPopularityRow {
            category_id: "c1".into(),
            category_name: Some("Gadgets".into()),
            product_count: 1,
            mean_score: 1.0,
            catalog_ratio: 1.0,
            top_products: vec![],
        }],
        category_forecast: vec![CategoryForecastRow {
            category_id: "c1".into(),
            category_name: Some("Gadgets".into()),
            forecast_units: 3,
            trend_per_period: 0.5,
            recent_avg_units: 2.0,
        }],
    }
}

/// (daily, weekly, monthly, top, hourly, category, low, active,
/// popularity, forecast) lengths — every bundle section, so a filter
/// that forgets one cannot hide behind an unmeasured field.
fn section_lens(bundle: &AnalyticsBundle) -> [usize; 10] {
    [
        bundle.daily_revenue.len(),
        bundle.weekly_revenue.len(),
        bundle.monthly_revenue.len(),
        bundle.top_products.len(),
        bundle.hourly_heatmap.len(),
        bundle.category_breakdown.len(),
        bundle.low_stock_alerts.len(),
        bundle.active_stock_alerts.len(),
        bundle.category_popularity.len(),
        bundle.category_forecast.len(),
    ]
}

#[test]
fn filter_keeps_exactly_the_checked_section() {
    // low_stock_alerts is the one checkbox governing two sections.
    // Popularity/forecast have no email checkbox and the builder does
    // not render them yet, but they are bundle sections like the rest:
    // unselected, they must be cleared, or a future renderer (or any
    // other consumer of the filtered bundle) would leak unselected
    // data. Naming them keeps them, matching the cloud selection
    // vocabulary, which clears all ten sections.
    let cases: [(&str, [usize; 10]); 9] = [
        ("daily_revenue", [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        ("weekly_revenue", [0, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
        ("monthly_revenue", [0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
        ("top_products", [0, 0, 0, 1, 0, 0, 0, 0, 0, 0]),
        ("hourly_heatmap", [0, 0, 0, 0, 1, 0, 0, 0, 0, 0]),
        ("category_breakdown", [0, 0, 0, 0, 0, 1, 0, 0, 0, 0]),
        ("low_stock_alerts", [0, 0, 0, 0, 0, 0, 1, 1, 0, 0]),
        ("category_popularity", [0, 0, 0, 0, 0, 0, 0, 0, 1, 0]),
        ("category_forecast", [0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
    ];
    for (checked, expected) in cases {
        let mut bundle = full_bundle();
        filter_analytics_bundle(&mut bundle, &[checked.to_string()]);
        assert_eq!(section_lens(&bundle), expected, "only {checked} checked");
    }
}

#[test]
fn filter_with_no_types_checked_clears_every_email_section() {
    let mut bundle = full_bundle();
    filter_analytics_bundle(&mut bundle, &[]);
    assert_eq!(section_lens(&bundle), [0; 10]);
}

#[test]
fn filter_with_every_type_checked_keeps_everything() {
    let mut bundle = full_bundle();
    let all: Vec<String> = [
        "daily_revenue",
        "weekly_revenue",
        "monthly_revenue",
        "top_products",
        "hourly_heatmap",
        "category_breakdown",
        "low_stock_alerts",
        "category_popularity",
        "category_forecast",
        // Duplicates from a double-save are harmless.
        "daily_revenue",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    filter_analytics_bundle(&mut bundle, &all);
    assert_eq!(section_lens(&bundle), [1; 10]);
}

#[test]
fn filter_unknown_or_miscased_types_match_nothing() {
    // Matching is exact: a typo'd, miscased, or padded report type
    // keeps no section rather than guessing. "active_stock_alerts"
    // has no checkbox of its own — it rides on low_stock_alerts — so
    // naming it alone clears both stock sections.
    for types in [
        vec!["revenue".to_string()],
        vec!["Daily_Revenue".to_string()],
        vec![" daily_revenue ".to_string()],
        vec!["active_stock_alerts".to_string()],
        vec!["".to_string()],
    ] {
        let mut bundle = full_bundle();
        filter_analytics_bundle(&mut bundle, &types);
        assert_eq!(section_lens(&bundle), [0; 10], "types {types:?}");
    }
    // An unknown entry alongside a real one does not poison the real one.
    let mut bundle = full_bundle();
    filter_analytics_bundle(
        &mut bundle,
        &["nonsense".to_string(), "top_products".to_string()],
    );
    assert_eq!(section_lens(&bundle), [0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
}

// ── Load / render / generate ─────────────────────────────────────────

struct RecordingSource {
    fail: bool,
    seen: std::cell::RefCell<Option<(ExportConfig, String, String)>>,
}

impl RecordingSource {
    fn ok() -> Self {
        Self {
            fail: false,
            seen: std::cell::RefCell::new(None),
        }
    }
    fn failing() -> Self {
        Self {
            fail: true,
            seen: std::cell::RefCell::new(None),
        }
    }
}

impl AnalyticsBundleSource for RecordingSource {
    type Error = ExportError;

    fn export_analytics_bundle(
        &self,
        config: ExportConfig,
        tenant_id: &str,
        store_name: &str,
    ) -> Result<AnalyticsBundle, ExportError> {
        *self.seen.borrow_mut() = Some((config, tenant_id.to_string(), store_name.to_string()));
        if self.fail {
            Err(ExportError::Internal("aggregate query exploded".into()))
        } else {
            Ok(full_bundle())
        }
    }
}

fn pipeline_schedule(report_types: &[&str], lookback_days: u32) -> ReportScheduleConfig {
    ReportScheduleConfig {
        report_types: report_types.iter().map(|s| s.to_string()).collect(),
        lookback_days,
        ..ReportScheduleConfig::default()
    }
}

#[test]
fn load_analytics_bundle_requests_the_lookback_window_unfiltered() {
    let source = RecordingSource::ok();
    let schedule = pipeline_schedule(&["daily_revenue"], 7);
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let week_ago = (Utc::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();

    let bundle = load_analytics_bundle(&source, &schedule, "Corner Shop").unwrap();
    // Filtering is the render phase's job: load returns every section.
    assert_eq!(section_lens(&bundle), [1; 10]);

    let (config, tenant, store_name) = source.seen.borrow().clone().unwrap();
    assert_eq!(config.end_date, today);
    assert_eq!(config.start_date, week_ago);
    assert_eq!(config.top_product_limit, 25, "ExportConfig default");
    assert_eq!(config.low_stock_threshold, 10, "ExportConfig default");
    assert_eq!(tenant, "", "single-tenant desktop path");
    assert_eq!(store_name, "Corner Shop");
}

#[test]
fn load_analytics_bundle_zero_and_overflow_lookback_mean_today() {
    for lookback in [0, u32::MAX] {
        let source = RecordingSource::ok();
        let schedule = pipeline_schedule(&["daily_revenue"], lookback);
        let today = Utc::now().format("%Y-%m-%d").to_string();
        load_analytics_bundle(&source, &schedule, "Corner Shop").unwrap();
        let (config, ..) = source.seen.borrow().clone().unwrap();
        assert_eq!(config.end_date, today, "lookback {lookback}");
        assert_eq!(
            config.start_date, today,
            "lookback {lookback}: zero is today-only, overflow falls back to today"
        );
    }
}

#[test]
fn load_analytics_bundle_wraps_the_source_error() {
    let source = RecordingSource::failing();
    let schedule = pipeline_schedule(&["daily_revenue"], 7);
    let err = load_analytics_bundle(&source, &schedule, "Corner Shop")
        .expect_err("a failed aggregate must surface, not render an empty report");
    let message = err.to_string();
    assert!(
        message.contains("Failed to export analytics")
            && message.contains("aggregate query exploded"),
        "the wrap must name the phase and keep the cause; got: {message}"
    );
}

#[test]
fn render_report_email_filters_sections_and_labels_the_window() {
    let schedule = pipeline_schedule(&["daily_revenue"], 7);
    let email = render_report_email(full_bundle(), &schedule, "Corner Shop");
    assert!(
        email.subject.contains("Corner Shop") && email.subject.contains(" to "),
        "subject carries store and window: {}",
        email.subject
    );
    assert!(email.html_body.contains("Daily Revenue"));
    assert!(email.text_body.contains("DAILY REVENUE"));
    assert!(
        !email.html_body.contains("Weekly Revenue"),
        "an unchecked section must not reach the body"
    );
    assert!(!email.text_body.contains("WEEKLY"));
}

#[test]
fn render_report_email_overflow_lookback_still_renders() {
    let schedule = pipeline_schedule(&["daily_revenue"], u32::MAX);
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let email = render_report_email(full_bundle(), &schedule, "Corner Shop");
    assert!(
        email.subject.contains(&format!("{today} to {today}")),
        "overflow lookback labels today-to-today: {}",
        email.subject
    );
}

#[test]
fn generate_filtered_report_email_is_load_then_render() {
    let source = RecordingSource::ok();
    let schedule = pipeline_schedule(&["top_products"], 3);
    let email = generate_filtered_report_email(&source, &schedule, "Corner Shop").unwrap();
    assert!(email.subject.contains("Corner Shop"));
    assert!(
        !email.html_body.contains("Daily Revenue"),
        "the schedule's report_types must filter the generated email"
    );
    let (config, ..) = source.seen.borrow().clone().unwrap();
    assert_eq!(
        config.start_date,
        (Utc::now() - chrono::Duration::days(3))
            .format("%Y-%m-%d")
            .to_string()
    );
}

#[test]
fn generate_filtered_report_email_propagates_the_load_error() {
    let source = RecordingSource::failing();
    let schedule = pipeline_schedule(&["daily_revenue"], 7);
    let err = generate_filtered_report_email(&source, &schedule, "Corner Shop")
        .expect_err("generate must not render past a failed load");
    assert!(
        err.to_string().contains("Failed to export analytics"),
        "got: {err}"
    );
}

#[test]
fn smtp_host_with_control_characters_is_refused() {
    // A NUL/ESC/DEL inside the host cannot resolve, and the host is
    // echoed into error strings and logs downstream — a control byte
    // there is log injection as well as a broken config. lettre's
    // relay builder accepts all of these, so the refusal is ours.
    for host in ["exam\u{0}ple.com", "exam\u{1b}ple.com", "exam\u{7f}ple.com"] {
        for (port, use_tls) in [(25, false), (587, true)] {
            let err = build_smtp_transport(&smtp_full(host, port, use_tls, None, None))
                .expect_err("a host containing control characters must be refused");
            assert!(err.contains("host"), "got: {err}");
        }
    }
}

#[test]
fn blank_smtp_password_is_no_credential_like_blank_username() {
    // Twin parity with the configured-boolean and the merge: a
    // whitespace-only password is no credential (the username already
    // reads that way), so a blank pair is the unauthenticated relay —
    // not a half pair — and a real username with a blank password is
    // the same half pair an empty password already is. Before this,
    // (blank, blank) refused as half-configured and (user, blank)
    // built a transport that would present the blanks on the wire
    // while `smtp_password_configured` reported false.
    for (username, password) in [(Some("   "), Some("   ")), (Some("\t"), Some(" \n"))] {
        assert!(
            build_smtp_transport(&smtp_full("localhost", 25, false, username, password)).is_ok(),
            "blank credentials ({username:?}/{password:?}) must build as unauthenticated"
        );
    }
    let err = build_smtp_transport(&smtp_full(
        "localhost",
        587,
        true,
        Some("user"),
        Some("   "),
    ))
    .expect_err("a real username with a blank password is half a pair");
    assert!(err.contains("credentials"), "got: {err}");

    // Counter-pin: padding around a real password is part of the
    // secret, so credentialed plaintext still refuses (COR-34).
    let err = build_smtp_transport(&smtp_full(
        "localhost",
        587,
        false,
        Some("user"),
        Some(" secret "),
    ))
    .expect_err("a padded real password is still a credential");
    assert!(err.contains("plaintext"), "got: {err}");
}

/// The TLS-mode table behind `build_smtp_transport`: 465 is implicit
/// TLS, `use_tls` elsewhere is required STARTTLS (587 submission),
/// and neither is the plaintext local relay. Building the STARTTLS
/// case with lettre `relay()` wraps it in implicit TLS instead, so
/// a submission server never completes the handshake and no mail
/// leaves — a failure `is_ok()` on the builder cannot see.
#[test]
fn smtp_tls_mode_table() {
    assert_eq!(smtp_tls_mode(465, false), SmtpTlsMode::Implicit);
    assert_eq!(smtp_tls_mode(465, true), SmtpTlsMode::Implicit);
    assert_eq!(smtp_tls_mode(587, true), SmtpTlsMode::StartTls);
    assert_eq!(smtp_tls_mode(25, true), SmtpTlsMode::StartTls);
    assert_eq!(smtp_tls_mode(587, false), SmtpTlsMode::Plaintext);
    assert_eq!(smtp_tls_mode(25, false), SmtpTlsMode::Plaintext);
}
