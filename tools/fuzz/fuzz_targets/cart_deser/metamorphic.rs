//! Metamorphic refusal oracle for the cart_deser fuzz target,
//! split out of `cart_deser.rs` for the per-file line budget.

#[cfg(feature = "kasirmu-core-fuzz")]
use super::*;

/// A mutated serialised cart must refuse at both serde doors: the
/// text and `Value` deserializers need not coerce alike, so a
/// widening at either door is a crash here.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_refused_both_doors(value: &serde_json::Value, cell: &str) {
    assert!(
        serde_json::from_value::<Cart>(value.clone()).is_err(),
        "mutated {cell} must refuse via the Value door: {value}"
    );
    assert!(
        serde_json::from_str::<Cart>(&value.to_string()).is_err(),
        "mutated {cell} must refuse via the text door: {value}"
    );
}

/// A case-variant key added beside the declared key must refuse or
/// leave the cart identical — never override the declared value.
/// (Refusal outright is not asserted: unknown fields are accepted
/// today, see module docs.)
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_err_or_identical(value: &serde_json::Value, cart: &Cart, cell: &str) {
    if let Ok(parsed) = serde_json::from_value::<Cart>(value.clone()) {
        assert_eq!(
            &parsed, cart,
            "case-variant {cell} overrode the declared value"
        );
    }
    if let Ok(parsed) = serde_json::from_str::<Cart>(&value.to_string()) {
        assert_eq!(
            &parsed, cart,
            "case-variant {cell} overrode the declared value"
        );
    }
}

/// Clone `base` and apply one mutation to the clone.
#[cfg(feature = "kasirmu-core-fuzz")]
fn mutated(
    base: &serde_json::Value,
    mutate: impl FnOnce(&mut serde_json::Value),
) -> serde_json::Value {
    let mut value = base.clone();
    mutate(&mut value);
    value
}

/// `qty` -> `Qty`, `discount_percent` -> `Discount_percent`.
#[cfg(feature = "kasirmu-core-fuzz")]
fn capitalised(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::default(),
    }
}

/// Rename a required key to its case variant in place.
#[cfg(feature = "kasirmu-core-fuzz")]
fn rename_key(object: &mut serde_json::Value, key: &str) {
    let map = object
        .as_object_mut()
        .expect("serialised level is an object");
    let value = map.remove(key).expect("serialised key present");
    map.insert(capitalised(key), value);
}

/// Respell a serialised cart with object keys in reverse order,
/// the first letter of every key `\uXXXX`-escaped, and whitespace
/// between tokens. Schema keys are ASCII, so byte indexing the
/// remainder is exact.
#[cfg(feature = "kasirmu-core-fuzz")]
fn respell_reversed(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .rev()
                .map(|(key, value)| {
                    let first = key.chars().next().expect("schema key non-empty");
                    format!(
                        "\"\\u{:04x}{}\": {}",
                        first as u32,
                        &key[first.len_utf8()..],
                        respell_reversed(value)
                    )
                })
                .collect();
            format!("{{ {} }}", parts.join(", "))
        }
        serde_json::Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(respell_reversed).collect();
            format!("[{}]", parts.join(", "))
        }
        other => other.to_string(),
    }
}

/// Metamorphic refusal/respelling oracle on the accepted cart's own
/// serialisation (see module docs).
#[cfg(feature = "kasirmu-core-fuzz")]
pub(super) fn check_metamorphic_refusals(cart: &Cart) {
    let base = serde_json::to_value(cart).expect("cart serialises to a value");
    // Spellings a coercing parser would read as a money number.
    let bad_numbers = [
        serde_json::json!("10"),
        serde_json::json!(10.0),
        serde_json::json!(true),
        serde_json::Value::Null,
    ];

    // Cart-level money numerics refuse every coercion spelling; a
    // case-variant added beside the declared key never overrides.
    for key in ["discount_percent", "fixed_discount_minor"] {
        for bad in &bad_numbers {
            let value = mutated(&base, |v| v[key] = bad.clone());
            assert_refused_both_doors(&value, key);
        }
        let variant = capitalised(key);
        let value = mutated(&base, |v| {
            v.as_object_mut()
                .expect("serialised cart is an object")
                .insert(variant.clone(), serde_json::json!(99));
        });
        assert_err_or_identical(&value, cart, &variant);
    }

    // Required cart keys renamed to a case variant refuse (the
    // declared field is then missing); currency refuses non-string
    // spellings; `lines` refuses every non-array container,
    // including a bare line object a lenient parser might wrap.
    for key in ["id", "currency", "lines"] {
        let value = mutated(&base, |v| rename_key(v, key));
        assert_refused_both_doors(&value, key);
    }
    for bad in [
        serde_json::json!(123),
        serde_json::json!(true),
        serde_json::Value::Null,
    ] {
        let value = mutated(&base, |v| v["currency"] = bad.clone());
        assert_refused_both_doors(&value, "currency");
    }
    for bad in [
        serde_json::json!({}),
        serde_json::json!("x"),
        serde_json::Value::Null,
    ] {
        let value = mutated(&base, |v| v["lines"] = bad.clone());
        assert_refused_both_doors(&value, "lines");
    }
    if let Some(first) = base["lines"].as_array().and_then(|lines| lines.first()) {
        let first = first.clone();
        let value = mutated(&base, |v| v["lines"] = first.clone());
        assert_refused_both_doors(&value, "lines");
    }

    // Line/money level, on the first line when one exists.
    if cart.line_count() > 0 {
        for key in ["id", "sku", "qty", "unit_price"] {
            let value = mutated(&base, |v| rename_key(&mut v["lines"][0], key));
            assert_refused_both_doors(&value, key);
        }
        for key in ["minor_units", "currency"] {
            let value = mutated(&base, |v| rename_key(&mut v["lines"][0]["unit_price"], key));
            assert_refused_both_doors(&value, key);
        }
        for bad in &bad_numbers {
            let value = mutated(&base, |v| v["lines"][0]["qty"] = bad.clone());
            assert_refused_both_doors(&value, "qty");
            let value = mutated(&base, |v| {
                v["lines"][0]["unit_price"]["minor_units"] = bad.clone()
            });
            assert_refused_both_doors(&value, "minor_units");
            if !base["lines"][0]["overridden_price"].is_null() {
                let value = mutated(&base, |v| {
                    v["lines"][0]["overridden_price"]["minor_units"] = bad.clone()
                });
                assert_refused_both_doors(&value, "overridden minor_units");
            }
        }
        for bad in [
            serde_json::json!(123),
            serde_json::json!(true),
            serde_json::Value::Null,
        ] {
            let value = mutated(&base, |v| {
                v["lines"][0]["unit_price"]["currency"] = bad.clone()
            });
            assert_refused_both_doors(&value, "money currency");
        }
        // Case-variants added beside the declared money fields
        // never override them.
        let value = mutated(&base, |v| {
            v["lines"][0]
                .as_object_mut()
                .expect("serialised line is an object")
                .insert("Qty".to_owned(), serde_json::json!(99));
        });
        assert_err_or_identical(&value, cart, "Qty");
        let value = mutated(&base, |v| {
            v["lines"][0]["unit_price"]
                .as_object_mut()
                .expect("serialised money is an object")
                .insert("Minor_units".to_owned(), serde_json::json!(99));
        });
        assert_err_or_identical(&value, cart, "Minor_units");
    }

    // Prefix acceptance: trailing data, a second cart, a BOM, and
    // one-byte truncation of the serialised cart all refuse. This
    // also adjudicates carts whose raw input was non-UTF-8, where
    // the raw-fidelity oracle cannot run.
    let json = serde_json::to_string(cart).expect("cart serialises");
    for mutated_text in [
        format!("{json} {{}}"),
        format!("{json}x"),
        format!("\u{feff}{json}"),
        json[..json.len() - 1].to_owned(),
    ] {
        assert!(
            serde_json::from_str::<Cart>(&mutated_text).is_err(),
            "prefix-mutated serialised cart must refuse: {mutated_text:?}"
        );
    }

    // The converse respelling stays accepted and identical.
    let respelled = respell_reversed(&base);
    let parsed: Cart =
        serde_json::from_str(&respelled).expect("reordered escaped-key cart must parse");
    assert_eq!(
        &parsed, cart,
        "reordered escaped-key respelling must restore the same cart"
    );
}
