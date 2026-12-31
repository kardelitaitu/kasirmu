//! Tests for CRDT delta announcement decisions (`lan_crdt.rs`).
//!
//! The decision these pin: the tablet announces `sync:crdt-delta-received`
//! only for a batch it accepted — one that belongs to this store's tenant
//! and applied cleanly. A foreign tenant's batch and a batch whose apply
//! failed must announce nothing, exactly as a refused table lease does.

use super::*;
use std::cell::Cell;

/// A batch that belongs to this store and applies cleanly is announced.
#[test]
fn applied_batch_is_announced() {
    let outcome = run_crdt_delta(true, || Ok::<(), String>(()));
    assert!(matches!(outcome, CrdtDeltaOutcome::Applied));
    assert!(
        outcome.should_announce(),
        "an accepted batch must be announced to the UI"
    );
}

/// A foreign tenant's batch is never applied and never announced: the UI
/// must not be told another tenant's delta landed in this store.
#[test]
fn foreign_tenant_batch_is_not_applied_or_announced() {
    let applied = Cell::new(false);
    let outcome = run_crdt_delta(false, || {
        applied.set(true);
        Ok::<(), String>(())
    });
    assert!(!applied.get(), "a foreign batch must not be applied");
    assert!(matches!(outcome, CrdtDeltaOutcome::SkippedForeignTenant));
    assert!(
        !outcome.should_announce(),
        "a skipped foreign batch must not be announced to the UI"
    );
}

/// A batch whose apply failed was not replicated into this store, so it
/// must not be announced as received; the error is preserved for logging.
#[test]
fn failed_apply_is_not_announced_and_preserves_error() {
    let outcome = run_crdt_delta(true, || Err::<(), _>("disk full".to_string()));
    match &outcome {
        CrdtDeltaOutcome::ApplyFailed(e) => assert_eq!(e, "disk full"),
        _ => panic!("expected ApplyFailed"),
    }
    assert!(
        !outcome.should_announce(),
        "a batch that failed to apply must not be announced to the UI"
    );
}

/// The fail-open this gate closes: an unstamped store applies a
/// single-tenant batch (legacy), so flattening a failed
/// `license.tenant_id` read to `None` applied another tenant's
/// batch whenever the settings read errored. The error must
/// refuse, not default.
#[test]
fn an_unreadable_store_tenant_refuses_the_batch() {
    let read: Result<Option<String>, String> = Err("settings table unreadable".to_string());
    let verdict = crdt_batch_belongs_or_refuse(read, ["tenant-foreign"]);
    assert_eq!(verdict, Err("settings table unreadable".to_string()));
    // Even a batch that would belong to the (unknown) store is
    // refused: without the stamp there is nothing to match against.
    let read: Result<Option<String>, String> = Err("settings table unreadable".to_string());
    assert!(crdt_batch_belongs_or_refuse(read, ["tenant-local"]).is_err());
}

/// A genuinely unstamped store keeps the legacy apply, and a
/// stamped store still judges every item: its own (padded) tenant
/// belongs, a foreign one does not. Only the error arm changed.
#[test]
fn a_read_store_tenant_judges_as_before() {
    let unstamped: Result<Option<String>, String> = Ok(None);
    assert_eq!(
        crdt_batch_belongs_or_refuse(unstamped, ["tenant-foreign"]),
        Ok(true),
        "never-stamped installs keep replicating"
    );
    let stamped: Result<Option<String>, String> = Ok(Some(" tenant-local ".to_string()));
    assert_eq!(
        crdt_batch_belongs_or_refuse(stamped, ["tenant-local"]),
        Ok(true)
    );
    let stamped: Result<Option<String>, String> = Ok(Some("tenant-local".to_string()));
    assert_eq!(
        crdt_batch_belongs_or_refuse(stamped, ["tenant-local", "tenant-foreign"]),
        Ok(false),
        "a foreign item smuggled behind a local one still refuses"
    );
}
