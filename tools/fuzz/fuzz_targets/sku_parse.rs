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

#![no_main]

use foundation::sku::Sku;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Non-string JSON must never deserialize as a SKU, whatever the
    // input bytes are. Checked every iteration: cheap and total.
    for json in ["123", "null", "true", "{}", "[]", "\"\""] {
        assert!(
            serde_json::from_str::<Sku>(json).is_err(),
            "non-SKU JSON {json} must refuse"
        );
    }

    let Ok(s) = std::str::from_utf8(data) else {
        return;
    };

    // The exact reference: `str::trim` (Unicode whitespace) and
    // nothing else — no case folding, no interior edits.
    let expected = s.trim();
    let parsed = Sku::try_new(s);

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
});
