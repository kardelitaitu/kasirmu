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

/// REPORT-SCHEDULE-ZONE-FALLBACK-01 (OPEN, do not "fix" by deleting):
/// `resolve_time_in_timezone` carries its own hard-coded zone table. Any IANA
/// name outside it — `Asia/Bangkok`, `Asia/Kolkata`, `Pacific/Auckland` — is
/// warned about and resolved as UTC, so a +07 merchant ticking at 00:00 local
/// computes the PREVIOUS UTC month and claims a slot that already shipped.
/// The schedule door (`EmailReportSettings`) is a free-text field, so this is
/// reachable. The explicit offset spellings (`+07:00`, `UTC+7`) resolve
/// correctly and are the documented workaround.
#[test]
fn an_unlisted_iana_zone_resolves_as_utc_while_the_store_is_ahead_of_it() {
    let unlisted = resolve_now_in_timezone("Asia/Bangkok");
    assert_eq!(
        unlisted.offset().local_minus_utc(),
        0,
        "the resolver is expected to fall back to UTC for an unlisted zone today"
    );
    let listed = resolve_now_in_timezone("Asia/Jakarta");
    assert_eq!(
        listed.offset().local_minus_utc(),
        7 * 3600,
        "a listed zone keeps its real offset, which is what makes the gap a defect"
    );

    // The month a merchant at +07 sees at their own midnight, against the UTC
    // instant the fallback turns that same moment into.
    let bangkok_midnight = Utc
        .with_ymd_and_hms(2025, 12, 31, 17, 0, 0)
        .unwrap()
        .with_timezone(unlisted.offset());
    assert_eq!(
        period_for_schedule(&schedule("monthly", "Asia/Bangkok"), bangkok_midnight),
        "2025-12",
        "the fallback names December for a merchant opening January"
    );
}

/// REPORT-SCHEDULE-ZONE-FALLBACK-01, second spelling: the report QUERY parser
/// accepts an ISO fixed offset (`crates/kasirmu-core/src/db/reports/datetime.rs`
/// `parse_utc_offset` -> `+07:00`), but the SCHEDULER resolver does not — it only
/// understands `UTC+7`/`GMT-3` style hour suffixes. So one and the same saved
/// value can bucket a report at +07 and schedule it at +00, and the failure is a
/// warn line rather than a refusal.
#[test]
fn an_iso_offset_spelling_is_accepted_by_the_report_parser_and_ignored_by_the_scheduler() {
    let iso = resolve_now_in_timezone("+07:00");
    assert_eq!(
        iso.offset().local_minus_utc(),
        0,
        "the scheduler falls back to UTC for the ISO spelling the query parser accepts"
    );
    let utc_plus = resolve_now_in_timezone("UTC+7");
    assert_eq!(
        utc_plus.offset().local_minus_utc(),
        7 * 3600,
        "the spelling the scheduler does understand"
    );
    let january_first = Utc
        .with_ymd_and_hms(2025, 12, 31, 17, 0, 0)
        .unwrap()
        .with_timezone(utc_plus.offset());
    assert_eq!(
        period_for_schedule(&schedule("monthly", "UTC+7"), january_first),
        "2026-01"
    );
}
