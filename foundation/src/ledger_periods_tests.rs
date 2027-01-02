use super::*;

#[test]
fn normalize_accepts_a_valid_window_and_derives_the_id() {
    let range = normalize_period_range("tenant-1", "IDR", "2026-02-01", "2026-02-28").unwrap();
    assert_eq!(range.id, "period:tenant-1:IDR:2026-02-01");
    assert_eq!(range.starts_on, "2026-02-01");
    assert_eq!(range.ends_on, "2026-02-28");
}

#[test]
fn normalize_accepts_a_single_day_and_trims_input() {
    let range = normalize_period_range("t", "IDR", " 2026-02-10 ", "2026-02-10").unwrap();
    assert_eq!(range.starts_on, "2026-02-10");
    assert_eq!(range.ends_on, "2026-02-10");
}

#[test]
fn normalize_refuses_reversed_and_unparseable_windows() {
    assert!(normalize_period_range("t", "IDR", "2026-02-10", "2026-02-01").is_none());
    assert!(normalize_period_range("t", "IDR", "not-a-date", "2026-02-28").is_none());
    assert!(normalize_period_range("t", "IDR", "2026-02-01", "2026-02-30").is_none());
    assert!(normalize_period_range("t", "IDR", "", "").is_none());
}

#[test]
fn period_id_is_tenant_currency_and_start_scoped() {
    assert_eq!(
        period_id("a", "USD", "2026-01-01"),
        "period:a:USD:2026-01-01"
    );
}
