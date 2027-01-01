//! Tests for the topology wire model's resilient serde — sibling test file
//! per AGENTS.md, wired from `topology_model.rs`.
//!
//! The contract under test: one corrupt coordinate or direction in a stored
//! diagram must not poison the whole topology on load, and an unknown
//! node/port/direction spelling must land in the `Unknown` catch-all (which
//! save-time validation rejects) rather than being silently read as a real
//! value.

// The `float_cmp` assertions here compare against EXACT coordinate
// literals the serde guard writes (0.0) or preserves verbatim (12.5).
// An epsilon would weaken the roundtrip pin; same rationale as
// `popularity_tests.rs`.
#![allow(clippy::float_cmp)]

use super::*;

fn node_json(x: &str, y: &str) -> String {
    format!(r#"{{"id":"store-1","type":"store","name":"Main","x":{x},"y":{y}}}"#)
}

#[test]
fn non_finite_coordinates_serialise_as_zero_not_null() {
    // serde_json writes NaN/Infinity as `null`, which cannot roundtrip back
    // to f64 — one bad canvas coordinate would make the stored diagram
    // unloadable. The guard writes 0.0 instead.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let node = TopologyNodePayload {
            id: "store-1".into(),
            node_type: NodeType::Store,
            name: "Main".into(),
            subtitle: None,
            x: bad,
            y: 12.5,
            tier_requirement: None,
            telemetry_badge: None,
            telemetry_status: None,
            metadata: None,
        };
        let json = serde_json::to_string(&node).unwrap();
        assert!(
            !json.contains("null,\"y\""),
            "x must not serialise as null: {json}"
        );
        let back: TopologyNodePayload = serde_json::from_str(&json).unwrap();
        // Exact bits, not approximate equality: the guard writes literal
        // 0.0 and a finite coordinate must round-trip verbatim.
        assert_eq!(back.x.to_bits(), 0.0f64.to_bits());
        assert_eq!(
            back.y.to_bits(),
            12.5f64.to_bits(),
            "finite coordinates are preserved verbatim"
        );
    }
}

#[test]
fn null_coordinates_load_as_zero_but_a_string_coordinate_is_refused() {
    // A diagram already stored with `null` coordinates (written before the
    // serialise guard, or by the frontend) still loads, at the origin.
    let node: TopologyNodePayload = serde_json::from_str(&node_json("null", "null")).unwrap();
    assert_eq!((node.x, node.y), (0.0, 0.0));

    // Resilience is for null, not for garbage: a string coordinate is a
    // corrupt payload and must refuse rather than guess a position.
    assert!(serde_json::from_str::<TopologyNodePayload>(&node_json("\"left\"", "0")).is_err());
}

#[test]
fn wire_direction_absent_or_null_defaults_but_unknown_stays_unknown() {
    let wire = |direction: Option<&str>| -> TopologyWirePayload {
        let field = direction.map_or(String::default(), |d| format!(r#","direction":{d}"#));
        serde_json::from_str(&format!(
            r#"{{"id":"w1","from_node_id":"a","to_node_id":"b"{field}}}"#
        ))
        .unwrap()
    };
    assert_eq!(wire(None).direction, WireDirection::OneWay);
    assert_eq!(wire(Some("null")).direction, WireDirection::OneWay);
    assert_eq!(wire(Some("\"two-way\"")).direction, WireDirection::TwoWay);
    assert_eq!(wire(Some("\"reverse\"")).direction, WireDirection::Reverse);
    // An unrecognised spelling is NOT the default: it lands in the catch-all
    // so save-time validation can reject it instead of silently rewiring.
    assert_eq!(wire(Some("\"sideways\"")).direction, WireDirection::Unknown);
    assert_eq!(default_direction(), WireDirection::OneWay);
}

#[test]
fn unknown_node_and_port_spellings_land_in_the_catch_all_and_match_nothing() {
    assert_eq!(NodeType::from("store"), NodeType::Store);
    assert_eq!(NodeType::from("workspace"), NodeType::Workspace);
    assert_eq!(NodeType::from("warehouse"), NodeType::Warehouse);
    assert_eq!(NodeType::from("hardware"), NodeType::Hardware);
    assert_eq!(NodeType::from("spaceship"), NodeType::Unknown);
    assert_eq!(NodeType::Store, "store");
    assert_ne!(NodeType::Store, "workspace");
    // The catch-all equals no spelling — not even its own name — so a
    // comparison against a known kind can never pass for a corrupt node.
    assert_ne!(NodeType::Unknown, "unknown");
    assert_ne!(NodeType::Unknown, "store");

    assert_eq!(PortName::from("top"), PortName::Top);
    assert_eq!(PortName::from("right"), PortName::Right);
    assert_eq!(PortName::from("bottom"), PortName::Bottom);
    assert_eq!(PortName::from("left"), PortName::Left);
    assert_eq!(PortName::from("middle"), PortName::Unknown);
    assert_eq!(PortName::Left, "left");
    assert_ne!(PortName::Unknown, "unknown");

    assert_eq!(WireDirection::from("one-way"), WireDirection::OneWay);
    assert_eq!(WireDirection::TwoWay, "two-way");
    assert_ne!(WireDirection::Unknown, "unknown");
    // A corrupt stored direction reads Unknown (rejected on save), never
    // a guessed flow: guessing one-way would silently reverse a wire.
    assert_eq!(WireDirection::from("sideways"), WireDirection::Unknown);
    assert_eq!(WireDirection::from(""), WireDirection::Unknown);
    assert_eq!(WireDirection::from("ONE-WAY"), WireDirection::Unknown);

    // The same catch-all applies on the wire, not just via `From`.
    let node: TopologyNodePayload =
        serde_json::from_str(r#"{"id":"n1","type":"spaceship","name":"?","x":0,"y":0}"#).unwrap();
    assert_eq!(node.node_type, NodeType::Unknown);
}

#[test]
fn every_variant_equals_exactly_its_own_wire_spelling() {
    // The `PartialEq<&str>` impls are a second spelling table beside
    // `From<&str>` and the serde renames; a drift in any one of them
    // (e.g. "two_way") would make a stored diagram compare unequal to
    // the kind it names. Each variant must equal its own spelling and
    // no other variant's, and the catch-all must equal none at all.
    let nodes = [
        (NodeType::Store, "store"),
        (NodeType::Workspace, "workspace"),
        (NodeType::Warehouse, "warehouse"),
        (NodeType::Hardware, "hardware"),
    ];
    for (variant, spelling) in &nodes {
        assert_eq!(*variant, *spelling, "{variant:?} must equal {spelling:?}");
        for (_, other) in &nodes {
            if other != spelling {
                assert_ne!(*variant, *other, "{variant:?} must not equal {other:?}");
            }
        }
        assert_ne!(NodeType::Unknown, *spelling);
        assert_eq!(NodeType::from(*spelling), *variant);
    }

    let directions = [
        (WireDirection::OneWay, "one-way"),
        (WireDirection::TwoWay, "two-way"),
        (WireDirection::Reverse, "reverse"),
    ];
    for (variant, spelling) in &directions {
        assert_eq!(*variant, *spelling, "{variant:?} must equal {spelling:?}");
        for (_, other) in &directions {
            if other != spelling {
                assert_ne!(*variant, *other, "{variant:?} must not equal {other:?}");
            }
        }
        assert_ne!(WireDirection::Unknown, *spelling);
        assert_eq!(WireDirection::from(*spelling), *variant);
    }

    let ports = [
        (PortName::Top, "top"),
        (PortName::Right, "right"),
        (PortName::Bottom, "bottom"),
        (PortName::Left, "left"),
    ];
    for (variant, spelling) in &ports {
        assert_eq!(*variant, *spelling, "{variant:?} must equal {spelling:?}");
        for (_, other) in &ports {
            if other != spelling {
                assert_ne!(*variant, *other, "{variant:?} must not equal {other:?}");
            }
        }
        assert_ne!(PortName::Unknown, *spelling);
        assert_eq!(PortName::from(*spelling), *variant);
    }
}
