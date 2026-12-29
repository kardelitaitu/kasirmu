//! Pure pins for the D1 list-query parser and cursor codec: the
//! HTTP behaviour is pinned in `routes::sales::list_tests`, these
//! cover the shapes that are cheaper to prove without a router.

use super::*;

fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn defaults_are_limit_100_no_window_no_cursor() {
    let q = parse_list_query(&params(&[]), true).unwrap();
    assert_eq!(q.limit, 100);
    assert_eq!(q.since, None);
    assert_eq!(q.until, None);
    assert_eq!(q.after, None);
    assert!(q.statuses.is_empty());
}

#[test]
fn limit_clamps_instead_of_rejecting() {
    for (raw, expected) in [("0", 1), ("-5", 1), ("1", 1), ("500", 500), ("501", 500)] {
        let q = parse_list_query(&params(&[("limit", raw)]), true).unwrap();
        assert_eq!(q.limit, expected, "limit={raw}");
    }
    assert!(parse_list_query(&params(&[("limit", "ten")]), true).is_err());
}

#[test]
fn instants_normalize_to_utc_millis() {
    let q = parse_list_query(&params(&[("since", "2026-01-01T07:00:00+07:00")]), true).unwrap();
    assert_eq!(q.since.as_deref(), Some("2026-01-01T00:00:00.000Z"));
    assert!(parse_list_query(&params(&[("since", "2026-01-01")]), true).is_err());
}

#[test]
fn cursor_round_trips_and_rejects_forgeries() {
    let cursor = encode_cursor("2026-01-01T00:00:00.000Z", "sale-1");
    assert_ne!(cursor, "sale-1");
    let q = parse_list_query(&params(&[("after", &cursor)]), true).unwrap();
    assert_eq!(
        q.after,
        Some(("2026-01-01T00:00:00.000Z".to_string(), "sale-1".to_string()))
    );
    for forged in [
        "sale-1",
        "v2.00",
        "v1.zz",
        "v1.",
        // hex of "not-a-timestamp\nsale-1"
        "v1.6e6f742d612d74696d657374616d700a73616c652d31",
        // hex of "2026-01-01T00:00:00.000Z\n" (empty id)
        "v1.323032362d30312d30315430303a30303a30302e3030305a0a",
    ] {
        assert!(
            parse_list_query(&params(&[("after", forged)]), true).is_err(),
            "cursor {forged} must be refused"
        );
    }
}

#[test]
fn status_filter_accepts_raw_values_and_refuses_empty_segments() {
    let q = parse_list_query(&params(&[("status", "completed, refunded")]), true).unwrap();
    assert_eq!(q.statuses, ["completed", "refunded"]);
    for raw in ["", ",", "completed,,active", "has space"] {
        assert!(
            parse_list_query(&params(&[("status", raw)]), true).is_err(),
            "status={raw:?} must be refused"
        );
    }
    // Refunds have no status: naming one is refused, not ignored.
    assert!(parse_list_query(&params(&[("status", "completed")]), false).is_err());
}
