//! Tests for [`super::VersionVector`].

use super::{CausalOrder, VersionVector};

fn vector(entries: &[(&str, u64)]) -> VersionVector {
    let mut v = VersionVector::new();
    for (terminal, counter) in entries {
        v.record(terminal, *counter);
    }
    v
}

#[test]
fn a_vector_is_equal_to_itself() {
    let v = vector(&[("a", 1), ("b", 2)]);
    assert_eq!(v.compare(&v.clone()), CausalOrder::Equal);
    assert_eq!(v, v.clone());
}

#[test]
fn domination_is_detected_in_both_directions() {
    let older = vector(&[("a", 1), ("b", 2)]);
    let newer = vector(&[("a", 1), ("b", 3)]);

    assert_eq!(older.compare(&newer), CausalOrder::Before);
    assert_eq!(newer.compare(&older), CausalOrder::After);
}

#[test]
fn concurrent_updates_are_detected_not_guessed() {
    // The case a Lamport clock gets wrong: two terminals each advanced only
    // their own counter. A single global counter would order these; the vector
    // correctly reports that neither dominates the other.
    let a = vector(&[("a", 2), ("b", 1)]);
    let b = vector(&[("a", 1), ("b", 2)]);

    assert_eq!(a.compare(&b), CausalOrder::Concurrent);
    assert_eq!(b.compare(&a), CausalOrder::Concurrent);
}

#[test]
fn an_unseen_terminal_is_concurrent_not_dominated() {
    let seen = vector(&[("a", 3)]);
    let unseen = vector(&[("b", 1)]);

    assert_eq!(seen.compare(&unseen), CausalOrder::Concurrent);
    assert_eq!(seen.get("b"), 0, "a missing terminal reads as 0");
}

#[test]
fn observe_takes_the_pointwise_maximum() {
    let mut left = vector(&[("a", 5), ("b", 1)]);
    let right = vector(&[("a", 2), ("b", 9), ("c", 4)]);

    left.observe(&right);

    assert_eq!(left.get("a"), 5, "never lowers a counter");
    assert_eq!(left.get("b"), 9);
    assert_eq!(left.get("c"), 4);
    assert_eq!(left.len(), 3);
}

#[test]
fn observe_converges_regardless_of_arrival_order() {
    let updates = [
        vector(&[("a", 3), ("b", 1)]),
        vector(&[("a", 1), ("b", 7)]),
        vector(&[("c", 2)]),
    ];

    let mut forward = VersionVector::new();
    for u in &updates {
        forward.observe(u);
    }

    let mut backward = VersionVector::new();
    for u in updates.iter().rev() {
        backward.observe(u);
    }

    assert_eq!(forward, backward, "merge must be order-independent");
    assert_eq!(forward.get("a"), 3);
    assert_eq!(forward.get("b"), 7);
    assert_eq!(forward.get("c"), 2);
}

#[test]
fn observe_is_idempotent() {
    let mut v = vector(&[("a", 1)]);
    let remote = vector(&[("a", 4)]);

    v.observe(&remote);
    let once = v.clone();
    v.observe(&remote);
    v.observe(&remote);

    assert_eq!(v, once, "replaying a remote state must change nothing");
}

#[test]
#[should_panic(expected = "version vector terminal identity must be valid")]
fn tick_rejects_malformed_terminal_identity() {
    let mut vector = VersionVector::new();
    vector.tick(" bad");
}

#[test]
#[should_panic(expected = "version vector terminal identity must be valid")]
fn record_rejects_malformed_terminal_identity() {
    let mut vector = VersionVector::new();
    vector.record("bad\tterminal", 1);
}

#[test]
fn tick_advances_only_the_named_terminal() {
    let mut v = VersionVector::new();

    assert_eq!(v.tick("a"), 1);
    assert_eq!(v.tick("a"), 2);
    assert_eq!(v.tick("b"), 1);

    assert_eq!(v.get("a"), 2);
    assert_eq!(v.get("b"), 1);
    assert!(!v.is_empty());
}

#[test]
fn tick_saturates_at_max() {
    let mut v = vector(&[("a", u64::MAX)]);
    assert_eq!(v.tick("a"), u64::MAX);
    assert_eq!(v.get("a"), u64::MAX);
}

#[test]
fn empty_vectors_are_equal() {
    assert_eq!(
        VersionVector::new().compare(&VersionVector::new()),
        CausalOrder::Equal
    );
    assert!(VersionVector::new().is_empty());
}

/// The wire shape is `{"terminal": counter}` — a bare map, not a wrapped
/// `{"counters": {...}}` object.
///
/// This is a cross-crate contract, and it was once broken: `stamp_payload`
/// wrote a bare map while `VersionVector` serialized wrapped, so the server's
/// `extract_vector` returned `None` for every payload the daemon sent and the
/// detector skipped everything. Both sides' unit tests passed, because each
/// only ever exercised its own shape. Pin both directions here.
#[test]
fn serializes_as_a_bare_terminal_to_counter_map() {
    let v = vector(&[("t1", 3), ("t2", 7)]);
    let json = serde_json::to_string(&v).unwrap();
    assert_eq!(json, r#"{"t1":3,"t2":7}"#);

    let back: VersionVector = serde_json::from_str(&json).unwrap();
    assert_eq!(back, v);
    assert_eq!(back.get("t1"), 3);
    assert_eq!(back.get("t2"), 7);
}

/// An empty vector is `{}`, and still round-trips.
#[test]
fn empty_vector_serializes_as_an_empty_object() {
    let v = VersionVector::new();
    assert_eq!(serde_json::to_string(&v).unwrap(), "{}");
    let back: VersionVector = serde_json::from_str("{}").unwrap();
    assert_eq!(back, v);
}

/// Round-trip through the exact shape `stamp_payload` puts on the wire.
///
/// This is the seam, end to end within the crate: stamp, then read back with
/// the same deserializer the server uses.
#[test]
fn round_trips_through_the_stamp_shape() {
    let stamped = super::super::push_stamp::stamp_payload(r#"{"x":1}"#, "t9", 4);
    let value: serde_json::Value = serde_json::from_str(&stamped).unwrap();
    let raw = value.get("_vector").unwrap().clone();

    let v: VersionVector = serde_json::from_value(raw).unwrap();
    assert_eq!(v.get("t9"), 4);
    assert_eq!(v.len(), 1);
}

/// The cloud conflict detector is the consumer of this type, and it is live.
///
/// `apps/cloud-server/src/conflict_resolution.rs` imports `CausalOrder` and
/// `VersionVector` and matches all four orderings;
/// `apps/cloud-server/src/sync_store/conflicts.rs` calls `observe`/`compare`.
/// This test cannot call across the crate boundary, so it pins the part the
/// detector depends on: every ordering the detector matches on is
/// reachable from a real payload, not a vacuous enum arm. If a future change
/// makes `Concurrent` unreachable, the detector's flag-for-review arm would
/// go dead silently - this fails instead.
#[test]
fn every_ordering_consumed_by_the_conflict_detector_is_reachable() {
    let base = vector(&[("a", 1)]);
    let concurrent = vector(&[("b", 1)]);
    let newer = vector(&[("a", 2)]);

    // The four arms apps/cloud-server/src/conflict_resolution.rs matches.
    assert_eq!(base.compare(&concurrent), CausalOrder::Concurrent);
    assert_eq!(base.compare(&newer), CausalOrder::Before);
    assert_eq!(newer.compare(&base), CausalOrder::After);
    assert_eq!(base.compare(&base.clone()), CausalOrder::Equal);
}

#[test]
fn iter_yields_str_references_in_terminal_order() {
    let v = vector(&[("t2", 7), ("t1", 3)]);
    let pairs: Vec<(&str, u64)> = v.iter().map(|(t, c)| (t, *c)).collect();
    assert_eq!(pairs, vec![("t1", 3), ("t2", 7)]);
}

/// A malformed counter fails the WHOLE vector — string, float
/// (including `5.0`), negative, null, boolean, or past u64::MAX —
/// and one bad entry poisons its well-formed siblings. That is the
/// safe direction for the cloud detector: `extract_vector` reads
/// the failure as "no usable vector" and skips, rather than
/// comparing against a half-parsed causality claim. The u64
/// ceiling itself is a legitimate counter.
#[test]
fn blank_terminal_identity_is_rejected() {
    for terminal_id in ["", "   ", "term id", "term\t id", "term\u{7}id"] {
        let raw = serde_json::json!({terminal_id: 1}).to_string();
        let result: Result<VersionVector, _> = serde_json::from_str(&raw);
        assert!(
            result.is_err(),
            "{terminal_id:?} terminal identities must not enter causal state"
        );
    }
}

#[test]
fn malformed_counters_fail_the_whole_vector() {
    for raw in [
        r#"{"a":"5"}"#,
        r#"{"a":1.5}"#,
        r#"{"a":5.0}"#,
        r#"{"a":-1}"#,
        r#"{"a":null}"#,
        r#"{"a":true}"#,
        r#"{"a":18446744073709551616}"#,
        r#"{"a":5,"b":"x"}"#,
        "[]",
        "5",
        r#""a""#,
    ] {
        assert!(
            serde_json::from_str::<VersionVector>(raw).is_err(),
            "{raw} must not parse as a version vector"
        );
    }
    let v: VersionVector = serde_json::from_str(r#"{"a":18446744073709551615}"#).unwrap();
    assert_eq!(v.get("a"), u64::MAX);
}

/// Extremes of the comparison itself: a MAX counter dominates an
/// empty vector, two MAX counters on different terminals are
/// concurrent (neither has seen the other), ticking at MAX
/// saturates in place, and a zero entry is semantically absent —
/// `{"a":0}` compares Equal to `{}` because a missing terminal
/// reads as 0. A duplicated terminal key keeps the last value
/// (JSON map semantics; the producer writes each key once).
#[test]
fn counter_extremes_compare_and_saturate() {
    let mut maxed = vector(&[("a", u64::MAX)]);
    assert_eq!(maxed.compare(&VersionVector::new()), CausalOrder::After);
    assert_eq!(VersionVector::new().compare(&maxed), CausalOrder::Before);
    let other = vector(&[("b", u64::MAX)]);
    assert_eq!(maxed.compare(&other), CausalOrder::Concurrent);
    assert_eq!(maxed.tick("a"), u64::MAX);
    maxed.observe(&other);
    assert_eq!(maxed.get("a"), u64::MAX);
    assert_eq!(maxed.get("b"), u64::MAX);
    // Observing the same state again changes nothing.
    let settled = maxed.clone();
    maxed.observe(&settled.clone());
    assert_eq!(maxed, settled);

    let zero: VersionVector = serde_json::from_str(r#"{"a":0}"#).unwrap();
    assert_eq!(zero.compare(&VersionVector::new()), CausalOrder::Equal);

    let dup: VersionVector = serde_json::from_str(r#"{"a":1,"a":99}"#).unwrap();
    assert_eq!(dup.get("a"), 99);
    let dup: VersionVector = serde_json::from_str(r#"{"a":99,"a":1}"#).unwrap();
    assert_eq!(dup.get("a"), 1);
}
