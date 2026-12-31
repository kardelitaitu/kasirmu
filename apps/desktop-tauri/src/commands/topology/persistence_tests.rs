//! Tests for the desktop topology-persistence adapters.
//!
//! The bodies live in kasirmu_bridge::topology::persistence; these adapters are
//! what app_setup calls at boot, and the startup recovery in particular had
//! never run under a test.

use super::test_adapters::{recover_pending_topology_apply, topology_setting_key};
use super::*;

use crate::state::AppState;
use kasirmu_core::migrations;

#[tokio::test]
async fn startup_recovery_answers_cleanly_when_no_apply_was_interrupted() {
    let state = AppState::for_test_with_conn(migrations::fresh_db());

    recover_pending_topology_apply_at_startup(&state)
        .await
        .expect("an install with no journal has nothing to recover");
}

#[tokio::test]
async fn the_scoped_recovery_and_the_setting_key_agree_on_the_branch_scope() {
    let state = AppState::for_test_with_conn(migrations::fresh_db());

    // No journal for this store either: the adapter's contract is "recover or
    // report", never "fail the boot because there was nothing to do".
    recover_pending_topology_apply(&state, "store-a")
        .await
        .expect("nothing pending for this store");

    let legacy = topology_setting_key(None).expect("the unscoped key exists");
    let branch = topology_setting_key(Some("branch-1")).expect("a branch key exists");
    assert_ne!(legacy, branch, "each branch keys its own graph");
    assert!(branch.contains("branch-1"), "{branch}");
}
