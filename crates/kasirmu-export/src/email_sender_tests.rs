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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
            exported_at: String::new(),
            tenant_id: String::new(),
            store_name: String::new(),
            version: String::new(),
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
        ..Default::default()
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
