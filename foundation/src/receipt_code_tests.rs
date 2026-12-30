use super::*;

#[test]
fn entity_index_kind_wire_names() {
    assert_eq!(EntityIndexKind::Location.as_str(), "location");
    assert_eq!(EntityIndexKind::Terminal.as_str(), "terminal");
    assert_eq!(EntityIndexKind::User.as_str(), "user");
}

#[test]
fn format_base62_index_width_boundaries() {
    let cases = [
        (0, "00"),
        (-1, "00"),
        (i64::MIN, "00"),
        (1, "01"),
        (9, "09"),
        (10, "0a"),
        (35, "0z"),
        (36, "0A"),
        (61, "0Z"),
        (62, "10"),
        (3843, "ZZ"),
        (3844, "100"),
        (238_327, "ZZZ"),
        (238_328, "1000"),
        (INDEX_ID_MAX, "ZZZZ"),
    ];
    for (value, want) in cases {
        assert_eq!(format_base62_index(value), want, "{value}");
        assert_eq!(index_hex(value), want, "legacy alias {value}");
    }
}

#[test]
fn parse_base62_index_inverts_format_and_trims() {
    for value in [0, 1, 61, 62, 3843, 3844, 238_327, 238_328, INDEX_ID_MAX] {
        assert_eq!(
            parse_base62_index(&format_base62_index(value)),
            Some(value),
            "{value}"
        );
    }
    assert_eq!(parse_base62_index("00"), Some(0));
    assert_eq!(parse_base62_index(" 01 "), Some(1));
    assert_eq!(parse_base62_index("ZZZZ"), Some(INDEX_ID_MAX));
    // Lowercase z is digit 35, not the ceiling: zzzz is well under max.
    assert_eq!(parse_base62_index("zzzz"), Some(8_478_225));
}

#[test]
fn parse_base62_index_refuses_invalid_and_out_of_range() {
    for raw in [
        "",
        "   ",
        "-1",
        "+1",
        "0!",
        "a b",
        "é",
        "10000",                // 62^4, one past INDEX_ID_MAX
        "zzzzzzzzzzzzzzzzzzzz", // overflows the accumulator
    ] {
        assert_eq!(parse_base62_index(raw), None, "{raw:?}");
    }
}

#[test]
fn parse_base62_index_refuses_each_overflow_boundary() {
    // Each string is a distinct refusal boundary, not a generic too-big
    // value: a wrapping accumulator or a narrowing cast would turn one
    // of them into a plausible small index id instead of refusing.
    for raw in [
        "aZl8N0y58M8", // 2^63: fits u64, one past i64::MAX
        "lYGhA16ahyf", // u64::MAX: fits u64, far past i64::MAX
        "lYGhA16ahyg", // 2^64: the final checked_add overflows u64
    ] {
        assert_eq!(parse_base62_index(raw), None, "{raw}");
    }
}

#[test]
fn assemble_receipt_code_pads_sequence_and_marks_kiosk_staff() {
    assert_eq!(
        assemble_receipt_code(1, 2, "261227", 3, 1),
        "01-02-261227-03-000001"
    );
    assert_eq!(
        assemble_receipt_code(1, 2, "261227", INDEX_ID_NONE, SEQUENCE_MAX),
        "01-02-261227-00-999999"
    );
    assert_eq!(
        assemble_receipt_code(3844, 238_328, "261227", 62, SEQUENCE_MIN),
        "100-1000-261227-10-000001"
    );
}

#[test]
fn resolve_receipt_date_uses_location_offset_across_year_boundary() {
    // 17:30Z on Dec 31 is already Jan 1 at +07 — fiscal year rolls too.
    let (yymmdd, year) = resolve_receipt_date("2026-12-31T17:30:00Z", "Asia/Jakarta").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("270101", "2027"));
    for tz in ["+07:00", "UTC+7", "Utc+7", "gmt+07", "UTC+07:00"] {
        let (yymmdd, year) = resolve_receipt_date("2026-12-31T17:30:00Z", tz).unwrap();
        assert_eq!((yymmdd.as_str(), year.as_str()), ("270101", "2027"), "{tz}");
    }
    // Negative half-hour offset pulls Jan 1 02:00Z back into the old year.
    let (yymmdd, year) = resolve_receipt_date("2027-01-01T02:00:00Z", "GMT-5:30").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("261231", "2026"));
}

#[test]
fn resolve_receipt_date_utc_spellings_and_unresolvable_fallback() {
    for tz in ["Z", "z", "UTC", "utc", "GMT", "+00:00"] {
        let (yymmdd, year) = resolve_receipt_date("2026-12-31T17:30:00Z", tz).unwrap();
        assert_eq!((yymmdd.as_str(), year.as_str()), ("261231", "2026"), "{tz}");
    }
    // Unresolvable values date in UTC (with a warning), never guess.
    for tz in [
        "",
        "Nowhere/Special",
        "UTC+24",
        "UTC+7:60",
        "UTC+7:5",
        "UTC+",
        "UT+7",
        "UTC7", // signless: guessing +07 would misdate the receipt
        "GMT7",
        "UTC+7:0a",                    // non-digit minute field
        "UTC+a7",                      // non-digit hour field
        "UTC+4294967296",              // hour one past u32::MAX: parse overflow, not a wrap to +00
        "UTC+99999999999999999999999", // hour far past any integer parse
    ] {
        let (yymmdd, year) = resolve_receipt_date("2026-12-31T17:30:00Z", tz).unwrap();
        assert_eq!(
            (yymmdd.as_str(), year.as_str()),
            ("261231", "2026"),
            "{tz:?} falls back to UTC"
        );
    }
}

#[test]
fn resolve_receipt_date_refuses_invalid_timestamp() {
    for raw in ["", "2026-12-31", "not-a-time", "2026-13-01T00:00:00Z"] {
        let err = resolve_receipt_date(raw, "Asia/Jakarta").expect_err("must refuse");
        assert_eq!(err.field, "receipt_date", "{raw:?}");
    }
}

#[test]
fn resolve_receipt_date_normalises_offset_bearing_input() {
    // Input already at +07 naming Jan 1 00:30 is Dec 31 17:30Z; a UTC
    // store dates it in the old year.
    let (yymmdd, year) = resolve_receipt_date("2027-01-01T00:30:00+07:00", "UTC").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("261231", "2026"));
}

#[test]
fn base62_alphabet_order_is_pinned_digit_by_digit() {
    // Receipt codes are frozen at checkout and reprinted verbatim, so the
    // digit order is a wire format: an interior alphabet swap (b/c, B/C)
    // must not silently re-spell every index id that uses those digits.
    assert_eq!(
        BASE62_ALPHABET,
        b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
    );
    let digits = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    for (value, digit) in digits.chars().enumerate() {
        let value = i64::try_from(value).unwrap();
        assert_eq!(format_base62_index(value), format!("0{digit}"), "{value}");
        assert_eq!(parse_base62_index(&format!("0{digit}")), Some(value));
    }
    // Every two-digit code round-trips, so no interior permutation in
    // either position can hide behind the boundary samples.
    for value in 0..3844 {
        assert_eq!(
            parse_base62_index(&format_base62_index(value)),
            Some(value),
            "{value}"
        );
    }
}

#[test]
fn resolve_receipt_date_offset_bounds_and_exact_midnight() {
    // +23 and :59 are inside the accepted prefixed-offset range; refusing
    // either drops the receipt to UTC and misdates it by a day.
    let (yymmdd, year) = resolve_receipt_date("2026-12-31T01:00:00Z", "UTC+23").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("270101", "2027"));
    let (yymmdd, year) = resolve_receipt_date("2026-12-31T16:01:00Z", "UTC+7:59").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("270101", "2027"));
    // Exact-midnight landings pin the seconds arithmetic: an offset one
    // second short (hour) or thirty seconds long (minute) flips the day,
    // and with it the fiscal-year sequence the receipt draws from.
    let (yymmdd, year) = resolve_receipt_date("2026-12-31T17:00:00Z", "UTC+7").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("270101", "2027"));
    let (yymmdd, year) = resolve_receipt_date("2027-01-01T05:30:00Z", "GMT-5:30").unwrap();
    assert_eq!((yymmdd.as_str(), year.as_str()), ("270101", "2027"));
}
