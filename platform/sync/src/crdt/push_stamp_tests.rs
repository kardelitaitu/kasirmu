//! Tests for [`super::stamp_payload`].

use serde_json::Value;

use super::{TERMINAL_FIELD, VECTOR_FIELD, is_stamped, stamp_payload};

fn fields(payload: &str) -> Value {
    serde_json::from_str(payload).expect("object payload")
}

#[test]
fn malformed_terminal_identity_leaves_payload_unstamped() {
    let payload = r#"{"sku":"SKU-A"}"#;
    for terminal in ["", "   ", "term id", "term\t id", "term\u{7}id"] {
        assert_eq!(stamp_payload(payload, terminal, 3), payload, "{terminal:?}");
    }
}

#[test]
fn stamping_adds_both_fields_and_keeps_the_originals() {
    let payload = r#"{"sku":"SKU-A","delta":-2}"#;

    let stamped = stamp_payload(payload, "terminal-7", 12);
    let value = fields(&stamped);

    assert_eq!(value["sku"], "SKU-A");
    assert_eq!(value["delta"], -2, "existing keys must survive");
    assert_eq!(value[TERMINAL_FIELD], "terminal-7");
    assert_eq!(value[VECTOR_FIELD]["terminal-7"], 12);
}

#[test]
fn the_vector_carries_only_this_terminals_counter() {
    // A single-entry vector is the correct shape for a sender: it says what
    // THIS terminal has seen, and the server merges it pointwise.
    let value = fields(&stamp_payload("{}", "t1", 5));
    let map = value[VECTOR_FIELD].as_object().expect("vector object");

    assert_eq!(map.len(), 1);
    assert_eq!(map["t1"], 5);
}

#[test]
fn a_counter_advances_across_stamps() {
    let first = fields(&stamp_payload("{}", "t1", 1));
    let second = fields(&stamp_payload("{}", "t1", 2));

    assert!(
        second[VECTOR_FIELD]["t1"].as_u64().expect("counter")
            > first[VECTOR_FIELD]["t1"].as_u64().expect("counter")
    );
}

#[test]
fn an_unparseable_payload_is_returned_unchanged() {
    // Rewriting it would change the wire shape the server parses.
    assert_eq!(stamp_payload("not json", "t1", 1), "not json");
    assert_eq!(stamp_payload("", "t1", 1), "");
}

#[test]
fn a_non_object_payload_is_returned_unchanged() {
    let payload = r#"[1,2,3]"#;
    assert_eq!(stamp_payload(payload, "t1", 1), payload);
    assert_eq!(stamp_payload(r#""a string""#, "t1", 1), r#""a string""#);
}

#[test]
fn an_empty_object_is_stamped() {
    let value = fields(&stamp_payload("{}", "t1", 3));
    assert_eq!(value[TERMINAL_FIELD], "t1");
    assert_eq!(value[VECTOR_FIELD]["t1"], 3);
}

#[test]
fn restamping_overwrites_rather_than_adding_a_second_vector() {
    let once = stamp_payload("{}", "t1", 1);
    let twice = stamp_payload(&once, "t1", 2);

    let value = fields(&twice);
    assert_eq!(value[VECTOR_FIELD]["t1"], 2, "latest counter wins");
}

#[test]
fn a_stamped_payload_is_recognised_as_stamped() {
    assert!(is_stamped(&stamp_payload("{}", "t1", 1)));
    assert!(!is_stamped("{}"));
    assert!(!is_stamped("not json"));
}

/// Re-stamping must never destroy causality: a payload that already
/// carries a vector (a relayed peer item, a retry) keeps every
/// terminal's entry, and this terminal's counter is the pointwise
/// maximum — stamping with a lower counter (a restarted terminal
/// whose persisted counter was lost) must not regress the vector
/// the server already saw, or the detector reads the push as
/// dominated and skips it. Well-formed entries survive even when a
/// sibling entry is malformed; a wholly malformed vector is
/// replaced, since the server's extractor rejects it anyway.
#[test]
fn restamping_never_regresses_or_drops_other_terminals() {
    let payload = r#"{"_vector":{"t1":100,"t2":7},"_terminal":"t1","x":1}"#;
    let value = fields(&stamp_payload(payload, "t1", 5));
    assert_eq!(value[VECTOR_FIELD]["t1"], 100, "counter must not regress");
    assert_eq!(value[VECTOR_FIELD]["t2"], 7, "peer entry must survive");
    assert_eq!(value["x"], 1);

    let value = fields(&stamp_payload(payload, "t2", 9));
    assert_eq!(value[VECTOR_FIELD]["t1"], 100);
    assert_eq!(value[VECTOR_FIELD]["t2"], 9, "advancing counter wins");

    let value = fields(&stamp_payload(
        r#"{"_vector":{"t1":"garbage","t2":7},"x":1}"#,
        "t1",
        5,
    ));
    assert_eq!(value[VECTOR_FIELD]["t1"], 5);
    assert_eq!(value[VECTOR_FIELD]["t2"], 7, "well-formed sibling survives");

    let value = fields(&stamp_payload(r#"{"_vector":"garbage","x":1}"#, "t1", 5));
    assert_eq!(value[VECTOR_FIELD]["t1"], 5);
    assert_eq!(value[VECTOR_FIELD].as_object().unwrap().len(), 1);
}

/// `is_stamped` answers "does this payload carry a usable vector",
/// not "is the key present": a null, string, empty, or
/// malformed-counter vector is exactly what the server's extractor
/// rejects, so reporting it as stamped would hide a peer that
/// predates (or garbles) vector support.
#[test]
fn malformed_terminal_keys_are_not_usable_stamps() {
    for payload in [
        r#"{"_vector":{"term id":7}}"#,
        r#"{"_vector":{"term\t id":7}}"#,
        r#"{"_vector":{"term\u0007id":7}}"#,
    ] {
        assert!(!is_stamped(payload), "{payload} must not be a usable stamp");
        let stamped = fields(&stamp_payload(payload, "t1", 5));
        assert_eq!(stamped[VECTOR_FIELD].as_object().unwrap().len(), 1);
        assert_eq!(stamped[VECTOR_FIELD]["t1"], 5);
    }
}

#[test]
fn is_stamped_requires_a_well_formed_vector() {
    for payload in [
        r#"{"_vector":null}"#,
        r#"{"_vector":"x"}"#,
        r#"{"_vector":{}}"#,
        r#"{"_vector":{"a":"5"}}"#,
        r#"{"_vector":{"a":1.5}}"#,
        r#"{"_vector":{"a":-1}}"#,
        r#"{"_vector":{"a":null}}"#,
        r#"{"_vector":{"a":18446744073709551616}}"#,
        "{}",
        "not json",
    ] {
        assert!(!is_stamped(payload), "{payload} is not a usable stamp");
    }
    assert!(is_stamped(r#"{"_vector":{"a":5}}"#));
    assert!(is_stamped(r#"{"_vector":{"a":18446744073709551615}}"#));
    assert!(is_stamped(&stamp_payload("{}", "t1", u64::MAX)));
}

/// Ceiling counters survive stamping exactly: stamping at
/// u64::MAX writes MAX (never a wrapped small value), and
/// re-stamping a payload whose entries already sit at MAX with a
/// small counter keeps MAX for this terminal and its peer — the
/// pointwise maximum, not the latest write.
#[test]
fn stamping_at_the_ceiling_never_wraps_or_regresses() {
    let value = fields(&stamp_payload("{}", "t1", u64::MAX));
    assert_eq!(value[VECTOR_FIELD]["t1"].as_u64(), Some(u64::MAX));

    let payload = r#"{"_vector":{"t1":18446744073709551615,"t2":18446744073709551615},"x":1}"#;
    let value = fields(&stamp_payload(payload, "t1", 1));
    assert_eq!(value[VECTOR_FIELD]["t1"].as_u64(), Some(u64::MAX));
    assert_eq!(value[VECTOR_FIELD]["t2"].as_u64(), Some(u64::MAX));
}

/// Zero is the absent reading, not an event: `VersionVector`
/// normalises `{"a":0}` away at deserialisation (SYNC-VECTOR-ZERO-
/// ENTRY-01), so a stamp that emits or preserves a zero entry mints
/// a vector the server reads as empty while `is_stamped` reports it
/// usable — causally identical payloads then take different paths
/// through the detector (Some(empty) vs unstamped/None). Stamping
/// must emit the canonical form: no zero entries, ever, and
/// `is_stamped` must agree with the normalised reading.
#[test]
fn zero_counters_are_absent_not_a_usable_stamp() {
    // Stamping at counter 0 records no event for this terminal.
    let value = fields(&stamp_payload("{}", "t1", 0));
    assert_eq!(
        value[VECTOR_FIELD].as_object().unwrap().len(),
        0,
        "a zero counter must not mint a terminal entry"
    );
    assert!(!is_stamped(&stamp_payload("{}", "t1", 0)));

    // A relayed zero entry is dropped; positive peers survive.
    let payload = r#"{"_vector":{"t1":0,"t2":7},"x":1}"#;
    let value = fields(&stamp_payload(payload, "t3", 0));
    assert_eq!(value[VECTOR_FIELD].as_object().unwrap().len(), 1);
    assert_eq!(value[VECTOR_FIELD]["t2"], 7);
    assert!(is_stamped(&stamp_payload(payload, "t3", 0)));

    // The reader agrees: an all-zero vector is not a usable stamp,
    // a mixed one is (its positive entries are real events).
    assert!(!is_stamped(r#"{"_vector":{"a":0}}"#));
    assert!(is_stamped(r#"{"_vector":{"a":0,"b":1}}"#));
}
