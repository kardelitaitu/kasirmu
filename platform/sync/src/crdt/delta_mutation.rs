//! Typed, idempotent delta-merge contract for stock movements.
/*
last audited 2026-09-13 by Agent 1 (sync-conflict work order)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: the merge is keyed on `movement_id`, which is the property the
current blob merge in `conflict.rs` lacks — without it a redelivered item
applies its delta twice. Dedupe keeps the FIRST occurrence and the result is
sorted by (clock, movement_id) so the applied order is identical on every
replica. `total_quantity` saturates: an overflowing sum is reported as
i64::MAX/MIN rather than wrapping into a plausible wrong number. Payload
parsing fails closed — a delta missing any required field is an error, never a
silently zeroed delta.
next: none | perf: N/A
FIXED 2026-12-30: dedupe kept the FIRST occurrence, so a divergent copy of a
movement (same movement_id, different content) resolved to whichever side
arrived first and replicas merging the same pair in opposite orders applied
different quantities. The winner is now the canonical copy under a total
content order, divergent ids are reported separately from benign replays,
and the applied sort is total over every field (identity-less deltas sharing
a clock previously ordered by input side).
NOT ADOPTED 2026-10-04, and the reason changed: the crdt_delta blob was NOT retired - instead the blob was made safe (dedupe, idempotence, null-side skip, self-merge collapse: 5ac248e75..36127a9c4) and the appliers were routed through appliers::envelope_deltas. This typed merge is still the better shape, but swapping it in is a redesign of the four queue arms, not a pending cleanup.
*/
//!
//! This module **describes** the merge contract. It does not replace
//! `resolve_stock_crdt` in [`crate::conflict`], which is consumed in four
//! places in [`crate::queue`] and must keep working unchanged. Migrating the
//! daemon off the `{"local", "remote", "merge_type"}` blob onto this type is
//! separate work.
//!
//! Money and counts are `i64` minor units throughout. There is no float in
//! this module and there must never be one.

use std::collections::{BTreeMap, BTreeSet};

use foundation::identity::classify_identity;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::lamport::LamportClock;

/// A single immutable stock movement.
///
/// Two deltas with the same `movement_id` are the *same* movement, not two
/// movements — replaying one must not apply twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeltaMutation {
    /// Stable identity of the movement. The idempotency key.
    pub movement_id: String,
    /// Product the movement applies to.
    pub sku: String,
    /// Signed quantity in minor units. Negative reduces stock.
    pub quantity: i64,
    /// Terminal that originated the movement.
    pub terminal_id: String,
    /// Logical timestamp used to order application.
    pub clock: LamportClock,
}

#[derive(Deserialize)]
struct DeltaMutationWire {
    movement_id: String,
    sku: String,
    quantity: i64,
    terminal_id: String,
    clock: LamportClock,
}

impl<'de> Deserialize<'de> for DeltaMutation {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = DeltaMutationWire::deserialize(deserializer)?;
        for (field, identity) in [
            ("movement_id", wire.movement_id.as_str()),
            ("sku", wire.sku.as_str()),
        ] {
            if identity.trim().is_empty() {
                return Err(serde::de::Error::custom(format!(
                    "{field} must not be empty"
                )));
            }
        }
        classify_identity(&wire.terminal_id)
            .map_err(|_| serde::de::Error::custom("terminal_id is malformed"))?;
        if wire.terminal_id != wire.clock.terminal_id() {
            return Err(serde::de::Error::custom(
                "terminal_id does not match clock.terminal_id",
            ));
        }
        Ok(Self {
            movement_id: wire.movement_id,
            sku: wire.sku,
            quantity: wire.quantity,
            terminal_id: wire.terminal_id,
            clock: wire.clock,
        })
    }
}

impl DeltaMutation {
    /// Build a delta from its parts.
    pub fn new(
        movement_id: impl Into<String>,
        sku: impl Into<String>,
        quantity: i64,
        terminal_id: impl Into<String>,
        clock: LamportClock,
    ) -> Self {
        let terminal_id = terminal_id.into();
        assert!(
            classify_identity(&terminal_id).is_ok(),
            "delta terminal identity must be valid"
        );
        assert_eq!(
            terminal_id,
            clock.terminal_id(),
            "delta terminal identity must match its clock"
        );
        Self {
            movement_id: movement_id.into(),
            sku: sku.into(),
            quantity,
            terminal_id,
            clock,
        }
    }

    /// Serialise to a JSON value.
    pub fn to_json(&self) -> Result<Value, DeltaError> {
        serde_json::to_value(self).map_err(DeltaError::from)
    }

    /// Parse from a JSON value.
    ///
    /// Fails closed: a payload missing `movement_id`, `sku`, `quantity`,
    /// `terminal_id` or `clock` is rejected rather than defaulted, because a
    /// defaulted delta would apply a wrong quantity to the wrong product.
    /// An empty `movement_id`, `sku`, or `terminal_id` is likewise rejected: the producer
    /// always mints all three, and an empty identity cannot safely participate in
    /// merge ordering or deduplication.
    /// Unknown extra fields are ignored, so a newer peer can extend the
    /// payload without breaking an older reader.
    pub fn try_from_json(value: &Value) -> Result<Self, DeltaError> {
        let delta: Self = serde_json::from_value(value.clone())?;
        for (field, identity) in [
            ("movement_id", delta.movement_id.as_str()),
            ("sku", delta.sku.as_str()),
            ("terminal_id", delta.terminal_id.as_str()),
            ("clock.terminal_id", delta.clock.terminal_id()),
        ] {
            if identity.trim().is_empty() {
                return Err(DeltaError::EmptyIdentity(field));
            }
            if field == "terminal_id" && classify_identity(identity).is_err() {
                return Err(DeltaError::MalformedIdentity(field));
            }
        }
        if delta.terminal_id != delta.clock.terminal_id() {
            return Err(DeltaError::TerminalClockMismatch);
        }
        Ok(delta)
    }
}

/// The result of merging two sets of deltas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeOutcome {
    /// Deltas to apply, deduplicated, in a deterministic order.
    pub applied: Vec<DeltaMutation>,
    /// `movement_id`s that arrived more than once — the replays that were
    /// collapsed. Recorded so callers can log or audit them.
    pub duplicates: Vec<String>,
    /// `movement_id`s whose copies DISAGREED in content — divergence,
    /// not replay. The applied copy is the canonical one (see
    /// [`merge_deltas`]) so replicas converge, but the disagreement is
    /// reported here rather than silently absorbed: a caller that can
    /// quarantine or audit should treat these ids as suspect. A subset
    /// of `duplicates`, in the same sorted order.
    pub divergent: Vec<String>,
    /// Exact sum of [`DeltaMutation::quantity`] over `applied`,
    /// clamped to the i64 range once at the end.
    pub total_quantity: i64,
}

impl MergeOutcome {
    /// Whether every incoming delta was unique.
    pub fn had_replays(&self) -> bool {
        !self.duplicates.is_empty()
    }
}

/// A delta payload could not be parsed.
#[derive(Debug, Error)]
pub enum DeltaError {
    /// Required field missing or of the wrong type.
    #[error("invalid delta payload: {0}")]
    InvalidPayload(#[from] serde_json::Error),
    /// An identity field (`movement_id`, `sku`) was empty.
    #[error("invalid delta payload: {0} must not be empty")]
    EmptyIdentity(&'static str),
    /// An identity contains whitespace or control characters.
    #[error("invalid delta payload: {0} is malformed")]
    MalformedIdentity(&'static str),
    /// The delta and its Lamport clock name different terminals.
    #[error("invalid delta payload: terminal_id does not match clock.terminal_id")]
    TerminalClockMismatch,
}

/// Merge local and remote deltas into one deterministic, idempotent set.
///
/// Both sides' deltas are preserved — this matches the existing behaviour in
/// [`crate::queue`], which applies the local and remote halves of a
/// `crdt_delta` payload instead of picking a winner. What this adds is
/// **idempotency**: a `movement_id` present on both sides (or twice on one)
/// yields a single delta.
///
/// Copies of one `movement_id` that disagree in content are divergence,
/// not replay. Keeping the first occurrence made the outcome depend on
/// arrival order — replicas merging the same pair in opposite orders
/// applied different quantities. The surviving copy is therefore the
/// canonical one under a total content order (`clock`, then `sku`,
/// `quantity`, `terminal_id`), identical on every replica, and the id
/// is reported in [`MergeOutcome::divergent`] so the disagreement is
/// visible instead of silently absorbed.
///
/// The result is sorted by `(clock, movement_id, sku, quantity,
/// terminal_id)` — total over every field, so identity-less deltas
/// sharing a clock also order identically on every replica regardless
/// of arrival order.
pub fn merge_deltas(local: &[DeltaMutation], remote: &[DeltaMutation]) -> MergeOutcome {
    let mut winners: BTreeMap<String, DeltaMutation> = BTreeMap::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut divergent: BTreeSet<String> = BTreeSet::new();
    // An empty movement id names no movement, so there is no identity to
    // dedupe on: collapsing distinct empty-id movements into one would
    // silently drop stock facts. They are kept individually (parsing
    // rejects them; this covers directly constructed deltas).
    let mut anonymous: Vec<DeltaMutation> = Vec::new();

    for delta in local.iter().chain(remote.iter()) {
        if delta.movement_id.trim().is_empty() {
            anonymous.push(delta.clone());
            continue;
        }
        *counts.entry(delta.movement_id.clone()).or_insert(0) += 1;
        match winners.get_mut(&delta.movement_id) {
            None => {
                winners.insert(delta.movement_id.clone(), delta.clone());
            }
            Some(winner) => {
                if winner != delta {
                    // Divergence, not replay: report it, and keep the
                    // canonical copy so the outcome cannot depend on
                    // which side arrived first.
                    divergent.insert(delta.movement_id.clone());
                    if canonical_key(delta) < canonical_key(winner) {
                        *winner = delta.clone();
                    }
                }
            }
        }
    }

    let mut applied: Vec<DeltaMutation> = winners.into_values().collect();
    applied.extend(anonymous);
    // Total over every field: identity-less deltas share the empty
    // movement_id, so (clock, movement_id) alone left their order to
    // input side via sort stability.
    applied.sort_by(|a, b| {
        a.clock
            .cmp(&b.clock)
            .then_with(|| a.movement_id.cmp(&b.movement_id))
            .then_with(|| a.sku.cmp(&b.sku))
            .then_with(|| a.quantity.cmp(&b.quantity))
            .then_with(|| a.terminal_id.cmp(&b.terminal_id))
    });

    let duplicates = counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(movement_id, _)| movement_id)
        .collect();

    // Sum exactly in i128 and clamp once: a saturating i64 fold makes the
    // total depend on where saturation happened (MAX + MAX − MAX folded
    // saturatingly reads 0; the movements sum to MAX). No in-memory delta
    // count can overflow i128.
    let exact_total = applied.iter().fold(0_i128, |acc, delta| {
        acc.saturating_add(i128::from(delta.quantity))
    });
    let total_quantity = exact_total.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;

    MergeOutcome {
        applied,
        duplicates,
        divergent: divergent.into_iter().collect(),
        total_quantity,
    }
}

/// The total content order that picks the surviving copy of a movement:
/// earliest clock first, then sku, quantity and terminal. Every field
/// that can differ between copies participates, so two distinct copies
/// never tie and every replica picks the same one.
fn canonical_key(delta: &DeltaMutation) -> (LamportClock, &str, i64, &str) {
    (
        delta.clock.clone(),
        delta.sku.as_str(),
        delta.quantity,
        delta.terminal_id.as_str(),
    )
}

#[cfg(test)]
#[path = "delta_mutation_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "delta_mutation_proptests.rs"]
mod proptests;
