//! Property-based tests for [`super::VersionVector`] convergence.
//!
//! `version_vector_tests.rs` samples domination, concurrency and one
//! arrival-order example. The cloud conflict detector merges vectors
//! from peers in whatever order pushes arrive and persists the merged
//! vector, so the merge must converge in REPRESENTATION, not only in
//! causal meaning: two replicas that observed the same events must
//! hold byte-identical vectors, or the persisted form (and the
//! terminal-key set the LWW tie-break reads) depends on arrival order.
//!
//! That includes zero counters. A missing terminal reads as 0, so an
//! explicit `{"a":0}` entry is causally absent — `compare` already
//! treats it so — and it must therefore be absent from equality,
//! serialisation and `is_empty` too. A peer can send one (a stamp
//! minted before the first tick, a relayed vector), and retaining it
//! let a no-event entry flip the cloud tie-break winner between two
//! causally identical incoming vectors.
//!
//! Wired from `version_vector.rs` via
//! `#[cfg(test)] #[path = "version_vector_proptests.rs"] mod proptests;`.

use std::collections::BTreeMap;

use proptest::prelude::*;

use super::{CausalOrder, VersionVector};

const TERMINALS: [&str; 4] = ["a", "b", "c", "d"];

/// A vector built through the wire shape, so explicit zero entries —
/// which `record` alone might never produce — are in the space.
/// Counters stay tiny so collisions, ties and zeros are common; the
/// saturation ceiling is sampled in `version_vector_tests.rs`.
fn wire_vector() -> impl Strategy<Value = VersionVector> {
    prop::collection::vec((0usize..TERMINALS.len(), 0u64..=3), 0..=6).prop_map(|entries| {
        let map: BTreeMap<&str, u64> = entries
            .iter()
            .map(|(terminal, counter)| (TERMINALS[*terminal], *counter))
            .collect();
        let json = serde_json::to_string(&map).expect("a terminal map serialises");
        serde_json::from_str(&json).expect("the wire shape parses")
    })
}

fn serialised(vector: &VersionVector) -> String {
    serde_json::to_string(vector).expect("a version vector serialises")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// A zero entry is absent in every observable way, not only in
    /// `compare`: adding explicit zeros for unobserved terminals
    /// changes neither equality, serialisation, nor emptiness.
    #[test]
    fn zero_entries_are_absent_from_the_representation(
        base in wire_vector(),
        zero_terminals in prop::collection::vec(0usize..TERMINALS.len(), 0..=4),
    ) {
        let mut with_zeros: BTreeMap<String, u64> = base
            .iter()
            .map(|(terminal, counter)| (terminal.to_string(), *counter))
            .collect();
        for terminal in zero_terminals {
            with_zeros.entry(TERMINALS[terminal].to_string()).or_insert(0);
        }
        let json = serde_json::to_string(&with_zeros).expect("a terminal map serialises");
        let padded: VersionVector =
            serde_json::from_str(&json).expect("the wire shape parses");

        prop_assert_eq!(&padded, &base);
        prop_assert_eq!(serialised(&padded), serialised(&base));
        prop_assert_eq!(padded.is_empty(), base.is_empty());
        prop_assert_eq!(padded.compare(&base), CausalOrder::Equal);
    }

    /// Recording a zero for an unobserved terminal is a no-op in
    /// representation, and recording anything never lowers a counter.
    #[test]
    fn record_never_lowers_and_zero_record_is_a_noop(
        base in wire_vector(),
        terminal in 0usize..TERMINALS.len(),
        counter in 0u64..=5,
    ) {
        let terminal = TERMINALS[terminal];
        let mut recorded = base.clone();
        recorded.record(terminal, counter);
        prop_assert_eq!(recorded.get(terminal), base.get(terminal).max(counter));
        if counter == 0 {
            prop_assert_eq!(&recorded, &base);
            prop_assert_eq!(serialised(&recorded), serialised(&base));
        }
    }

    /// `observe` converges in representation: commutative,
    /// associative and idempotent as values (and as persisted JSON),
    /// with each terminal at the pointwise maximum. Arrival order
    /// must not be recoverable from the merged vector.
    #[test]
    fn observe_converges_in_representation_under_any_arrival_order(
        a in wire_vector(),
        b in wire_vector(),
        c in wire_vector(),
    ) {
        let mut ab = a.clone();
        ab.observe(&b);
        let mut ba = b.clone();
        ba.observe(&a);
        prop_assert_eq!(&ab, &ba);
        prop_assert_eq!(serialised(&ab), serialised(&ba));
        for terminal in TERMINALS {
            prop_assert_eq!(ab.get(terminal), a.get(terminal).max(b.get(terminal)));
        }

        let mut ab_then_c = ab.clone();
        ab_then_c.observe(&c);
        let mut bc = b.clone();
        bc.observe(&c);
        let mut a_then_bc = a.clone();
        a_then_bc.observe(&bc);
        prop_assert_eq!(&ab_then_c, &a_then_bc);
        prop_assert_eq!(serialised(&ab_then_c), serialised(&a_then_bc));

        let mut aa = a.clone();
        aa.observe(&a.clone());
        prop_assert_eq!(&aa, &a);
    }

    /// `compare` is antisymmetric, and `Equal` means the vectors are
    /// the same value — a causally-equal pair must not persist as two
    /// different representations.
    #[test]
    fn compare_is_antisymmetric_and_equal_means_identical(
        a in wire_vector(),
        b in wire_vector(),
    ) {
        let forward = a.compare(&b);
        let backward = b.compare(&a);
        let expected_backward = match forward {
            CausalOrder::Before => CausalOrder::After,
            CausalOrder::After => CausalOrder::Before,
            CausalOrder::Equal => CausalOrder::Equal,
            CausalOrder::Concurrent => CausalOrder::Concurrent,
        };
        prop_assert_eq!(backward, expected_backward);
        prop_assert_eq!(forward == CausalOrder::Equal, a == b);
    }
}
