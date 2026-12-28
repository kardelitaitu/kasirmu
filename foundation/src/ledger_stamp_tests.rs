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
