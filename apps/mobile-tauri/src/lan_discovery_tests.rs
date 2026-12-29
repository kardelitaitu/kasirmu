//! Tests for discovery-snapshot announcement decisions (`lan_discovery.rs`).
//!
//! The decision these pin: the tablet announces a discovery snapshot only
//! when it applied (tables) or at least attempted to ingest (KDS queue) a
//! non-empty snapshot. A missing `AppState`, a failed apply, a snapshot
//! that changed zero rows, and an empty queue must announce nothing,
//! exactly as a refused table lease or a foreign CRDT batch does.

use super::*;

/// A non-empty queue snapshot handed to ingest is announced, so the
/// kitchen board refetches the tickets that just landed.
#[test]
fn attempted_queue_ingest_is_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot(true, 3);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "an attempted queue ingest must be announced to the UI"
    );
}

/// An empty queue snapshot ingests nothing and never clears the local
/// board, so it must not announce a board change.
#[test]
fn empty_queue_snapshot_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot(true, 0);
    assert!(matches!(outcome, DiscoveredQueueOutcome::EmptySnapshot));
    assert!(
        !outcome.should_announce(),
        "an empty queue snapshot changed nothing, so nothing may be announced"
    );
}

/// With no `AppState` a queue snapshot cannot be ingested at all, however
/// many tickets it carries, so nothing may be announced.
#[test]
fn queue_without_app_state_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot(false, 3);
    assert!(matches!(outcome, DiscoveredQueueOutcome::NoAppState));
    assert!(
        !outcome.should_announce(),
        "with no AppState nothing was ingested, so nothing may be announced"
    );
}

/// Missing `AppState` outranks emptiness: the verdict names why nothing
/// could land, and either way nothing is announced.
#[test]
fn empty_queue_without_app_state_is_not_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot(false, 0);
    assert!(matches!(outcome, DiscoveredQueueOutcome::NoAppState));
    assert!(
        !outcome.should_announce(),
        "with no AppState and no tickets, nothing may be announced"
    );
}

/// A table snapshot that created or updated rows is announced.
#[test]
fn applied_table_snapshot_is_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::from_apply_result(Ok(3));
    assert!(matches!(outcome, DiscoveredTablesOutcome::Applied));
    assert!(
        outcome.should_announce(),
        "a table snapshot that changed rows must be announced to the UI"
    );
}

/// A table snapshot that applied zero rows (empty, or every row stale or
/// unstamped) changed nothing, so it must not be announced: the old code
/// emitted a null payload the floor-plan listener ignores.
#[test]
fn zero_row_table_snapshot_is_not_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::from_apply_result(Ok(0));
    assert!(matches!(outcome, DiscoveredTablesOutcome::NothingApplied));
    assert!(
        !outcome.should_announce(),
        "a table snapshot that changed no rows must not be announced"
    );
}

/// A failed table apply stored nothing (the batch is rejected whole), so
/// it must not be announced; the error is preserved for logging.
#[test]
fn failed_table_snapshot_is_not_announced_and_preserves_error() {
    let outcome =
        DiscoveredTablesOutcome::<String>::from_apply_result(Err("disk full".to_string()));
    match &outcome {
        DiscoveredTablesOutcome::ApplyFailed(e) => assert_eq!(e, "disk full"),
        _ => panic!("expected ApplyFailed"),
    }
    assert!(
        !outcome.should_announce(),
        "a table snapshot that failed to apply must not be announced"
    );
}

/// With no `AppState` a table snapshot could not be applied, so nothing
/// may be announced.
#[test]
fn table_snapshot_without_app_state_is_not_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::NoAppState;
    assert!(
        !outcome.should_announce(),
        "with no AppState nothing applied, so nothing may be announced"
    );
}

/// Boundary: a single-ticket queue is the smallest non-empty snapshot.
/// A threshold drift to "more than one" would leave a one-ticket kitchen
/// board permanently stale, so exactly one must still announce.
#[test]
fn single_ticket_queue_snapshot_is_announced() {
    let outcome = DiscoveredQueueOutcome::from_snapshot(true, 1);
    assert!(matches!(outcome, DiscoveredQueueOutcome::Attempted));
    assert!(
        outcome.should_announce(),
        "a one-ticket queue snapshot was ingested, so it must be announced"
    );
}

/// Boundary: a table snapshot that changed exactly one row is applied,
/// not "nothing applied" — one changed table must refresh the floor plan.
#[test]
fn single_row_table_snapshot_is_announced() {
    let outcome = DiscoveredTablesOutcome::<String>::from_apply_result(Ok(1));
    assert!(matches!(outcome, DiscoveredTablesOutcome::Applied));
    assert!(
        outcome.should_announce(),
        "a table snapshot that changed one row must be announced to the UI"
    );
}
