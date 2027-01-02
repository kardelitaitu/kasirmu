//! Tests for [`super::merge_deltas`] and payload round-tripping.

use serde_json::json;

use super::{DeltaMutation, merge_deltas};
use crate::crdt::lamport::LamportClock;

fn delta(id: &str, sku: &str, qty: i64, counter: u64, terminal: &str) -> DeltaMutation {
    DeltaMutation::new(
        id,
        sku,
        qty,
        terminal,
        LamportClock::with_counter(counter, terminal),
    )
}

#[test]
fn independent_deltas_from_both_sides_survive() {
    let local = vec![delta("m1", "SKU-A", -2, 1, "t1")];
    let remote = vec![delta("m2", "SKU-A", -3, 2, "t2")];

    let outcome = merge_deltas(&local, &remote);

    // The existing "both deltas apply" semantics must be preserved.
    assert_eq!(outcome.applied.len(), 2);
    assert_eq!(outcome.total_quantity, -5);
    assert!(!outcome.had_replays());
}

#[test]
fn a_replayed_movement_applies_once() {
    let local = vec![delta("m1", "SKU-A", -2, 1, "t1")];
    let remote = vec![delta("m1", "SKU-A", -2, 1, "t1")];

    let outcome = merge_deltas(&local, &remote);

    assert_eq!(
        outcome.applied.len(),
        1,
        "the same movement_id must not apply twice"
    );
    assert_eq!(outcome.total_quantity, -2);
    assert_eq!(outcome.duplicates, vec!["m1".to_string()]);
    assert!(
        outcome.divergent.is_empty(),
        "an exact replay is not divergence"
    );
    assert!(outcome.had_replays());
}

#[test]
fn a_duplicate_within_one_side_is_also_collapsed() {
    let local = vec![
        delta("m1", "SKU-A", -2, 1, "t1"),
        delta("m1", "SKU-A", -2, 1, "t1"),
        delta("m2", "SKU-A", -1, 2, "t1"),
    ];

    let outcome = merge_deltas(&local, &[]);

    assert_eq!(outcome.applied.len(), 2);
    assert_eq!(outcome.total_quantity, -3);
    assert_eq!(outcome.duplicates, vec!["m1".to_string()]);
}

#[test]
fn merge_order_is_deterministic_and_clock_ordered() {
    let local = vec![delta("m2", "SKU-A", 1, 9, "t1")];
    let remote = vec![delta("m1", "SKU-A", 1, 3, "t2")];

    let forward = merge_deltas(&local, &remote);
    let reversed = merge_deltas(&remote, &local);

    let ids: Vec<&str> = forward
        .applied
        .iter()
        .map(|d| d.movement_id.as_str())
        .collect();
    assert_eq!(ids, vec!["m1", "m2"], "lower clock applies first");

    assert_eq!(
        forward, reversed,
        "swapping the arguments must not change the result"
    );
}

#[test]
fn same_clock_ties_break_on_movement_id() {
    let a = delta("aaa", "SKU-A", 1, 5, "t1");
    let b = delta("bbb", "SKU-A", 1, 5, "t2");

    let outcome = merge_deltas(&[b], &[a]);
    let ids: Vec<&str> = outcome
        .applied
        .iter()
        .map(|d| d.movement_id.as_str())
        .collect();

    assert_eq!(ids, vec!["aaa", "bbb"]);
}

#[test]
fn total_quantity_saturates_rather_than_wrapping() {
    let local = vec![delta("m1", "SKU-A", i64::MAX, 1, "t1")];
    let remote = vec![delta("m2", "SKU-A", i64::MAX, 2, "t2")];

    let outcome = merge_deltas(&local, &remote);

    assert_eq!(
        outcome.total_quantity,
        i64::MAX,
        "a wrapped total would read as a plausible negative number"
    );
}

#[test]
fn empty_inputs_produce_an_empty_merge() {
    let outcome = merge_deltas(&[], &[]);
    assert_eq!(outcome.applied, [] as [super::DeltaMutation; 0]);
    assert_eq!(outcome.duplicates, [] as [std::string::String; 0]);
    assert_eq!(outcome.total_quantity, 0);
    assert!(!outcome.had_replays());
}

#[test]
fn json_round_trip_preserves_the_delta() {
    let d = delta("m1", "SKU-A", -7, 4, "t9");

    let value = d.to_json().expect("serialize");
    let back = DeltaMutation::try_from_json(&value).expect("deserialize");

    assert_eq!(d, back);
    assert_eq!(back.quantity, -7);
    assert_eq!(back.clock.counter(), 4);
}

#[test]
fn empty_terminal_id_fails_closed() {
    let payload = json!({
        "movement_id": "m1",
        "sku": "SKU-A",
        "quantity": 1,
        "terminal_id": "  ",
        "clock": { "counter": 1, "terminal_id": "t1" }
    });
    assert!(
        DeltaMutation::try_from_json(&payload).is_err(),
        "a delta with an empty terminal_id must be rejected"
    );
}

#[test]
fn empty_clock_terminal_id_fails_closed() {
    let payload = json!({
        "movement_id": "m1",
        "sku": "SKU-A",
        "quantity": 1,
        "terminal_id": "t1",
        "clock": { "counter": 1, "terminal_id": "  " }
    });
    assert!(
        DeltaMutation::try_from_json(&payload).is_err(),
        "a delta with an empty clock terminal_id must be rejected"
    );
}

#[test]
fn a_payload_missing_a_field_fails_closed() {
    // Defaulting would apply a wrong quantity to the wrong product, so this
    // must be an error rather than a delta full of empty strings and zeros.
    let missing_quantity = json!({
        "movement_id": "m1",
        "sku": "SKU-A",
        "terminal_id": "t1",
        "clock": { "counter": 1, "terminal_id": "t1" }
    });

    assert!(
        DeltaMutation::try_from_json(&missing_quantity).is_err(),
        "an incomplete delta must be rejected"
    );
}

#[test]
fn unknown_extra_fields_are_ignored() {
    let payload = json!({
        "movement_id": "m1",
        "sku": "SKU-A",
        "quantity": 3,
        "terminal_id": "t1",
        "clock": { "counter": 1, "terminal_id": "t1" },
        "something_from_a_newer_peer": true
    });

    let d = DeltaMutation::try_from_json(&payload).expect("unknown fields must not break parsing");
    assert_eq!(d.quantity, 3);
}

/// The total is the exact sum, clamped once at the end — not a
/// saturating fold, whose result depends on where saturation
/// happened: MAX + MAX − MAX folded saturatingly reads 0, while
/// the movements actually sum to MAX. Aggregation must not invent
/// or lose quantity at the extremes.
#[test]
fn total_quantity_is_exact_before_clamping() {
    let outcome = merge_deltas(
        &[
            delta("m1", "SKU-A", i64::MAX, 1, "t1"),
            delta("m2", "SKU-A", i64::MAX, 2, "t1"),
        ],
        &[delta("m3", "SKU-A", -i64::MAX, 3, "t1")],
    );
    assert_eq!(outcome.total_quantity, i64::MAX);

    let outcome = merge_deltas(
        &[
            delta("m1", "SKU-A", i64::MIN, 1, "t1"),
            delta("m2", "SKU-A", -1, 2, "t1"),
        ],
        &[delta("m3", "SKU-A", i64::MAX, 3, "t1")],
    );
    assert_eq!(outcome.total_quantity, -2);
}

/// Mistyped fields fail closed, in full: a string, float, null, or
/// out-of-i64 quantity, a negative or string lamport counter, and a
/// numeric movement id are all rejected rather than coerced — a
/// coerced delta applies a wrong quantity to the wrong product.
#[test]
fn malformed_quantity_and_clock_fields_fail_closed() {
    for payload in [
        json!({"movement_id":"m","sku":"A","quantity":"5","terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
        json!({"movement_id":"m","sku":"A","quantity":1.5,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
        json!({"movement_id":"m","sku":"A","quantity":null,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
        json!({"movement_id":7,"sku":"A","quantity":5,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
        json!({"movement_id":"m","sku":"A","quantity":5,"terminal_id":"t","clock":{"counter":-1,"terminal_id":"t"}}),
        json!({"movement_id":"m","sku":"A","quantity":5,"terminal_id":"t","clock":{"counter":"1","terminal_id":"t"}}),
        json!({"movement_id":"m","sku":"A","quantity":5,"terminal_id":"t","clock":{"counter":null,"terminal_id":"t"}}),
    ] {
        assert!(
            DeltaMutation::try_from_json(&payload).is_err(),
            "{payload} must be rejected"
        );
    }
    // Out-of-i64 quantity, spelled in raw JSON (json! would widen it).
    let payload: serde_json::Value = serde_json::from_str(
        r#"{"movement_id":"m","sku":"A","quantity":9223372036854775808,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}"#,
    )
    .unwrap();
    assert!(DeltaMutation::try_from_json(&payload).is_err());
}

/// An empty movement id names no movement. Parsing one fails
/// closed (the producer always mints an id), and merging deltas
/// constructed with empty ids must not collapse distinct movements
/// into one another — the same empty-identity trap the queue
/// appliers refuse. Empty sku likewise fails closed.
#[test]
fn empty_movement_id_is_not_an_identity() {
    for payload in [
        json!({"movement_id":"","sku":"A","quantity":5,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
        json!({"movement_id":"  ","sku":"A","quantity":5,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
        json!({"movement_id":"m","sku":"","quantity":5,"terminal_id":"t","clock":{"counter":1,"terminal_id":"t"}}),
    ] {
        assert!(
            DeltaMutation::try_from_json(&payload).is_err(),
            "{payload} must be rejected"
        );
    }

    let outcome = merge_deltas(
        &[delta("", "SKU-A", 5, 1, "t1")],
        &[delta("", "SKU-A", 7, 2, "t1")],
    );
    assert_eq!(outcome.applied.len(), 2, "distinct movements, both apply");
    assert_eq!(outcome.duplicates, [] as [std::string::String; 0]);
    assert_eq!(outcome.total_quantity, 12);
}

/// Thousands of deltas merged with themselves: each applies once,
/// each replay is reported once, and the total is exact.
#[test]
fn huge_merge_with_itself_applies_each_delta_once() {
    let many: Vec<_> = (0..5_000u64)
        .map(|i| delta(&format!("m{i}"), "SKU-A", 1, i, "t1"))
        .collect();
    let outcome = merge_deltas(&many, &many);
    assert_eq!(outcome.applied.len(), 5_000);
    assert_eq!(outcome.duplicates.len(), 5_000);
    assert_eq!(outcome.total_quantity, 5_000);
    assert!(outcome.had_replays());
}

/// A divergent copy of a movement — same `movement_id`, different
/// quantity — is not a replay. Keeping the first occurrence made the
/// applied quantity depend on arrival order, so two replicas merging
/// the same pair in opposite orders diverged. The canonical copy
/// (earliest clock, then sku/quantity/terminal) must survive from
/// either side, and the id must be reported as divergent so the
/// disagreement is auditable rather than silently absorbed.
#[test]
fn a_divergent_copy_of_a_movement_converges_and_is_reported() {
    let local = vec![delta("m1", "SKU-A", -2, 1, "t1")];
    let remote = vec![delta("m1", "SKU-A", -5, 1, "t2")];

    let forward = merge_deltas(&local, &remote);
    let reversed = merge_deltas(&remote, &local);

    assert_eq!(forward, reversed, "arrival order must not pick the copy");
    assert_eq!(forward.applied.len(), 1);
    assert_eq!(forward.applied[0].quantity, -2, "canonical copy survives");
    assert_eq!(forward.total_quantity, -2);
    assert_eq!(forward.duplicates, vec!["m1".to_string()]);
    assert_eq!(
        forward.divergent,
        vec!["m1".to_string()],
        "divergence is reported, not absorbed as a benign replay"
    );
}

/// Identity-less deltas share the empty movement_id, so a sort keyed
/// only on (clock, movement_id) ordered same-clock anonymous deltas
/// by input side. The applied order must be a function of content.
#[test]
fn identity_less_deltas_order_by_content_not_by_side() {
    let a = delta("", "SKU-A", 5, 1, "t1");
    let b = delta("", "SKU-B", 7, 1, "t1");

    let forward = merge_deltas(std::slice::from_ref(&a), std::slice::from_ref(&b));
    let reversed = merge_deltas(&[b], &[a]);

    assert_eq!(forward, reversed);
    assert_eq!(forward.applied.len(), 2, "both anonymous deltas apply");
    assert_eq!(forward.applied[0].sku, "SKU-A");
}
#[test]
fn delta_wire_rejects_malformed_terminal_id_like_its_clock() {
    for terminal_id in ["term id", "term\tpg", "term\u{7}pg"] {
        let payload = json!({
            "movement_id": "m1",
            "sku": "SKU-A",
            "quantity": 1,
            "terminal_id": terminal_id,
            "clock": { "counter": 1, "terminal_id": "t1" }
        });
        assert!(
            DeltaMutation::try_from_json(&payload).is_err(),
            "malformed terminal identity {terminal_id:?} must be rejected"
        );
    }
}

#[test]
#[should_panic(expected = "delta terminal identity must match its clock")]
fn delta_constructor_rejects_terminal_id_mismatch_with_clock() {
    let delta = delta("m1", "SKU-A", 1, 1, "t1");
    let _ = DeltaMutation::new(
        delta.movement_id,
        delta.sku,
        delta.quantity,
        "t2",
        delta.clock,
    );
}

#[test]
fn delta_wire_rejects_terminal_id_mismatch_with_clock() {
    let payload = json!({
        "movement_id": "m1",
        "sku": "SKU-A",
        "quantity": 1,
        "terminal_id": "t2",
        "clock": { "counter": 1, "terminal_id": "t1" }
    });
    assert!(DeltaMutation::try_from_json(&payload).is_err());
}

#[test]
fn direct_serde_rejects_terminal_id_mismatch_with_clock() {
    let payload = json!({
        "movement_id": "m1",
        "sku": "SKU-A",
        "quantity": 1,
        "terminal_id": "t2",
        "clock": { "counter": 1, "terminal_id": "t1" }
    });
    assert!(serde_json::from_value::<DeltaMutation>(payload).is_err());
}
