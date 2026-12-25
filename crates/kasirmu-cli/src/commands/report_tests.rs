use super::*;

#[test]
fn window_accepts_inclusive_days_in_order() {
    let (from, to) = window("2026-12-01", "2026-12-25").unwrap();
    assert_eq!(from, "2026-12-01");
    assert_eq!(to, "2026-12-25");
}

#[test]
fn window_accepts_one_day() {
    let (from, to) = window("2026-12-25", "2026-12-25").unwrap();
    assert_eq!(from, to);
}

#[test]
fn window_rejects_inverted_bounds_naming_from() {
    let error = window("2026-12-26", "2026-12-25").expect_err("inverted");
    let rendered = format!("{error:#}");
    assert!(
        rendered.starts_with("Validation error: --from"),
        "{rendered}"
    );
    assert!(rendered.contains("on or before"), "{rendered}");
}

#[test]
fn window_rejects_a_non_iso_date_naming_the_field() {
    let error = window("25/12/2026", "2026-12-25").expect_err("bad date");
    let rendered = format!("{error:#}");
    assert!(rendered.contains("invalid date '25/12/2026'"), "{rendered}");
    assert!(rendered.contains("YYYY-MM-DD"), "{rendered}");
}
