//! Nested-payload oracles for the `lan_parse` fuzz target.
//!
//! Split out of `lan_parse.rs` (per-file size gate): the nested
//! verdict adjudication (`items` / `batch` / `table` against their
//! struct schemas, duplicate-preserving raw tree included) and the
//! nested first-serialisation fidelity checks live here; the
//! top-level delivery/scope/discover/typed oracles stay in the
//! target root, which owns the scalar `FieldKind` schema both
//! halves share.

#[cfg(feature = "kasirmu-lan-fuzz")]
use crate::{FieldKind, kind_ok, repeats_known};

/// A duplicate-preserving reading of the wire line, for nested
/// duplicate-key adjudication: `serde_json::Value` collapses
/// repeated keys at every depth, while the nested struct
/// deserializers refuse a repeated known field however it is
/// spelled. Leaves carry no payload — field values are judged
/// through the `Value` reading; this tree only preserves shape
/// and key multiplicity/order.
#[cfg(feature = "kasirmu-lan-fuzz")]
pub(crate) enum RawTree {
    Leaf,
    Array(Vec<RawTree>),
    Object(Vec<(String, RawTree)>),
}

#[cfg(feature = "kasirmu-lan-fuzz")]
impl<'de> serde::Deserialize<'de> for RawTree {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = RawTree;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_bool<E>(self, _: bool) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_i64<E>(self, _: i64) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_u64<E>(self, _: u64) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_f64<E>(self, _: f64) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_str<E>(self, _: &str) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_string<E>(self, _: String) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_unit<E>(self) -> Result<RawTree, E> {
                Ok(RawTree::Leaf)
            }
            fn visit_seq<A>(self, mut seq: A) -> Result<RawTree, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(RawTree::Array(items))
            }
            fn visit_map<A>(self, mut map: A) -> Result<RawTree, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(RawTree::Object(entries))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn raw_child<'a>(raw: &'a RawTree, key: &str) -> Option<&'a RawTree> {
    match raw {
        RawTree::Object(entries) => entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value),
        _ => None,
    }
}

/// Whether one nested object satisfies its struct schema exactly:
/// every spec field's kind holds, and no known key repeats (plain
/// or escaped spelling — the raw tree's keys are decoded).
/// Unknown fields, duplicates included, are ignored by the struct
/// deserializers and stay accepted. `None` when the raw tree and
/// the `Value` reading disagree on shape (abstain, never guess).
#[cfg(feature = "kasirmu-lan-fuzz")]
fn nested_object_ok(
    spec: &[(&str, FieldKind)],
    extra_known: &[&str],
    value: &serde_json::Value,
    raw: &RawTree,
) -> Option<bool> {
    let object = value.as_object()?;
    let RawTree::Object(entries) = raw else {
        return None;
    };
    let keys: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
    let known: Vec<&str> = spec
        .iter()
        .map(|(name, _)| *name)
        .chain(extra_known.iter().copied())
        .collect();
    if repeats_known(&keys, &known) {
        return Some(false);
    }
    Some(
        spec.iter()
            .all(|(name, kind)| kind_ok(*kind, object.get(*name))),
    )
}

/// Nested struct schemas, mirroring the production types the LAN
/// events embed: `KdsLineItem` / `KdsModifier` (kasirmu-core),
/// `OfflineQueueItem` (foundation sync wire), and `Table`
/// (kasirmu-core). Option fields (`course`, `last_error`, …) are
/// absent-or-null: serde derive implicitly defaults them even
/// without an explicit `#[serde(default)]`.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn line_item_spec() -> &'static [(&'static str, FieldKind)] {
    use FieldKind::*;
    &[
        ("id", ReqStr),
        ("kds_order_id", ReqStr),
        ("sku", ReqStr),
        ("display_name", ReqStr),
        ("qty", ReqI64),
        ("course", OptStr),
        ("line_position", ReqI64),
        ("item_status", DefStr),
        ("started_at", OptStr),
        ("ready_at", OptStr),
        ("served_at", OptStr),
        ("created_at", ReqStr),
    ]
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn modifier_spec() -> &'static [(&'static str, FieldKind)] {
    use FieldKind::*;
    &[
        ("name", ReqStr),
        ("choice", ReqStr),
        ("price_minor", DefI64),
    ]
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn queue_item_spec() -> &'static [(&'static str, FieldKind)] {
    use FieldKind::*;
    &[
        ("id", ReqStr),
        ("action", ReqStr),
        ("payload", ReqStr),
        ("status", ReqStatus),
        ("retry_count", ReqI64),
        ("last_error", OptStr),
        ("tenant_id", DefStr),
        ("created_at", ReqStr),
        ("synced_at", OptStr),
        ("priority", DefPriority),
        ("origin_terminal_id", OptStr),
        ("sale_id", OptStr),
        ("v", DefU32),
    ]
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn table_spec() -> &'static [(&'static str, FieldKind)] {
    use FieldKind::*;
    &[
        ("id", DefStr),
        ("name", ReqStr),
        ("capacity", ReqI64),
        ("pos_x", ReqF64),
        ("pos_y", ReqF64),
        ("shape", ReqStr),
        ("width", ReqF64),
        ("height", ReqF64),
        ("status", ReqStr),
        ("active_sale_id", OptStr),
        ("section", ReqStr),
        ("active", ReqBool),
        ("sort_order", ReqI64),
        ("created_at", DefStr),
        ("updated_at", DefStr),
    ]
}

/// Nested-payload verdict for the typed oracle: `Some(ok)` when
/// the nested payload alone decides, judged element by element
/// against the nested schemas above; `None` only when the raw
/// tree cannot be aligned with the `Value` reading.
#[cfg(feature = "kasirmu-lan-fuzz")]
pub(crate) fn nested_ok(
    tag: &str,
    object: &serde_json::Map<String, serde_json::Value>,
    raw: &RawTree,
) -> Option<bool> {
    use serde_json::Value;
    match tag {
        "kds.order_placed" => match object.get("items") {
            None => Some(true),
            Some(Value::Array(items)) => {
                let Some(RawTree::Array(raw_items)) = raw_child(raw, "items") else {
                    return None;
                };
                if raw_items.len() != items.len() {
                    return None;
                }
                for (item, raw_item) in items.iter().zip(raw_items) {
                    if !nested_object_ok(line_item_spec(), &["modifiers"], item, raw_item)? {
                        return Some(false);
                    }
                    let Some(item_object) = item.as_object() else {
                        return Some(false);
                    };
                    match item_object.get("modifiers") {
                        None => {}
                        Some(Value::Array(modifiers)) => {
                            let Some(RawTree::Array(raw_modifiers)) =
                                raw_child(raw_item, "modifiers")
                            else {
                                return None;
                            };
                            if raw_modifiers.len() != modifiers.len() {
                                return None;
                            }
                            for (modifier, raw_modifier) in modifiers.iter().zip(raw_modifiers) {
                                if !nested_object_ok(modifier_spec(), &[], modifier, raw_modifier)?
                                {
                                    return Some(false);
                                }
                            }
                        }
                        Some(_) => return Some(false),
                    }
                }
                Some(true)
            }
            Some(_) => Some(false),
        },
        "crdt.delta_broadcast" => match object.get("batch") {
            Some(Value::Array(items)) => {
                let Some(RawTree::Array(raw_items)) = raw_child(raw, "batch") else {
                    return None;
                };
                if raw_items.len() != items.len() {
                    return None;
                }
                for (item, raw_item) in items.iter().zip(raw_items) {
                    if !nested_object_ok(queue_item_spec(), &[], item, raw_item)? {
                        return Some(false);
                    }
                }
                Some(true)
            }
            _ => Some(false),
        },
        "table.status_changed" => match object.get("table") {
            Some(table @ Value::Object(_)) => {
                let raw_table = raw_child(raw, "table")?;
                nested_object_ok(table_spec(), &[], table, raw_table)
            }
            _ => Some(false),
        },
        _ => Some(true),
    }
}

/// Known scalar fields of a nested payload object survive the first
/// parse verbatim. Unknown nested fields are dropped by the struct
/// deserializers (forward compatibility), so only the known list is
/// judged; `absent_defaults` pins nested `#[serde(default)]` fields
/// the same way the top-level oracle pins absent scalars.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_nested_object(
    what: &str,
    known: &[&str],
    float_fields: &[&str],
    absent_defaults: &[(&str, serde_json::Value)],
    input: &serde_json::Map<String, serde_json::Value>,
    output: &serde_json::Map<String, serde_json::Value>,
) {
    for name in known {
        if let Some(expected) = input.get(*name) {
            if float_fields.contains(name) {
                // An integer spelling (`"pos_x":10`) re-serialises
                // as a float (`10.0`) and `Number` equality is
                // representation-sensitive; compare exact f64 bits
                // (so -0.0 still cannot silently become 0.0).
                let expected_bits = expected
                    .as_f64()
                    .expect("typed float field is a JSON number")
                    .to_bits();
                let actual_bits = output
                    .get(*name)
                    .and_then(serde_json::Value::as_f64)
                    .map(f64::to_bits);
                assert_eq!(
                    actual_bits,
                    Some(expected_bits),
                    "{what} re-serialisation must preserve {name} exactly"
                );
            } else {
                assert_eq!(
                    output.get(*name),
                    Some(expected),
                    "{what} re-serialisation must preserve {name} verbatim"
                );
            }
        }
    }
    for (name, expected) in absent_defaults {
        if !input.contains_key(*name) {
            assert_eq!(
                output.get(*name),
                Some(expected),
                "{what} absent {name} must materialise its documented default"
            );
        }
    }
}

/// Nested `table` / `items` / `batch` fidelity from the input line
/// to the first serialisation. Element counts are exact: a parser
/// dropping or duplicating a ticket item or a CRDT queue item would
/// still be byte-idempotent from the second serialisation on.
#[cfg(feature = "kasirmu-lan-fuzz")]
pub(crate) fn check_nested_fidelity(
    tag: &str,
    input: &serde_json::Map<String, serde_json::Value>,
    output: &serde_json::Map<String, serde_json::Value>,
) {
    use serde_json::Value;
    match tag {
        "kds.order_placed" => {
            let empty = Vec::new();
            let in_items = match input.get("items") {
                None => &empty,
                Some(Value::Array(items)) => items,
                Some(_) => unreachable!("typed order_placed with non-array items"),
            };
            let out_items = output
                .get("items")
                .and_then(Value::as_array)
                .expect("serialised order_placed carries an items array");
            assert_eq!(
                out_items.len(),
                in_items.len(),
                "order_placed item count must survive the parse"
            );
            for (in_item, out_item) in in_items.iter().zip(out_items) {
                let (Some(in_item), Some(out_item)) = (in_item.as_object(), out_item.as_object())
                else {
                    panic!("typed order_placed item must be an object both ways");
                };
                check_nested_object(
                    "kds line item",
                    &[
                        "id",
                        "kds_order_id",
                        "sku",
                        "display_name",
                        "qty",
                        "course",
                        "line_position",
                        "item_status",
                        "started_at",
                        "ready_at",
                        "served_at",
                        "created_at",
                    ],
                    &[],
                    &[
                        ("modifiers", Value::Array(Vec::new())),
                        ("item_status", Value::String(String::default())),
                        ("course", Value::Null),
                        ("started_at", Value::Null),
                        ("ready_at", Value::Null),
                        ("served_at", Value::Null),
                    ],
                    in_item,
                    out_item,
                );
                if let Some(Value::Array(in_mods)) = in_item.get("modifiers") {
                    let out_mods = out_item
                        .get("modifiers")
                        .and_then(Value::as_array)
                        .expect("serialised line item carries a modifiers array");
                    assert_eq!(
                        out_mods.len(),
                        in_mods.len(),
                        "line item modifier count must survive the parse"
                    );
                    for (in_mod, out_mod) in in_mods.iter().zip(out_mods) {
                        if let (Some(in_mod), Some(out_mod)) =
                            (in_mod.as_object(), out_mod.as_object())
                        {
                            check_nested_object(
                                "kds modifier",
                                &["name", "choice", "price_minor"],
                                &[],
                                &[("price_minor", serde_json::json!(0))],
                                in_mod,
                                out_mod,
                            );
                        }
                    }
                }
            }
        }
        "crdt.delta_broadcast" => {
            let in_batch = input
                .get("batch")
                .and_then(Value::as_array)
                .expect("typed delta_broadcast carries a batch array");
            let out_batch = output
                .get("batch")
                .and_then(Value::as_array)
                .expect("serialised delta_broadcast carries a batch array");
            assert_eq!(
                out_batch.len(),
                in_batch.len(),
                "delta_broadcast batch count must survive the parse"
            );
            for (in_item, out_item) in in_batch.iter().zip(out_batch) {
                let (Some(in_item), Some(out_item)) = (in_item.as_object(), out_item.as_object())
                else {
                    panic!("typed delta_broadcast item must be an object both ways");
                };
                check_nested_object(
                    "crdt queue item",
                    &[
                        "id",
                        "action",
                        "payload",
                        "status",
                        "retry_count",
                        "last_error",
                        "tenant_id",
                        "created_at",
                        "synced_at",
                        "priority",
                        "origin_terminal_id",
                        "sale_id",
                        "v",
                    ],
                    &[],
                    &[
                        ("tenant_id", Value::String("default".to_owned())),
                        ("last_error", Value::Null),
                        ("synced_at", Value::Null),
                        ("priority", Value::String("Normal".to_owned())),
                        ("origin_terminal_id", Value::Null),
                        ("sale_id", Value::Null),
                        ("v", serde_json::json!(1)),
                    ],
                    in_item,
                    out_item,
                );
            }
        }
        "table.status_changed" => {
            let in_table = input
                .get("table")
                .and_then(Value::as_object)
                .expect("typed status_changed carries a table object");
            let out_table = output
                .get("table")
                .and_then(Value::as_object)
                .expect("serialised status_changed carries a table object");
            check_nested_object(
                "table",
                &[
                    "id",
                    "name",
                    "capacity",
                    "pos_x",
                    "pos_y",
                    "shape",
                    "width",
                    "height",
                    "status",
                    "active_sale_id",
                    "section",
                    "active",
                    "sort_order",
                    "created_at",
                    "updated_at",
                ],
                &["pos_x", "pos_y", "width", "height"],
                &[
                    ("id", Value::String(String::default())),
                    ("active_sale_id", Value::Null),
                    ("created_at", Value::String(String::default())),
                    ("updated_at", Value::String(String::default())),
                ],
                in_table,
                out_table,
            );
        }
        _ => {}
    }
}
