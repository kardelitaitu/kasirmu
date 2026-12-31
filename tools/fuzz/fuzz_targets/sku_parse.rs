//! Fuzz target for SKU parsing — feeds arbitrary byte sequences to
//! `Sku`'s fallible constructor and its serde door.
//!
//! Oracle (strengthened 2026-12-29): the previous target only asserted
//! that an accepted SKU was already trimmed and that `Display` echoed
//! `as_str`. That passes even if the constructor lowercases, strips
//! interior whitespace, truncates, or — worst — accepts an empty /
//! whitespace-only input as `Some("")` (empty is trivially "trimmed").
//! The contract is now checked exactly, both ways: accepted iff the
//! Unicode-trimmed input is non-empty, the stored value is byte-for-
//! byte that trimmed input (interior and case preserved), re-padding
//! and re-parsing are idempotent, and serde accepts exactly the JSON
//! strings whose trim is non-empty, storing the trimmed value.
//!
//! Oracle (strengthened 2026-12-30): the exact oracle above still left
//! whole doors unexercised, so mutants there survived every seed:
//! `Sku::new` / `From<&str>` (the panicking doors production code
//! actually calls) could stop trimming or stop panicking on blank
//! input — a blank SKU is a shared identity that merges distinct
//! products' stock — and `Eq`/`Hash` could fold case, merging `ABC`
//! and `abc` in every stock map while the stored bytes stayed exact.
//! The `serde_json::Value` door, nested sequence/option/map doors,
//! the map-KEY door, and `\uXXXX`-escaped wire forms (including
//! escaped padding whitespace, which the canonical re-serialisation
//! never emits) were likewise unchecked. All are now held to the
//! same exact contract, and identity distinctness is asserted
//! directly: a case-toggled or format-char-suffixed variant is a
//! different SKU and a different map key. Corpus seeds pin the
//! boundaries the reference `str::trim` alone cannot: NFD-decomposed
//! and compatibility-fold lookalikes (no normalisation), the full
//! Unicode whitespace pad set (trimmed), and format/bidi/control
//! edge characters (NOT trimmed or stripped — stripping them would
//! merge distinct SKUs into one stock identity).

#![no_main]

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Once;

use foundation::sku::Sku;
use libfuzzer_sys::fuzz_target;

/// The panicking-door checks below deliberately trigger `Sku::new`'s
/// blank-input panic on whitespace-only inputs. Silence exactly that
/// expected panic so fuzz logs stay readable; every other panic still
/// prints (and still fails the run).
fn silence_expected_blank_panic() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let expected = info
                .payload()
                .downcast_ref::<&str>()
                .is_some_and(|msg| *msg == "SKU cannot be empty");
            if !expected {
                default_hook(info);
            }
        }));
    });
}

fn hash_of(sku: &Sku) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    sku.hash(&mut hasher);
    hasher.finish()
}

/// Encode `s` as a JSON string literal with EVERY character in
/// `\uXXXX` escaped form (surrogate pairs above the BMP) — the wire
/// shape canonical re-serialisation never produces, so an oracle fed
/// only canonical JSON cannot see an escape-handling divergence.
fn fully_escaped_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 6 + 2);
    out.push('"');
    for ch in s.chars() {
        let mut buf = [0u16; 2];
        for unit in ch.encode_utf16(&mut buf) {
            out.push_str(&format!("\\u{unit:04x}"));
        }
    }
    out.push('"');
    out
}

fuzz_target!(|data: &[u8]| {
    silence_expected_blank_panic();

    // Non-string JSON must never deserialize as a SKU, whatever the
    // input bytes are. Checked every iteration: cheap and total.
    for json in ["123", "null", "true", "{}", "[]", "\"\""] {
        assert!(
            serde_json::from_str::<Sku>(json).is_err(),
            "non-SKU JSON {json} must refuse"
        );
    }
    // Same refusal through the Value door (payloads already parsed to
    // `Value`, e.g. IPC): no coercion of numbers/bools/containers
    // into a stock identity.
    for value in [
        serde_json::json!(123),
        serde_json::Value::Null,
        serde_json::json!(true),
        serde_json::json!({}),
        serde_json::json!([]),
        serde_json::json!(""),
    ] {
        assert!(
            serde_json::from_value::<Sku>(value.clone()).is_err(),
            "non-SKU Value {value} must refuse"
        );
    }

    let Ok(s) = std::str::from_utf8(data) else {
        return;
    };

    // The exact reference: `str::trim` (Unicode whitespace) and
    // nothing else — no case folding, no interior edits.
    let expected = s.trim();
    let parsed = Sku::try_new(s);

    // The panicking doors agree with the fallible one exactly:
    // same trimmed value when accepted, panic (never a blank or
    // untrimmed SKU) when refused.
    let via_new = std::panic::catch_unwind(|| Sku::new(s));
    let via_from = std::panic::catch_unwind(|| Sku::from(s));
    match &parsed {
        Some(sku) => {
            assert_eq!(via_new.ok().as_ref(), Some(sku), "Sku::new must agree");
            assert_eq!(via_from.ok().as_ref(), Some(sku), "From must agree");
        }
        None => {
            assert!(via_new.is_err(), "Sku::new must panic on blank {s:?}");
            assert!(via_from.is_err(), "From must panic on blank {s:?}");
        }
    }

    match &parsed {
        Some(sku) => {
            assert!(
                !expected.is_empty(),
                "accepted empty/whitespace-only SKU: {s:?}"
            );
            assert_eq!(
                sku.as_str(),
                expected,
                "stored SKU must be exactly the trimmed input {s:?}"
            );
            assert_eq!(sku.to_string(), expected, "Display must echo the value");

            // Idempotence: re-parsing the stored value, or the value
            // re-padded with ASCII whitespace, yields the same SKU.
            assert_eq!(Sku::try_new(sku.as_str()).as_ref(), Some(sku));
            assert_eq!(
                Sku::try_new(format!(" \t{expected}\r\n")).as_ref(),
                Some(sku),
                "re-padded SKU must parse to the same value"
            );

            // Identity: equal values hash equal (the re-padded parse
            // is the same map key), and near-miss variants stay
            // DISTINCT identities — case-toggling or appending a
            // zero-width space must not merge two products' stock.
            let repadded = Sku::try_new(format!(" {expected} ")).expect("non-empty");
            assert_eq!(hash_of(&repadded), hash_of(sku), "equal SKUs hash equal");
            let mut variants: Vec<Sku> = vec![
                Sku::try_new(format!("{expected}\u{200b}"))
                    .expect("ZWSP-suffixed SKU is non-empty"),
            ];
            if let Some(pos) = expected.find(|c: char| c.is_ascii_alphabetic()) {
                let mut toggled = expected.to_owned();
                let ch = toggled[pos..].chars().next().expect("char at pos");
                let flipped = if ch.is_ascii_lowercase() {
                    ch.to_ascii_uppercase()
                } else {
                    ch.to_ascii_lowercase()
                };
                toggled.replace_range(pos..pos + ch.len_utf8(), &flipped.to_string());
                variants.push(Sku::try_new(toggled).expect("case variant is non-empty"));
            }
            let mut stock: HashMap<Sku, i64> = HashMap::new();
            stock.insert(sku.clone(), 1);
            for (i, variant) in variants.iter().enumerate() {
                assert_ne!(variant, sku, "near-miss variant must stay distinct");
                stock.insert(variant.clone(), 2 + i as i64);
            }
            assert_eq!(
                stock.len(),
                1 + variants.len(),
                "distinct SKUs must not merge as map keys"
            );
            assert_eq!(stock.get(sku), Some(&1), "own key retrieves own stock");

            // Serde serialises as the bare trimmed string and
            // round-trips to the same value.
            let json = serde_json::to_string(sku).expect("SKU serialises");
            assert_eq!(
                json,
                serde_json::to_string(expected).expect("str serialises"),
                "serialised SKU must be exactly the trimmed string"
            );
            assert_eq!(
                serde_json::from_str::<Sku>(&json).ok().as_ref(),
                Some(sku),
                "serde must round-trip"
            );
            assert_eq!(
                serde_json::to_value(sku).expect("SKU to_value"),
                serde_json::Value::String(expected.to_owned()),
                "Value form must be exactly the trimmed string"
            );
        }
        None => {
            assert!(
                expected.is_empty(),
                "rejected a SKU whose trim is non-empty: {s:?}"
            );
        }
    }

    // The serde door agrees with the constructor on the raw input:
    // a JSON string is accepted iff its trim is non-empty, and then
    // stores exactly the trimmed value (never the padded original).
    let json_input = serde_json::to_string(s).expect("str serialises");
    assert_eq!(
        serde_json::from_str::<Sku>(&json_input).ok(),
        parsed,
        "serde and try_new must agree on {s:?}"
    );

    // The Value door agrees too, both ways.
    assert_eq!(
        serde_json::from_value::<Sku>(serde_json::Value::String(s.to_owned())).ok(),
        parsed,
        "Value door and try_new must agree on {s:?}"
    );

    // Fully-escaped wire form agrees, and escaped padding whitespace
    // trims exactly like literal padding.
    assert_eq!(
        serde_json::from_str::<Sku>(&fully_escaped_json_string(s)).ok(),
        parsed,
        "escaped JSON and try_new must agree on {s:?}"
    );
    if parsed.is_some() {
        let escaped = fully_escaped_json_string(expected);
        let escaped_padded = format!(
            "\"\\u0020\\u0009{}\\u000a\"",
            &escaped[1..escaped.len() - 1]
        );
        assert_eq!(
            serde_json::from_str::<Sku>(&escaped_padded).ok(),
            parsed,
            "escaped padding must trim on {s:?}"
        );
    }

    // Nested doors hold the same contract: a blank SKU inside a
    // sequence/option/map refuses the whole payload (never coerces
    // to None or an empty identity), a valid one stores trimmed.
    assert_eq!(
        serde_json::from_str::<Vec<Sku>>(&format!("[{json_input}]")).ok(),
        parsed.clone().map(|sku| vec![sku]),
        "sequence door must agree on {s:?}"
    );
    assert_eq!(
        serde_json::from_str::<Option<Sku>>("null").expect("null option"),
        None,
        "null is None, never a blank SKU"
    );
    assert_eq!(
        serde_json::from_str::<Option<Sku>>(&json_input).ok(),
        parsed.clone().map(Some),
        "option door must agree on {s:?}"
    );
    assert_eq!(
        serde_json::from_str::<HashMap<String, Sku>>(&format!("{{\"k\":{json_input}}}"))
            .ok()
            .map(|m| m.into_values().next()),
        parsed.clone().map(Some),
        "map-value door must agree on {s:?}"
    );
    // Map-KEY door: the key trims and validates like every other
    // door, so a padded key is the same stock identity as the bare
    // SKU and a blank key refuses.
    assert_eq!(
        serde_json::from_str::<HashMap<Sku, i64>>(&format!("{{{json_input}:1}}"))
            .ok()
            .map(|m| m.into_keys().next()),
        parsed.map(Some),
        "map-key door must agree on {s:?}"
    );
});
