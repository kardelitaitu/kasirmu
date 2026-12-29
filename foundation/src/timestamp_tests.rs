use super::*;

fn now() -> DateTime<Utc> {
    parse_stamp("2026-06-01T12:00:00Z").unwrap()
}

#[test]
fn normalize_canonicalizes_offset_and_precision() {
    assert_eq!(
        normalize_stamp("2026-01-02T07:00:00+07:00").as_deref(),
        Some("2026-01-02T00:00:00.000Z")
    );
    assert_eq!(
        normalize_stamp("2026-01-02T00:00:00Z").as_deref(),
        Some("2026-01-02T00:00:00.000Z")
    );
    assert_eq!(
        normalize_stamp("2026-01-02T00:00:00.123456Z").as_deref(),
        Some("2026-01-02T00:00:00.123Z")
    );
}

#[test]
fn normalize_refuses_garbage_naive_and_padded() {
    for bad in [
        "not-a-stamp",
        "",
        "2026-01-02 00:00:00",
        " 2026-01-02T00:00:00Z",
        "2026-01-02T00:00:00Z ",
        "9999-99-99T99:99:99Z",
    ] {
        assert_eq!(normalize_stamp(bad), None, "{bad:?} must not parse");
    }
}

#[test]
fn bounded_refuses_floor_and_ceiling_violations() {
    assert_eq!(
        bounded_stamp_at("1999-12-31T23:59:59Z", now(), MAX_FUTURE_SKEW_SECS),
        Err(StampFault::BeforeFloor)
    );
    assert_eq!(
        bounded_stamp_at("9999-01-01T00:00:00Z", now(), MAX_FUTURE_SKEW_SECS),
        Err(StampFault::AfterCeiling)
    );
    assert_eq!(
        bounded_stamp_at("zzzz", now(), MAX_FUTURE_SKEW_SECS),
        Err(StampFault::Unparseable)
    );
    // Inside the tolerance on both sides is believed, canonicalized.
    assert_eq!(
        bounded_stamp_at("2026-06-02T11:59:59Z", now(), MAX_FUTURE_SKEW_SECS).as_deref(),
        Ok("2026-06-02T11:59:59.000Z")
    );
    assert_eq!(
        bounded_stamp_at("2000-01-01T00:00:00Z", now(), MAX_FUTURE_SKEW_SECS).as_deref(),
        Ok("2000-01-01T00:00:00.000Z")
    );
    // A tighter door bound refuses what the default tolerates.
    assert_eq!(
        bounded_stamp_at("2026-06-01T13:00:00Z", now(), 300),
        Err(StampFault::AfterCeiling)
    );
}

#[test]
fn bounded_optional_keeps_absent_absent() {
    assert_eq!(bounded_optional_stamp(None), Ok(None));
    assert!(bounded_optional_stamp(Some("9999-01-01T00:00:00Z")).is_err());
}

#[test]
fn bounded_stamps_judges_the_whole_set() {
    assert!(
        bounded_stamps(&[
            ("created_at", Some("2026-01-01T07:00:00+07:00")),
            ("updated_at", Some("2026-01-02T00:00:00Z")),
            ("price_updated_at", Some("")),
            ("other", None),
        ])
        .is_ok()
    );
    assert_eq!(
        bounded_stamps(&[("updated_at", Some("9999-01-01T00:00:00Z"))]),
        Err(("updated_at", StampFault::AfterCeiling))
    );
    assert_eq!(
        bounded_stamps(&[
            ("created_at", Some("2026-01-03T00:00:00Z")),
            ("updated_at", Some("2026-01-02T00:00:00Z")),
        ]),
        Err(("created_at", StampFault::CreatedAfterUpdated))
    );
    assert_eq!(canonical_optional_stamp(Some("")), None);
    assert_eq!(
        canonical_optional_stamp(Some("2026-01-01T07:00:00+07:00")).as_deref(),
        Some("2026-01-01T00:00:00.000Z")
    );
}

#[test]
fn half_open_window_parses_offsets_and_refuses_garbage() {
    let (start, end) = parse_half_open_window(
        Some("2026-01-01T07:00:00+07:00"),
        Some("2026-01-02T00:00:00Z"),
    )
    .unwrap();
    assert_eq!(start.unwrap().to_rfc3339(), "2026-01-01T00:00:00+00:00");
    assert!(end.is_some());
    assert_eq!(parse_half_open_window(None, None).unwrap(), (None, None));
    assert_eq!(parse_half_open_window(Some("zzzz"), None), Err("starts_at"));
    assert_eq!(parse_half_open_window(None, Some("zzzz")), Err("ends_at"));
    // Empty and inverted windows refuse on ends_at.
    assert_eq!(
        parse_half_open_window(Some("2026-01-01T00:00:00Z"), Some("2026-01-01T00:00:00Z")),
        Err("ends_at")
    );
    assert_eq!(
        parse_half_open_window(Some("2026-01-02T00:00:00Z"), Some("2026-01-01T00:00:00Z")),
        Err("ends_at")
    );
}

#[test]
fn stored_deadline_live_null_boundary_garbage_and_offset() {
    use crate::time_verdict::Boundary;
    let at = now(); // 2026-06-01T12:00:00Z
    // NULL is never-expire under either boundary.
    assert!(stored_deadline_live(None, at, Boundary::Exclusive));
    assert!(stored_deadline_live(None, at, Boundary::Inclusive));
    // Exclusive: dead AT the instant. Inclusive: live through it.
    let exact = Some("2026-06-01T12:00:00Z");
    assert!(!stored_deadline_live(exact, at, Boundary::Exclusive));
    assert!(stored_deadline_live(exact, at, Boundary::Inclusive));
    // Garbage fails closed; offset spellings judge as instants
    // (18:00+07:00 is 11:00Z, already past at noon UTC).
    assert!(!stored_deadline_live(Some("zzz"), at, Boundary::Exclusive));
    assert!(!stored_deadline_live(
        Some("2026-06-01T18:00:00+07:00"),
        at,
        Boundary::Exclusive
    ));
    assert!(stored_deadline_live(
        Some("2026-06-01T20:00:00+07:00"),
        at,
        Boundary::Exclusive
    ));
    // The sweep shape: expired ids in candidate order, NULL kept out.
    let candidates = [
        ("live".to_string(), Some("2026-06-01T13:00:00Z".to_string())),
        ("dead".to_string(), Some("2026-06-01T11:00:00Z".to_string())),
        ("never".to_string(), None),
        ("garbage".to_string(), Some("zzz".to_string())),
    ];
    assert_eq!(
        expired_stored_deadline_ids(candidates, at, Boundary::Exclusive),
        vec!["dead".to_string(), "garbage".to_string()]
    );
}
