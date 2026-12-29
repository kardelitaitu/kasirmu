//! Tests for business-date resolution in a location's IANA zone.

use super::*;
use chrono::TimeZone;
use chrono::Utc;

#[test]
fn utc_instant_stays_on_the_same_day_for_utc_zone() {
    // 2026-03-15T23:30:00Z is still the 15th in UTC.
    let instant = Utc.with_ymd_and_hms(2026, 3, 15, 23, 30, 0).unwrap();
    assert_eq!(business_date_in_zone(instant, "UTC"), "2026-03-15");
}

#[test]
fn jayapura_pushes_a_late_utc_instant_to_the_next_local_day() {
    // Asia/Jayapura is UTC+9. 2026-03-15T23:30:00Z is 2026-03-16T08:30 in Jayapura.
    let instant = Utc.with_ymd_and_hms(2026, 3, 15, 23, 30, 0).unwrap();
    assert_eq!(
        business_date_in_zone(instant, "Asia/Jayapura"),
        "2026-03-16"
    );
}

#[test]
fn jakarta_midday_utc_stays_on_the_same_local_day() {
    // Asia/Jakarta is UTC+7. 2026-03-15T10:00:00Z is 2026-03-15T17:00 in Jakarta.
    let instant = Utc.with_ymd_and_hms(2026, 3, 15, 10, 0, 0).unwrap();
    assert_eq!(business_date_in_zone(instant, "Asia/Jakarta"), "2026-03-15");
}

#[test]
fn unknown_zone_falls_back_to_utc_not_a_wrong_day() {
    let instant = Utc.with_ymd_and_hms(2026, 3, 15, 23, 30, 0).unwrap();
    assert_eq!(business_date_in_zone(instant, "Not/A-Zone"), "2026-03-15");
}

#[test]
fn the_resolver_accepts_every_spelling_either_engine_writes() {
    // REPORT-SCHEDULE-ZONE-FALLBACK-01: the scheduler used to resolve a zone
    // string with its own table while report queries used this one, so
    // `Asia/Bangkok` meant +07:00 to the query and +00:00 to the scheduler.
    // Accepting the spellings here is what makes one saved value mean one offset.
    let plus_seven = 7 * 3600;
    for spelling in ["asia/bangkok", "Asia/Bangkok", "+07:00", "UTC+7", "GMT+7"] {
        assert_eq!(
            resolve_offset(spelling).map(|o| o.local_minus_utc()),
            Some(plus_seven),
            "{spelling} must resolve to +07:00"
        );
    }
    assert_eq!(
        resolve_offset("-03:30").map(|o| o.local_minus_utc()),
        Some(-(3 * 3600 + 30 * 60))
    );
    assert_eq!(resolve_offset("UTC").map(|o| o.local_minus_utc()), Some(0));
    assert_eq!(resolve_offset("").map(|o| o.local_minus_utc()), Some(0));
}

#[test]
fn an_unrecognised_zone_is_none_rather_than_a_silent_utc() {
    // The caller has to know the difference: `Some(0)` is a real UTC store,
    // `None` is a value nobody can resolve and the reason the scheduler warns.
    assert!(resolve_offset("Mars/Olympus_Mons").is_none());
    assert!(resolve_offset("+25:00").is_none());
    assert!(resolve_offset("utc+thirty").is_none());
    // A non-digit in the HH:MM shape is unresolvable, never a guessed
    // offset: "+0a:00" must not read as +00:00 or +07:00 by accident.
    assert!(resolve_offset("+0a:00").is_none());
    assert!(resolve_offset("+07:0a").is_none());
    // The report parser refuses the same shapes plus out-of-range fields.
    assert!(parse_utc_offset("+0a:00").is_none());
    assert!(parse_utc_offset("+07:0a").is_none());
    assert!(parse_utc_offset("+24:00").is_none());
    assert!(parse_utc_offset("+07:60").is_none());
}

#[test]
fn every_known_zone_resolves_through_the_shared_table() {
    // The union table is the contract: a name `is_known_zone` accepts must
    // resolve, and it must resolve to the same offset the report parser gets
    // from it.
    for zone in KNOWN_ZONES {
        let offset = resolve_offset(zone)
            .unwrap_or_else(|| panic!("{zone} is listed as known but does not resolve"));
        assert_eq!(offset, offset_for_zone(zone), "{zone} resolves differently");
    }
}

#[test]
fn an_absurd_or_double_signed_utc_offset_is_none_not_a_panic_or_a_flip() {
    // A corrupt stored spelling must read as unresolvable (the caller warns
    // and falls back), never panic on `n * 3600` overflow in debug builds,
    // wrap to a plausible offset in release, or flip sign: `UTC+-7` used to
    // parse the `-7` after the prefix and silently mean -07:00, and
    // `UTC--7` meant +07:00 — the opposite day boundary from the one written.
    for spelling in [
        "UTC+1000000",
        // 268435463 * 3600 wraps i32 to exactly +07:00 when overflow wraps.
        "UTC+268435463",
        "UTC-1000000",
        "GMT+999999999",
        "UTC+-7",
        "UTC--7",
        "GMT-+3",
        "UTC+24",
        "UTC-24",
    ] {
        assert!(
            resolve_offset(spelling).is_none(),
            "{spelling} must be unresolvable, not a guessed offset"
        );
    }
    // The largest real-world spellings still resolve.
    assert_eq!(
        resolve_offset("UTC+14").map(|o| o.local_minus_utc()),
        Some(14 * 3600)
    );
    assert_eq!(
        resolve_offset("UTC-12").map(|o| o.local_minus_utc()),
        Some(-12 * 3600)
    );
}

#[test]
fn saturating_add_days_saturates_at_chrono_bounds_instead_of_panicking() {
    let ordinary = Utc.with_ymd_and_hms(2026, 12, 29, 0, 0, 0).unwrap();
    assert_eq!(
        saturating_add_days(ordinary, 14),
        Utc.with_ymd_and_hms(2027, 1, 12, 0, 0, 0).unwrap(),
        "ordinary arithmetic is unchanged"
    );
    assert_eq!(
        saturating_add_days(DateTime::<Utc>::MAX_UTC - chrono::Duration::days(30), 60),
        DateTime::<Utc>::MAX_UTC,
        "a deadline past the maximum saturates on it, never panics or wraps"
    );
    assert_eq!(
        saturating_add_days(DateTime::<Utc>::MIN_UTC + chrono::Duration::days(30), -60),
        DateTime::<Utc>::MIN_UTC,
        "negative overflow saturates at the minimum symmetrically"
    );
}
