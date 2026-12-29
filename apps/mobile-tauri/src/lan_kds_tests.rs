//! Tests for KDS event announcement decisions (`lan_kds.rs`).
//!
//! The decision these pin: the tablet announces a received KDS event only
//! when this store attempted to apply it (placed/bumped/recalled) or the
//! order-ready transition actually applied. A missing `AppState` and a
//! refused/failed order-ready must announce nothing, exactly as a refused
//! table lease, a foreign CRDT batch, and an unapplied discovery snapshot
//! do.

use super::*;

/// A placed/bumped/recalled event handed to apply is announced, so the
/// kitchen board refetches the change that just landed.
#[test]
fn attempted_kds_event_is_announced() {
    let outcome = KdsEventOutcome::from_apply_attempt(true);
    assert!(matches!(outcome, KdsEventOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "an attempted KDS apply must be announced to the UI"
    );
}

/// With no `AppState` a KDS event cannot be applied at all, so nothing
/// may be announced: the board did not change.
#[test]
fn kds_event_without_app_state_is_not_announced() {
    let outcome = KdsEventOutcome::from_apply_attempt(false);
    assert!(matches!(outcome, KdsEventOutcome::NoAppState));
    assert!(
        !outcome.should_announce(),
        "a KDS event that could not be applied must not be announced"
    );
}

/// An order-ready transition that applied is announced.
#[test]
fn applied_order_ready_is_announced() {
    let outcome = KdsEventOutcome::from_ready_result::<&str>(&Ok(true));
    assert!(matches!(outcome, KdsEventOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "an applied order-ready must be announced to the UI"
    );
}

/// An order-ready the forward-only status machine refused (late/replayed
/// event, reported as `Ok(false)`) changed nothing, so nothing may be
/// announced.
#[test]
fn refused_order_ready_is_not_announced() {
    let outcome = KdsEventOutcome::from_ready_result::<&str>(&Ok(false));
    assert!(matches!(outcome, KdsEventOutcome::ReadyNotApplied));
    assert!(
        !outcome.should_announce(),
        "a refused order-ready must not be announced"
    );
}

/// An order-ready whose write failed changed nothing, so nothing may be
/// announced.
#[test]
fn failed_order_ready_is_not_announced() {
    let outcome = KdsEventOutcome::from_ready_result(&Err("write failed"));
    assert!(matches!(outcome, KdsEventOutcome::ReadyNotApplied));
    assert!(
        !outcome.should_announce(),
        "an order-ready that did not apply must not be announced"
    );
}
