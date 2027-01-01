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
//!
//! Oracle (strengthened 2026-12-31): the remaining doors were the
//! owned-`String` constructors, the byte/reader serde doors, the
//! set door, map-KEY serialisation, and duplicate wire keys that
//! trim to the same SKU (they must collapse to ONE stock identity,
//! last value wins — two entries would split one product's stock).
//! Malformed wire shapes (lone surrogates, bad escapes, trailing
//! garbage, a second value, BOM, invalid UTF-8 in the string
//! bytes) must refuse, never coerce. Identity distinctness now
//! also constructs format-char/BOM/combining variants and interior
//! NBSP/space/tab twins from ANY accepted input and asserts each
//! variant is stored byte-for-byte, so a normalisation "cleanup"
//! (NBSP folding, format-char stripping, interior-whitespace
//! collapsing) that merges distinct products fails on every seed,
//! not only on seeds already containing those characters.
//!
//! Oracle (strengthened 2026-12-31, control refusal): production
//! `Sku` now also refuses control characters anywhere in the
//! trimmed value (a SKU is matched verbatim as product identity
//! and printed on receipts/labels, so an embedded ESC/NUL is
//! injection/garbling material, and a control-bearing twin would
//! split one product's stock). The previous oracle still asserted
//! accept-iff-trim-non-empty, so 4 of 30 corpus seeds
//! (interior-tab, newline-inside, nul-byte,
//! control-padded-not-trimmed) crashed the target — a stale
//! oracle masking real findings. Acceptance is now exact both
//! ways: accepted iff the trimmed input is non-empty AND free of
//! `char::is_control`. Constructed checks insert representative
//! controls (NUL, ESC, tab/LF/CR, VT/FF, FS, DEL, C1 incl. NEL)
//! into ANY accepted SKU and require refusal at try_new, the
//! panicking door, and the serde door (literal and fully-escaped
//! wire forms); whitespace controls (tab/LF/CR/VT/FF/NEL) at the
//! edges still trim to the same identity, while non-whitespace
//! controls at the edges refuse — pinning the exact boundary a
//! "strip controls" or "ASCII-only control" mutant would cross.

#![no_main]

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Once;

use foundation::sku::Sku;
use libfuzzer_sys::fuzz_target;

/// The panicking-door checks below deliberately trigger `Sku::new`'s
/// blank/control panics. Silence exactly those
/// expected panic so fuzz logs stay readable; every other panic still
/// prints (and still fails the run).
fn silence_expected_blank_panic() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let expected = info.payload().downcast_ref::<&str>().is_some_and(|msg| {
                *msg == "SKU cannot be empty" || *msg == "SKU cannot contain control characters"
            });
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

    // Malformed wire shapes refuse, never coerce into an identity:
    // lone surrogates, bad escapes, trailing garbage, a second
    // value, a BOM prefix, single quotes, a bare word.
    for json in [
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"\\x\"",
        "\"ABC\"x",
        "\"ABC\" \"DEF\"",
        "\u{feff}\"ABC\"",
        "'ABC'",
        "ABC",
    ] {
        assert!(
            serde_json::from_str::<Sku>(json).is_err(),
            "malformed JSON {json:?} must refuse"
        );
    }
    assert!(
        serde_json::from_slice::<Sku>(b"\"A\xffB\"").is_err(),
        "invalid UTF-8 inside JSON string bytes must refuse"
    );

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

    // The owned-String doors agree exactly too (production passes
    // owned strings from IPC/DB rows, not only &str literals).
    let via_new_owned = std::panic::catch_unwind(|| Sku::new(s.to_owned()));
    assert_eq!(
        via_new_owned.ok().as_ref(),
        parsed.as_ref(),
        "Sku::new(String) must agree on {s:?}"
    );
    assert_eq!(
        Sku::try_new(s.to_owned()).as_ref(),
        parsed.as_ref(),
        "try_new(String) must agree on {s:?}"
    );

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
            assert!(
                !expected.chars().any(char::is_control),
                "accepted SKU containing a control character: {s:?}"
            );

            // Constructed control insertion: a control anywhere in
            // the trimmed value refuses at every door, for ANY
            // accepted input — not only seeds already containing
            // one. Covers NUL, ESC (receipt/label injection), the
            // whitespace controls, FS, DEL, and C1 controls.
            for control in [
                '\0', '\u{1b}', '\t', '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{7f}', '\u{85}',
                '\u{9f}',
            ] {
                let poisoned = format!("{expected}{control}X");
                assert_eq!(
                    Sku::try_new(&poisoned),
                    None,
                    "interior control {control:?} must refuse: {poisoned:?}"
                );
                assert!(
                    std::panic::catch_unwind(|| Sku::new(poisoned.clone())).is_err(),
                    "Sku::new must panic on interior control {control:?}"
                );
                let poisoned_json = serde_json::to_string(&poisoned).expect("str serialises");
                assert!(
                    serde_json::from_str::<Sku>(&poisoned_json).is_err(),
                    "serde must refuse interior control {control:?}"
                );
                assert!(
                    serde_json::from_str::<Sku>(&fully_escaped_json_string(&poisoned)).is_err(),
                    "escaped serde must refuse interior control {control:?}"
                );
            }
            // Edge boundary, exact: whitespace controls trim away
            // to the SAME identity; non-whitespace controls at an
            // edge are part of the trimmed value and refuse (never
            // stripped into a merge with the bare SKU).
            for control in ['\t', '\n', '\r', '\u{b}', '\u{c}', '\u{85}'] {
                assert_eq!(
                    Sku::try_new(format!("{control}{expected}{control}")).as_ref(),
                    Some(sku),
                    "edge whitespace control {control:?} must trim to same SKU"
                );
            }
            for control in ['\0', '\u{1b}', '\u{1c}', '\u{7f}', '\u{9f}'] {
                assert_eq!(
                    Sku::try_new(format!("{control}{expected}")),
                    None,
                    "leading non-whitespace control {control:?} must refuse"
                );
                assert_eq!(
                    Sku::try_new(format!("{expected}{control}")),
                    None,
                    "trailing non-whitespace control {control:?} must refuse"
                );
            }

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
            // Constructed near-miss variants: format chars, a BOM
            // prefix and a combining mark are part of the identity,
            // and interior NBSP is not a space. Stripping or folding
            // any of these (a normalisation "cleanup") would merge
            // this product's stock with a distinct product's.
            let mut variant_strs: Vec<String> = vec![
                format!("{expected}\u{200b}"),
                format!("\u{feff}{expected}"),
                format!("{expected}\u{00ad}"),
                format!("{expected}\u{2060}"),
                format!("{expected}\u{180e}"),
                format!("{expected}\u{0301}"),
                format!("{expected}\u{a0}X"),
                format!("{expected} X"),
            ];
            if let Some(pos) = expected.find(' ') {
                variant_strs.push(format!(
                    "{}\u{a0}{}",
                    &expected[..pos],
                    &expected[pos + 1..]
                ));
                variant_strs.push(format!("{}  {}", &expected[..pos], &expected[pos + 1..]));
            }
            if let Some(pos) = expected.find('\t') {
                variant_strs.push(format!("{} {}", &expected[..pos], &expected[pos + 1..]));
            }
            if let Some(pos) = expected.find(|c: char| c.is_ascii_alphabetic()) {
                let mut toggled = expected.to_owned();
                let ch = toggled[pos..].chars().next().expect("char at pos");
                let flipped = if ch.is_ascii_lowercase() {
                    ch.to_ascii_uppercase()
                } else {
                    ch.to_ascii_lowercase()
                };
                toggled.replace_range(pos..pos + ch.len_utf8(), &flipped.to_string());
                variant_strs.push(toggled);
            }
            let mut seen: HashSet<String> = HashSet::new();
            let mut variants: Vec<Sku> = Vec::new();
            for variant in variant_strs {
                if seen.insert(variant.clone()) {
                    let parsed_variant =
                        Sku::try_new(variant.clone()).expect("variant SKU is non-empty");
                    assert_eq!(
                        parsed_variant.as_str(),
                        variant,
                        "variant must be stored byte-for-byte, never normalised"
                    );
                    variants.push(parsed_variant);
                }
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
            // Debug names the exact identity (logs/audit trails),
            // never a folded or redacted form.
            assert_eq!(format!("{sku:?}"), format!("Sku({expected:?})"));
            // Map-KEY serialisation is the bare trimmed string and
            // round-trips to the same key.
            let keyed: HashMap<Sku, i64> = HashMap::from([(sku.clone(), 7)]);
            let keyed_json = serde_json::to_string(&keyed).expect("map key serialises");
            assert_eq!(keyed_json, format!("{{{json}:7}}"), "map-key wire form");
            assert_eq!(
                serde_json::from_str::<HashMap<Sku, i64>>(&keyed_json).ok(),
                Some(keyed),
                "map-key form must round-trip"
            );
        }
        None => {
            assert!(
                expected.is_empty() || expected.chars().any(char::is_control),
                "rejected a SKU whose trim is non-empty and control-free: {s:?}"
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
    // The byte and reader doors agree with the string door.
    assert_eq!(
        serde_json::from_slice::<Sku>(json_input.as_bytes()).ok(),
        parsed,
        "from_slice and try_new must agree on {s:?}"
    );
    assert_eq!(
        serde_json::from_reader::<_, Sku>(json_input.as_bytes()).ok(),
        parsed,
        "from_reader and try_new must agree on {s:?}"
    );
    // Set door: duplicates collapse to the one identity, and a
    // blank element refuses the whole set.
    assert_eq!(
        serde_json::from_str::<HashSet<Sku>>(&format!("[{json_input},{json_input}]")).ok(),
        parsed.clone().map(|sku| HashSet::from([sku])),
        "set door must agree on {s:?}"
    );
    // Duplicate wire keys that trim to the same SKU are ONE stock
    // identity (last value wins) — two entries would split one
    // product's stock across a padded and a bare key.
    if let Some(sku) = &parsed {
        let padded_key = serde_json::to_string(&format!(" {expected} ")).expect("key serialises");
        let bare_key = serde_json::to_string(expected).expect("key serialises");
        let dup = format!("{{{padded_key}:1,{bare_key}:2}}");
        let map: HashMap<Sku, i64> = serde_json::from_str(&dup).expect("duplicate keys parse");
        assert_eq!(map.len(), 1, "padded/bare duplicate keys must collapse");
        assert_eq!(map.get(sku), Some(&2), "last duplicate value wins");
        let dup_rev = format!("{{{bare_key}:2,{padded_key}:1}}");
        let map_rev: HashMap<Sku, i64> =
            serde_json::from_str(&dup_rev).expect("duplicate keys parse");
        assert_eq!(map_rev.len(), 1, "bare/padded duplicate keys must collapse");
        assert_eq!(map_rev.get(sku), Some(&1), "last duplicate value wins");
    }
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
