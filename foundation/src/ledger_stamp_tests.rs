use super::*;

fn instant(raw: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .unwrap()
        .with_timezone(&chrono::Utc)
}

#[test]
fn parse_ledger_stamp_reads_every_spelling_by_instant() {
    // Offset spelling: 10:00+07:00 is 03:00Z, not "later than 05:00Z".
    assert_eq!(
        parse_ledger_stamp("2026-12-28T10:00:00+07:00"),
        Some(instant("2026-12-28T03:00:00Z"))
    );
    assert_eq!(
        parse_ledger_stamp("2026-12-28T05:00:00.000Z"),
        Some(instant("2026-12-28T05:00:00Z"))
    );
    // SQLite space spelling and bare date are UTC.
    assert_eq!(
        parse_ledger_stamp("2026-12-28 23:00:00"),
        Some(instant("2026-12-28T23:00:00Z"))
    );
    assert_eq!(
        parse_ledger_stamp("2026-12-28"),
        Some(instant("2026-12-28T00:00:00Z"))
    );
    assert_eq!(parse_ledger_stamp("zzzz-not-a-timestamp"), None);
    assert_eq!(parse_ledger_stamp(""), None);
}

#[test]
fn ledger_window_threshold_is_three_field_days_back() {
    assert_eq!(
        ledger_window_threshold("2026-12-28T10:00:00+07:00").as_deref(),
        Some("2026-12-25")
    );
    assert_eq!(
        ledger_window_threshold("2026-12-28 23:00:00").as_deref(),
        Some("2026-12-25")
    );
    assert_eq!(ledger_window_threshold("zzzz-not-a-timestamp"), None);
}

#[test]
fn choose_ledger_max_picks_the_latest_instant() {
    let offset = (
        Some(instant("2026-12-28T03:00:00Z")),
        "2026-12-28T10:00:00+07:00".to_string(),
    );
    let zulu = (
        Some(instant("2026-12-28T05:00:00Z")),
        "2026-12-28T05:00:00.000Z".to_string(),
    );
    assert_eq!(
        choose_ledger_max(Some(offset), Some(zulu)).as_deref(),
        Some("2026-12-28T05:00:00.000Z")
    );
    assert_eq!(choose_ledger_max(None, None), None);
}

#[test]
fn choose_ledger_max_keeps_the_string_outcome_for_garbage() {
    let parseable = (
        Some(instant("2026-12-28T05:00:00Z")),
        "2026-12-28T05:00:00.000Z".to_string(),
    );
    // Garbage that was the string maximum surfaces raw: fail closed.
    let high_garbage = (None, "zzzz-not-a-timestamp".to_string());
    assert_eq!(
        choose_ledger_max(Some(parseable.clone()), Some(high_garbage)).as_deref(),
        Some("zzzz-not-a-timestamp")
    );
    // Garbage below the parseable spelling never raised the floor.
    let low_garbage = (None, "0000-junk".to_string());
    assert_eq!(
        choose_ledger_max(Some(low_garbage), Some(parseable)).as_deref(),
        Some("2026-12-28T05:00:00.000Z")
    );
    // Garbage alone surfaces raw rather than reading as empty.
    assert_eq!(
        choose_ledger_max(Some((None, "zzzz".to_string())), None).as_deref(),
        Some("zzzz")
    );
}

#[test]
fn parse_ledger_stamp_refuses_single_digit_field_dates() {
    // A single-digit month sorts after later canonical stamps
    // ("2026-9-..." above "2026-12-...") yet yields no window
    // threshold, so as a string maximum it understated the
    // anti-rollback floor by months. It is garbage now: refused
    // here, surfaced raw by the caller, fail closed.
    assert_eq!(parse_ledger_stamp("2026-9-05 03:04:05"), None);
    assert_eq!(parse_ledger_stamp("2026-09-5 03:04:05"), None);
    assert_eq!(parse_ledger_stamp("2026-9-5"), None);
    assert_eq!(parse_ledger_stamp("0-1-1"), None);
    // Canonical width in every spelling still parses.
    assert!(parse_ledger_stamp("2026-09-05 03:04:05").is_some());
    assert!(parse_ledger_stamp("2026-09-05").is_some());
}

#[test]
fn choose_ledger_max_never_truncates_the_winning_instant() {
    // Millisecond rendering truncated sub-millisecond instants,
    // understating the floor it exists to raise.
    let micro = instant("2026-12-28T05:00:00.123456Z");
    assert_eq!(
        choose_ledger_max(Some((Some(micro), "x".to_string())), None).as_deref(),
        Some("2026-12-28T05:00:00.123456Z")
    );
    // Millisecond-aligned instants keep the canonical shape.
    let milli = instant("2026-12-28T05:00:00.123Z");
    assert_eq!(
        choose_ledger_max(Some((Some(milli), "x".to_string())), None).as_deref(),
        Some("2026-12-28T05:00:00.123Z")
    );
}
