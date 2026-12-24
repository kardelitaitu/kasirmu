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
