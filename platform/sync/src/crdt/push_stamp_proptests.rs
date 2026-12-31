//! Property-based tests for [`super::stamp_payload`] sequences.
//!
//! `push_stamp_tests.rs` samples single re-stamps. In production a
//! payload is stamped repeatedly: the original push, retries after a
//! rejected attempt, a relay through a peer, and a re-push from a
//! restarted terminal whose persisted counter was lost and therefore
//! stamps *below* what the server already saw. The server's conflict
//! detector compares the carried vector against what it holds, so at
//! no step may an entry regress or disappear — a regressed vector
//! reads as dominated and the push is skipped, silently losing the
//! mutation. Whatever order (or duplication) the stamps arrive in,
//! the final vector must be the pointwise maximum of the initial
//! well-formed entries and every stamp: convergence, not last-write.
//! The emitted form is canonical — zero is the absent reading
//! (`VersionVector` normalises it away), so no zero entry is ever
//! emitted or preserved, and `is_stamped` agrees with the
//! normalised reading at every step.
//!
//! Wired from `push_stamp.rs` via
//! `#[cfg(test)] #[path = "push_stamp_proptests.rs"] mod proptests;`.

use std::collections::BTreeMap;

use proptest::prelude::*;
use serde_json::Value;

use super::{TERMINAL_FIELD, VECTOR_FIELD, is_stamped, stamp_payload};

const TERMINALS: [&str; 4] = ["a", "b", "c", "d"];

/// Counters stay tiny so regressions, ties and zeros are common; the
/// saturation ceiling is sampled too, since a wrapped MAX would
/// regress below every real counter.
fn counter() -> impl Strategy<Value = u64> {
    prop_oneof![
        8 => 0u64..=8,
        1 => Just(u64::MAX),
        1 => (u64::MAX - 1)..=u64::MAX,
    ]
}

fn stamps() -> impl Strategy<Value = Vec<(usize, u64)>> {
    prop::collection::vec((0usize..TERMINALS.len(), counter()), 1..=12)
}

/// The vector a payload carries, as a plain map for comparison.
fn vector_of(payload: &str) -> BTreeMap<String, u64> {
    let value: Value = serde_json::from_str(payload).expect("stamped payload is JSON");
    value[VECTOR_FIELD]
        .as_object()
        .expect("stamped payload carries a vector object")
        .iter()
        .map(|(terminal, counter)| {
            (
                terminal.clone(),
                counter.as_u64().expect("vector counters are u64"),
            )
        })
        .collect()
}

/// Apply `stamps` in order, returning the final payload.
fn apply(initial: &str, stamps: &[(usize, u64)]) -> String {
    let mut payload = initial.to_string();
    for (terminal, counter) in stamps {
        payload = stamp_payload(&payload, TERMINALS[*terminal], *counter);
    }
    payload
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// No stamp in a sequence regresses or drops an entry, the
    /// unrelated payload keys survive every stamp, and the final
    /// vector is the pointwise maximum of the initial entries and
    /// all stamps. Reversed and duplicated stamp sequences converge
    /// to that same vector (only `_terminal`, the last stamper, may
    /// differ), so retries and relays cannot change the outcome.
    #[test]
    fn stamp_sequences_never_regress_and_converge_to_pointwise_max(
        initial_entries in prop::collection::vec(
            (0usize..TERMINALS.len(), counter()),
            0..=6,
        ),
        stamps in stamps(),
    ) {
        // Build the initial payload the way a relayed item arrives:
        // business keys plus a well-formed vector.
        let initial_vector: BTreeMap<&str, u64> = initial_entries
            .iter()
            .map(|(terminal, counter)| (TERMINALS[*terminal], *counter))
            .collect();
        let initial = serde_json::json!({
            "sku": "SKU-A",
            "delta": -2,
            VECTOR_FIELD: initial_vector,
        })
        .to_string();

        // Expected final vector: pointwise maximum over the initial
        // entries and every stamp, in canonical form — a terminal
        // whose maximum is zero names no event and carries no entry.
        let mut expected: BTreeMap<String, u64> = initial_vector
            .iter()
            .map(|(terminal, counter)| (terminal.to_string(), *counter))
            .collect();
        for (terminal, counter) in &stamps {
            let entry = expected.entry(TERMINALS[*terminal].to_string()).or_insert(0);
            *entry = (*entry).max(*counter);
        }
        expected.retain(|_, counter| *counter > 0);

        // Step through the sequence: monotonic at every step, not
        // only at the end — an intermediate regressed push is the
        // one the server would skip.
        let mut payload = initial.clone();
        let mut previous = vector_of(&payload);
        for (terminal, counter) in &stamps {
            payload = stamp_payload(&payload, TERMINALS[*terminal], *counter);
            let current = vector_of(&payload);
            // Canonical at every step: no zero entry is emitted or
            // preserved, and the reader agrees with the normalised
            // (server-side) reading of the vector just written.
            prop_assert!(
                current.values().all(|counter| *counter > 0),
                "zero entry emitted: {current:?}"
            );
            prop_assert_eq!(is_stamped(&payload), !current.is_empty());
            for (seen, before) in &previous {
                prop_assert_eq!(
                    current.get(seen).copied().unwrap_or(0).max(*before),
                    current.get(seen).copied().unwrap_or(0),
                    "entry for {} regressed or vanished",
                    seen
                );
                // A positive entry is never dropped; a zero entry in
                // the initial payload is absent and may vanish.
                if *before > 0 {
                    prop_assert!(current.contains_key(seen), "entry for {seen} dropped");
                }
            }
            let value: Value =
                serde_json::from_str(&payload).expect("stamped payload is JSON");
            prop_assert_eq!(&value["sku"], "SKU-A");
            prop_assert_eq!(&value["delta"], -2);
            prop_assert_eq!(&value[TERMINAL_FIELD], TERMINALS[*terminal]);
            previous = current;
        }
        prop_assert_eq!(vector_of(&payload), expected.clone());

        // Convergence: arrival order and duplication (retries) do
        // not change the final vector.
        let reversed: Vec<(usize, u64)> = stamps.iter().rev().copied().collect();
        prop_assert_eq!(vector_of(&apply(&initial, &reversed)), expected.clone());
        let duplicated: Vec<(usize, u64)> =
            stamps.iter().chain(stamps.iter()).copied().collect();
        prop_assert_eq!(vector_of(&apply(&initial, &duplicated)), expected);
    }
}
