//! Tests for KDS event announcement decisions (`lan_kds.rs`).
//!
//! The decision these pin: the tablet announces a received KDS event only
//! when this store attempted to apply it (placed) or the transition
//! actually applied (bumped/recalled/order-ready). A missing `AppState`
//! and a refused/absorbed/failed transition must announce nothing,
//! exactly as a refused
//! table lease, a foreign CRDT batch, and an unapplied discovery snapshot
//! do.

use super::*;

/// A placed event handed to apply is announced, so the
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
    assert!(matches!(outcome, KdsEventOutcome::NotApplied));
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
    assert!(matches!(outcome, KdsEventOutcome::NotApplied));
    assert!(
        !outcome.should_announce(),
        "an order-ready that did not apply must not be announced"
    );
}

/// A bumped/recalled event whose apply verdict is "changed the board"
/// is announced; one the machine absorbed or the arm refused changed
/// nothing and must announce nothing.
#[test]
fn kds_verdict_decides_the_announcement() {
    let applied = KdsEventOutcome::from_apply_verdict(true);
    assert!(
        applied.should_announce(),
        "an applied bump/recall must be announced to the UI"
    );
    let absorbed = KdsEventOutcome::from_apply_verdict(false);
    assert!(matches!(absorbed, KdsEventOutcome::NotApplied));
    assert!(
        !absorbed.should_announce(),
        "a bump/recall that changed nothing must not be announced"
    );
}
