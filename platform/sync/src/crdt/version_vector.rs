//! Version vector — the part of causality a Lamport clock cannot express.
/*
last audited 2026-09-13 by Agent 1 (sync-conflict work order)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: pointwise-max `observe` is commutative, associative and idempotent,
so replicas converge regardless of arrival order — this is the property the
merge relies on; `compare` is the standard four-way classification and treats
a missing terminal as counter 0, which makes an unseen peer correctly
concurrent with (not dominated by) a vector that has never heard of it.
next: none | perf: O(terminals)
CONSUMED 2026-10-04: apps/cloud-server/src/conflict_resolution.rs imports CausalOrder/VersionVector and matches all four orderings; apps/cloud-server/src/sync_store/conflicts.rs calls observe/compare. The detector this note awaited exists.
*/
//!
//! A [`crate::crdt::LamportClock`] yields a total order but cannot tell
//! "concurrent" from "ordered": two independent events still get ordered
//! timestamps. This type answers that question exactly, by keeping one counter
//! per terminal instead of a single global one.
//!
//! For every pair of vectors exactly one of these holds: `Before`, `After`,
//! `Equal`, or `Concurrent`.

use std::collections::BTreeMap;

use foundation::identity::classify_identity;
use serde::{Deserialize, Serialize};

use super::lamport::Counter;

/// The result of comparing two version vectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CausalOrder {
    /// `self` is strictly dominated by `other`: `other` has seen everything
    /// `self` has, and more. Safe to apply `other` with no conflict.
    Before,
    /// `self` strictly dominates `other`: the incoming mutation is stale.
    After,
    /// The two vectors are identical — the same state, not a coincidence.
    Equal,
    /// Neither dominates: the two diverged concurrently. This is the case that
    /// must be flagged for review rather than silently resolved.
    Concurrent,
}

/// One logical counter per terminal.
///
/// A terminal that has never been observed is absent from the map and reads as
/// counter `0`; this keeps the representation compact without changing any
/// comparison result.
///
/// The map is `flatten`ed, so the wire shape is a bare `{terminal: counter}`
/// object — NOT `{"counters": {...}}`. That shape is load-bearing across a
/// crate boundary: `push_stamp::stamp_payload` writes `_vector` as a bare map,
/// and the server's `extract_vector` deserializes it straight into this type.
/// When the two disagreed, every stamped payload parsed as `None`, the
/// detector skipped every item, and the whole feature silently detected
/// nothing — a failure no unit test could see, because each side's tests used
/// its own shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VersionVector {
    #[serde(flatten)]
    counters: BTreeMap<String, Counter>,
}

/// Deserialisation normalises zero counters away. A missing terminal
/// already reads as 0, so an explicit `{"a":0}` entry (a stamp minted
/// before the first tick, a relayed peer vector) is causally absent;
/// retaining it made two causally identical vectors persist as
/// different representations, with different terminal-key sets for
/// the cloud LWW tie-break to read — a no-event entry could flip
/// the winner. Normalising at the boundary keeps equality,
/// serialisation, `is_empty` and `compare` in agreement.
impl<'de> Deserialize<'de> for VersionVector {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let counters = BTreeMap::<String, Counter>::deserialize(deserializer)?;
        let mut normalized = BTreeMap::new();
        for (terminal_id, counter) in counters {
            if terminal_id.trim().is_empty() {
                return Err(serde::de::Error::custom(
                    "version vector terminal identity must not be blank",
                ));
            }
            if terminal_id.chars().any(char::is_control) {
                return Err(serde::de::Error::custom(
                    "version vector terminal identity must not contain control characters",
                ));
            }
            if terminal_id.chars().any(char::is_whitespace) {
                return Err(serde::de::Error::custom(
                    "version vector terminal identity must not contain whitespace",
                ));
            }
            if counter > 0 {
                normalized.insert(terminal_id, counter);
            }
        }
        Ok(Self {
            counters: normalized,
        })
    }
}

impl VersionVector {
    /// An empty vector — no terminal observed, nothing happened yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The counter recorded for `terminal_id` (`0` if never observed).
    pub fn get(&self, terminal_id: &str) -> Counter {
        self.counters.get(terminal_id).copied().unwrap_or(0)
    }

    /// Number of terminals tracked.
    pub fn len(&self) -> usize {
        self.counters.len()
    }

    /// Whether any terminal has been observed.
    pub fn is_empty(&self) -> bool {
        self.counters.is_empty()
    }

    /// Advance `terminal_id`'s own counter by one and return the new value.
    ///
    /// Saturates at [`Counter::MAX`].
    pub fn tick(&mut self, terminal_id: &str) -> Counter {
        assert!(
            classify_identity(terminal_id).is_ok(),
            "version vector terminal identity must be valid"
        );
        let entry = self.counters.entry(terminal_id.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    }

    /// Record a remote terminal's counter, keeping the pointwise maximum.
    ///
    /// Never lowers a counter: a replayed or reordered old update cannot pull
    /// the vector backwards.
    pub fn record(&mut self, terminal_id: &str, counter: Counter) {
        assert!(
            classify_identity(terminal_id).is_ok(),
            "version vector terminal identity must be valid"
        );
        // Zero is the absent reading, never a stored entry (see the
        // Deserialize impl): recording it must not mint a terminal
        // key the tie-break can see.
        if counter == 0 {
            return;
        }
        let entry = self.counters.entry(terminal_id.to_owned()).or_insert(0);
        if counter > *entry {
            *entry = counter;
        }
    }

    /// Merge another vector in by pointwise maximum.
    ///
    /// Commutative, associative and idempotent, so arrival order is irrelevant
    /// and applying the same remote state twice changes nothing.
    pub fn observe(&mut self, other: &Self) {
        for (terminal_id, counter) in &other.counters {
            self.record(terminal_id, *counter);
        }
    }

    /// Classify `self` against `other`.
    pub fn compare(&self, other: &Self) -> CausalOrder {
        let mut self_greater = false;
        let mut other_greater = false;

        // Walk the union of keys; a missing key reads as 0 on both sides.
        let keys: std::collections::BTreeSet<&String> =
            self.counters.keys().chain(other.counters.keys()).collect();

        for key in keys {
            match self.get(key).cmp(&other.get(key)) {
                std::cmp::Ordering::Greater => self_greater = true,
                std::cmp::Ordering::Less => other_greater = true,
                std::cmp::Ordering::Equal => {}
            }
        }

        match (self_greater, other_greater) {
            (true, false) => CausalOrder::After,
            (false, true) => CausalOrder::Before,
            (false, false) => CausalOrder::Equal,
            (true, true) => CausalOrder::Concurrent,
        }
    }

    /// Iterate the tracked `(terminal_id, counter)` pairs in terminal order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Counter)> {
        self.counters.iter().map(|(t, c)| (t.as_str(), c))
    }
}

#[cfg(test)]
#[path = "version_vector_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "version_vector_proptests.rs"]
mod proptests;
