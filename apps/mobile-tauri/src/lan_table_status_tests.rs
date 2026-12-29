//! Tests for table-status announcement decisions (`lan_table_status.rs`).
//!
//! The decision these pin: the tablet announces `tables:status-changed` /
//! `tabs:changed` only for a transition it actually applied. An unknown or
//! stale table, a failed apply, and a missing `AppState` must announce
//! nothing, exactly as a refused table lease or a foreign CRDT batch does.

use super::*;

/// A transition that applied is announced, with the applied row as payload.
#[test]
fn applied_transition_is_announced_with_its_row() {
    let outcome = TableStatusOutcome::<&str, String>::from_apply_result(Ok(Some("table-7")));
    assert!(matches!(outcome, TableStatusOutcome::Applied("table-7")));
    assert!(
        outcome.should_announce(),
        "an applied transition must be announced to the UI"
    );
    assert_eq!(outcome.into_announcement(), Some("table-7"));
}

/// An unknown or stale table applies nothing (`Ok(None)`), so it must not
/// be announced: the old code emitted a null payload plus `tabs:changed`
/// for a transition that never landed.
#[test]
fn unknown_or_stale_table_is_not_announced() {
    let outcome = TableStatusOutcome::<&str, String>::from_apply_result(Ok(None));
    assert!(matches!(outcome, TableStatusOutcome::NotApplied));
    assert!(
        !outcome.should_announce(),
        "a transition that applied nothing must not be announced"
    );
    assert_eq!(outcome.into_announcement(), None);
}

/// A failed apply stored nothing, so it must not be announced; the error
/// is preserved for logging.
#[test]
fn failed_apply_is_not_announced_and_preserves_error() {
    let outcome =
        TableStatusOutcome::<&str, String>::from_apply_result(Err("disk full".to_string()));
    match &outcome {
        TableStatusOutcome::ApplyFailed(e) => assert_eq!(e, "disk full"),
        _ => panic!("expected ApplyFailed"),
    }
    assert!(
        !outcome.should_announce(),
        "a transition that failed to apply must not be announced"
    );
    assert_eq!(outcome.into_announcement(), None);
}

/// With no `AppState` nothing could have been applied, so nothing may be
/// announced.
#[test]
fn missing_app_state_is_not_announced() {
    let outcome = TableStatusOutcome::<&str, String>::NoAppState;
    assert!(
        !outcome.should_announce(),
        "with no AppState nothing applied, so nothing may be announced"
    );
    assert_eq!(outcome.into_announcement(), None);
}
