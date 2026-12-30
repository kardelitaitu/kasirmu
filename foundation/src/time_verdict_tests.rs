//! Sibling unit tests for `time_verdict.rs`.

use super::*;

#[test]
fn exclusive_deadline_expires_at_the_boundary_instant() {
    // The memo/session/licence reading: live up to, not including.
    assert_eq!(
        deadline_verdict(99, 100, Boundary::Exclusive),
        DeadlineVerdict::Live
    );
    assert_eq!(
        deadline_verdict(100, 100, Boundary::Exclusive),
        DeadlineVerdict::Expired
    );
    assert_eq!(
        deadline_verdict(101, 100, Boundary::Exclusive),
        DeadlineVerdict::Expired
    );
    assert!(deadline_verdict(99, 100, Boundary::Exclusive).is_live());
    assert!(deadline_verdict(100, 100, Boundary::Exclusive).is_expired());
}

#[test]
fn inclusive_deadline_is_live_through_the_boundary_instant() {
    // The picker-ticket reading: valid through its expiry second.
    assert_eq!(
        deadline_verdict(100, 100, Boundary::Inclusive),
        DeadlineVerdict::Live
    );
    assert_eq!(
        deadline_verdict(101, 100, Boundary::Inclusive),
        DeadlineVerdict::Expired
    );
    assert!(deadline_verdict(100, 100, Boundary::Inclusive).is_live());
    assert!(!deadline_verdict(100, 100, Boundary::Inclusive).is_expired());
}

#[test]
fn deadline_verdict_is_generic_over_the_instant_type() {
    let deadline = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let before = chrono::DateTime::from_timestamp(1_699_999_999, 0).unwrap();
    assert_eq!(
        deadline_verdict(before, deadline, Boundary::Exclusive),
        DeadlineVerdict::Live
    );
    assert_eq!(
        deadline_verdict(deadline, deadline, Boundary::Exclusive),
        DeadlineVerdict::Expired
    );
    assert_eq!(
        deadline_verdict(deadline, deadline, Boundary::Inclusive),
        DeadlineVerdict::Live
    );
}

#[test]
fn window_opens_inclusively_and_closes_per_boundary() {
    // Promotions-SQL reading: starts_at <= now AND ends_at > now.
    assert_eq!(
        window_verdict(9, 10, 20, Boundary::Exclusive),
        WindowVerdict::Before
    );
    assert_eq!(
        window_verdict(10, 10, 20, Boundary::Exclusive),
        WindowVerdict::Inside
    );
    assert_eq!(
        window_verdict(19, 10, 20, Boundary::Exclusive),
        WindowVerdict::Inside
    );
    assert_eq!(
        window_verdict(20, 10, 20, Boundary::Exclusive),
        WindowVerdict::After
    );
    assert_eq!(
        window_verdict(20, 10, 20, Boundary::Inclusive),
        WindowVerdict::Inside
    );
    assert_eq!(
        window_verdict(21, 10, 20, Boundary::Inclusive),
        WindowVerdict::After
    );
    assert!(window_verdict(10, 10, 20, Boundary::Exclusive).is_inside());
    assert!(!window_verdict(9, 10, 20, Boundary::Exclusive).is_inside());
    assert!(!window_verdict(20, 10, 20, Boundary::Exclusive).is_inside());
}

#[test]
fn degenerate_windows_never_admit_by_accident() {
    // Empty exclusive window: its one instant is already After.
    assert_eq!(
        window_verdict(10, 10, 10, Boundary::Exclusive),
        WindowVerdict::After
    );
    // Single-instant inclusive window admits exactly that instant.
    assert_eq!(
        window_verdict(10, 10, 10, Boundary::Inclusive),
        WindowVerdict::Inside
    );
    assert_eq!(
        window_verdict(9, 10, 10, Boundary::Inclusive),
        WindowVerdict::Before
    );
    // Inverted window is never Inside, on either side of either end.
    for now in [0, 15, 20, 25, 30] {
        assert_ne!(
            window_verdict(now, 20, 10, Boundary::Exclusive),
            WindowVerdict::Inside,
            "inverted window admitted now={now}"
        );
        assert_ne!(
            window_verdict(now, 20, 10, Boundary::Inclusive),
            WindowVerdict::Inside,
            "inverted inclusive window admitted now={now}"
        );
    }
}

#[test]
fn freshness_window_is_half_open_and_future_fails_closed() {
    // [stamped_at, stamped_at + max_age): exactly max_age old is stale.
    assert_eq!(freshness_verdict(100, 100, 60), FreshnessVerdict::Fresh);
    assert_eq!(freshness_verdict(159, 100, 60), FreshnessVerdict::Fresh);
    assert_eq!(freshness_verdict(160, 100, 60), FreshnessVerdict::Stale);
    assert_eq!(freshness_verdict(10_000, 100, 60), FreshnessVerdict::Stale);
    // A future stamp is never fresh, however generous the allowance.
    assert_eq!(freshness_verdict(99, 100, 60), FreshnessVerdict::FromFuture);
    assert_eq!(
        freshness_verdict(0, i64::MAX, i64::MAX),
        FreshnessVerdict::FromFuture
    );
    assert!(freshness_verdict(100, 100, 60).is_fresh());
    assert!(!freshness_verdict(160, 100, 60).is_fresh());
    assert!(!freshness_verdict(99, 100, 60).is_fresh());
}

#[test]
fn non_positive_allowance_admits_nothing() {
    assert_eq!(freshness_verdict(100, 100, 0), FreshnessVerdict::Stale);
    assert_eq!(freshness_verdict(100, 100, -5), FreshnessVerdict::Stale);
    // ...but a future stamp still reports as future, not stale.
    assert_eq!(freshness_verdict(99, 100, 0), FreshnessVerdict::FromFuture);
}

#[test]
fn age_saturates_instead_of_wrapping_fresh() {
    assert_eq!(age_secs(100, 40), Some(60));
    assert_eq!(age_secs(100, 100), Some(0));
    assert_eq!(age_secs(99, 100), None);
    assert_eq!(age_secs(i64::MAX, i64::MIN), Some(i64::MAX));
    assert_eq!(
        freshness_verdict(i64::MAX, i64::MIN, i64::MAX),
        FreshnessVerdict::Stale
    );
}
