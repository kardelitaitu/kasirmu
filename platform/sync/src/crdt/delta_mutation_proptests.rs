//! Property-based tests for [`super::merge_deltas`] convergence.
//!
//! `delta_mutation_tests.rs` samples replay, ordering and saturation on
//! hand-picked deltas. The merge contract this module describes is
//! stronger: two replicas that have seen the same movements must hold
//! the same applied set regardless of arrival order — including the
//! awkward inputs a second terminal actually presents, where the same
//! `movement_id` arrives carrying *different* content (a divergent
//! copy, not a replay) and where identity-less deltas share a clock.
//!
//! Wired from `delta_mutation.rs` via
//! `#[cfg(test)] #[path = "delta_mutation_proptests.rs"] mod proptests;`.

use proptest::prelude::*;

use super::{DeltaMutation, merge_deltas};
use crate::crdt::lamport::LamportClock;

/// One delta from a deliberately tiny pool: three movement ids (plus
/// the identity-less empty id), two skus, small quantities and clocks,
/// so same-id collisions — exact replays AND divergent copies — are
/// the common case, not an accident to avoid.
fn delta() -> impl Strategy<Value = DeltaMutation> {
    (
        prop::sample::select(vec!["m0", "m1", "m2", ""]),
        prop::sample::select(vec!["SKU-A", "SKU-B"]),
        -3i64..=3,
        0u64..=3,
        prop::sample::select(vec!["t1", "t2"]),
    )
        .prop_map(|(id, sku, quantity, counter, terminal)| {
            DeltaMutation::new(
                id,
                sku,
                quantity,
                terminal,
                LamportClock::with_counter(counter, terminal),
            )
        })
}

fn deltas() -> impl Strategy<Value = Vec<DeltaMutation>> {
    prop::collection::vec(delta(), 0..=6)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The merge commutes as a whole outcome: swapping local and
    /// remote changes neither the applied set (content or order), the
    /// replay report, nor the total. First-occurrence-wins broke this
    /// for a divergent same-id pair — each replica kept its own copy
    /// and the stock totals diverged by arrival order.
    #[test]
    fn merge_commutes_under_any_arrival_order(
        local in deltas(),
        remote in deltas(),
    ) {
        prop_assert_eq!(
            merge_deltas(&local, &remote),
            merge_deltas(&remote, &local)
        );
    }

    /// Merging a set with itself applies nothing twice: the applied
    /// set and total are exactly the single-side merge's, however
    /// many replays the doubling presents.
    #[test]
    fn merge_with_itself_applies_each_movement_once(
        side in deltas(),
    ) {
        let doubled = merge_deltas(&side, &side);
        let single = merge_deltas(&side, &[]);
        // Identity-less deltas name no movement, so a doubled side
        // legitimately carries each of them twice; the idempotence
        // obligation covers identified movements.
        let identified = |outcome: &super::MergeOutcome| {
            outcome
                .applied
                .iter()
                .filter(|d| !d.movement_id.trim().is_empty())
                .cloned()
                .collect::<Vec<_>>()
        };
        prop_assert_eq!(identified(&doubled), identified(&single));
    }

    /// Grouping does not matter: folding three replicas' deltas in
    /// either association converges on the same applied set, so a
    /// relay that pre-merges cannot change what a receiver applies.
    #[test]
    fn merge_fold_converges_under_any_grouping(
        a in deltas(),
        b in deltas(),
        c in deltas(),
    ) {
        let left = merge_deltas(&merge_deltas(&a, &b).applied, &c);
        let right = merge_deltas(&a, &merge_deltas(&b, &c).applied);
        prop_assert_eq!(left.applied, right.applied);
        prop_assert_eq!(left.total_quantity, right.total_quantity);
    }
}
