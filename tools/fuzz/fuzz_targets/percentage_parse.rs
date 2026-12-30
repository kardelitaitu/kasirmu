//! Fuzz target for `Percentage` construction, arithmetic, and serde —
//! feeds arbitrary bytes to `Percentage::new`, `apply_to` /
//! `complement_apply_to` over arbitrary `Money` values, and the JSON
//! deserializer.
//!
//! Oracle (strengthened 2026-12-29): the previous target discarded every
//! `apply_to` / `complement_apply_to` result (`let _ =`) outside the
//! 0%/100% corners, so a wrong truncating division, a swapped complement,
//! a spurious `None` at the overflow boundary, or a lost currency would
//! have passed as long as nothing panicked. Every result below is now
//! checked against an exact `i128` reference: both operations are total
//! (always `Some`, for every `i64` amount and every percentage), equal
//! to `(x * p) / 100` truncated toward zero, currency preserved, and
//! `apply + complement` loses at most the single truncation unit.
//! Serde is checked both ways: accepted iff the input is a canonical
//! JSON integer in `0..=100` (JSON whitespace padding allowed), with
//! serialize/reparse round-trip. The nested doors (sequence/map) and
//! the `serde_json::Value` door (payloads already parsed to `Value`,
//! e.g. IPC) are checked to the same contract: only an unsigned
//! integer in range accepts — floats (even integral), strings, bools,
//! null, and containers refuse, never coerce into a rate.
//!
//! Strengthened again 2026-12-31: the remaining doors a `Percentage`
//! actually rides through are now pinned to the same contract — the
//! JSON map-KEY door (`{"10": …}`, where serde_json re-parses the key
//! string as a number), the `Option<Percentage>` door (only `null`
//! means absent; an out-of-range or float value refuses rather than
//! collapsing to `None`), arbitrary valid-JSON text re-wrapped in a
//! sequence / map value / `Option` (the struct-field shape, e.g. the
//! cart's `discount_percent`), and format-agnostic deserializers
//! presenting the value as u8/i64/u64/f64/str/bool (a TOML-style i64
//! presentation must accept in range; float/string/bool presentations
//! must never coerce). Hash/Eq consistency is pinned alongside.
//!
//! Percentages sit in the discount/tax path, so the checked-mul/div
//! overflow boundaries here are payment-adjacent — the same class of
//! bug the `money_parse` target hunts.

#![no_main]

use foundation::money::{Currency, Money};
use foundation::percentage::Percentage;
use libfuzzer_sys::fuzz_target;

/// Exact truncating `(x * p) / 100` in `i128`; always fits `i64`
/// because `p <= 100`, so `|result| <= |x|`.
fn exact_apply(x: i64, p: u8) -> i64 {
    let reference = i128::from(x) * i128::from(p) / 100;
    i64::try_from(reference).expect("percentage of an i64 fits i64")
}

/// Assert `apply_to` and `complement_apply_to` both meet the exact
/// contract for one amount/percentage pair.
fn assert_exact_pair(pct: Percentage, money: Money) {
    let x = money.minor_units;
    let p = pct.get();

    // Totality + exact value + currency, both directions.
    let applied = pct.apply_to(money).expect("apply_to is total: never None");
    assert_eq!(
        applied.minor_units,
        exact_apply(x, p),
        "apply_to({p}% of {x}) must equal trunc(x*p/100)"
    );
    assert_eq!(applied.currency, money.currency, "apply_to currency");

    let complemented = pct
        .complement_apply_to(money)
        .expect("complement_apply_to is total: never None");
    assert_eq!(
        complemented.minor_units,
        exact_apply(x, 100 - p),
        "complement_apply_to({p}% of {x}) must equal trunc(x*(100-p)/100)"
    );
    assert_eq!(
        complemented.currency, money.currency,
        "complement_apply_to currency"
    );

    // The complement is exactly applying the complementary percentage.
    let complement_pct = Percentage::new(100 - p).expect("100-p is in range");
    assert_eq!(
        complemented,
        complement_pct.apply_to(money).expect("total"),
        "complement must equal applying (100-p)%"
    );

    // Conservation up to truncation: apply + complement == x, or one
    // unit short in the direction of x's sign (each truncating
    // division discards a same-sign fraction below one unit, so the
    // integer deficit is 0 or sign(x), never more).
    let deficit =
        i128::from(x) - i128::from(applied.minor_units) - i128::from(complemented.minor_units);
    assert!(
        deficit == 0 || deficit == i128::from(x.signum()),
        "apply+complement deficit {deficit} for {p}% of {x}"
    );

    // Sign and magnitude: a percentage never flips sign or grows.
    for out in [applied.minor_units, complemented.minor_units] {
        assert!(
            out == 0 || out.signum() == x.signum(),
            "percentage of {x} flipped sign: {out}"
        );
        assert!(
            i128::from(out).abs() <= i128::from(x).abs(),
            "percentage of {x} grew in magnitude: {out}"
        );
    }

    // Negation symmetry (truncation toward zero is odd): applying to
    // -x negates the result, whenever -x is representable.
    if let Some(neg_x) = x.checked_neg() {
        let neg_money = Money {
            minor_units: neg_x,
            currency: money.currency,
        };
        assert_eq!(
            pct.apply_to(neg_money).map(|m| m.minor_units),
            applied.minor_units.checked_neg(),
            "apply_to must be odd in the amount ({p}% of {x})"
        );
        assert_eq!(
            pct.complement_apply_to(neg_money).map(|m| m.minor_units),
            complemented.minor_units.checked_neg(),
            "complement_apply_to must be odd in the amount ({p}% of {x})"
        );
    }
}

fuzz_target!(|data: &[u8]| {
    // ── Construction: every possible first byte is a u8 ─────────────
    if let Some(&v) = data.first() {
        match Percentage::new(v) {
            Some(p) => {
                // Invariant: accepted values are bounded 0..=100
                // and `get` round-trips the constructor input.
                assert!(v <= 100, "accepted percentage must be 0..=100");
                assert_eq!(p.get(), v, "Percentage::get round-trip mismatch");
                // Display must render "<value>%".
                assert_eq!(p.to_string(), format!("{v}%"), "Display mismatch");
                // Helpers must agree with `new`.
                if v == 0 {
                    assert_eq!(p, Percentage::zero(), "zero() must equal new(0)");
                }
                if v == 100 {
                    assert_eq!(p, Percentage::hundred(), "hundred() must equal new(100)");
                }
                assert_eq!(Percentage::zero().get(), 0, "zero() value");
                assert_eq!(Percentage::hundred().get(), 100, "hundred() value");
                // Default is the zero percentage.
                assert_eq!(Percentage::default(), Percentage::zero(), "Default");
                // Serde round-trip: serialises as the bare number and
                // reparses to the same value.
                let json = serde_json::to_string(&p).expect("percentage serialises");
                assert_eq!(json, v.to_string(), "serialised form must be the number");
                assert_eq!(
                    serde_json::from_str::<Percentage>(&json).ok(),
                    Some(p),
                    "serde must round-trip"
                );
                // Value door round-trip: serialises to the bare JSON
                // number Value and reparses from it.
                let value = serde_json::to_value(p).expect("percentage to_value");
                assert_eq!(value, serde_json::Value::from(v), "to_value form");
                assert_eq!(
                    serde_json::from_value::<Percentage>(value).ok(),
                    Some(p),
                    "from_value must round-trip"
                );
            }
            None => {
                assert!(v > 100, "rejected percentage must be > 100");
            }
        }

        // ── Nested and Value doors ─────────────────────────────────
        // Percentage rides inside DTOs, so the sequence/map doors and
        // `serde_json::Value` must enforce the same 0..=100 integer
        // contract as the bare text door, for every first byte.
        let in_range = (v <= 100).then_some(v);
        let seq: Result<Vec<Percentage>, _> = serde_json::from_str(&format!("[{v}]"));
        assert_eq!(
            seq.ok()
                .map(|xs| xs.iter().map(|p| p.get()).collect::<Vec<_>>()),
            in_range.map(|x| vec![x]),
            "sequence door for {v}"
        );
        let map: Result<std::collections::BTreeMap<String, Percentage>, _> =
            serde_json::from_str(&format!("{{\"p\":{v}}}"));
        assert_eq!(
            map.ok().and_then(|m| m.get("p").map(|p| p.get())),
            in_range,
            "map door for {v}"
        );

        // Map-key door: serde_json re-parses the quoted key as a
        // number for integer-like keys, so `{"10":1}` accepts while
        // `{"101":1}` / `{"256":1}` refuse — same range contract, and
        // serialising a map keyed by Percentage emits the quoted
        // canonical form that reparses to the same key.
        let keyed: Result<std::collections::HashMap<Percentage, u8>, _> =
            serde_json::from_str(&format!("{{\"{v}\":1}}"));
        assert_eq!(
            keyed
                .ok()
                .map(|m| m.keys().map(|p| p.get()).collect::<Vec<_>>()),
            in_range.map(|x| vec![x]),
            "map-key door for {v}"
        );
        if let Some(p) = Percentage::new(v) {
            let mut map = std::collections::HashMap::new();
            map.insert(p, 1u8);
            assert_eq!(
                serde_json::to_string(&map).expect("keyed map serialises"),
                format!("{{\"{v}\":1}}"),
                "map-key serialised form for {v}"
            );
            assert_eq!(
                serde_json::to_value(&map)
                    .expect("keyed map to_value")
                    .to_string(),
                format!("{{\"{v}\":1}}"),
                "map-key to_value form for {v}"
            );
            // Hash/Eq consistency: equal percentages deduplicate, a
            // distinct in-range neighbour does not.
            let neighbour = Percentage::new((v + 1) % 101).expect("neighbour in range");
            let set: std::collections::HashSet<Percentage> =
                [p, p, neighbour].into_iter().collect();
            assert_eq!(set.len(), 2, "Hash/Eq dedupe for {v}");
            assert!(set.contains(&p), "Hash/Eq lookup for {v}");
        }

        // Option door: `null` alone means absent. An in-range integer
        // is `Some`, and anything else — out of range included —
        // refuses instead of silently collapsing to `None` (a lost
        // discount must not read as "no discount configured").
        assert_eq!(
            serde_json::from_str::<Option<Percentage>>(&v.to_string())
                .ok()
                .map(|o| o.map(|p| p.get())),
            in_range.map(Some),
            "Option door for {v}"
        );
        assert_eq!(
            serde_json::from_str::<Option<Percentage>>("null")
                .ok()
                .map(|o| o.map(|p| p.get())),
            Some(None),
            "Option door for null"
        );
        assert_eq!(
            serde_json::to_string(&Option::<Percentage>::None).expect("None serialises"),
            "null",
            "Option None serialised form"
        );
        if let Some(p) = Percentage::new(v) {
            assert_eq!(
                serde_json::to_string(&Some(p)).expect("Some serialises"),
                v.to_string(),
                "Option Some serialised form for {v}"
            );
        }

        // Format-agnostic presentations: the Deserialize impl must
        // accept integer presentations in range however the format
        // carries them (u8, i64 as in TOML, u64) and refuse every
        // non-integer presentation — a float 10.0, the string "10",
        // or a bool must never coerce into a rate in any format.
        {
            use serde::Deserialize as _;
            use serde::de::value::{
                BoolDeserializer, Error as ValueError, F64Deserializer, I64Deserializer,
                StrDeserializer, U8Deserializer, U64Deserializer,
            };
            let text = v.to_string();
            assert_eq!(
                Percentage::deserialize(U8Deserializer::<ValueError>::new(v))
                    .ok()
                    .map(|p| p.get()),
                in_range,
                "u8 presentation for {v}"
            );
            assert_eq!(
                Percentage::deserialize(I64Deserializer::<ValueError>::new(i64::from(v)))
                    .ok()
                    .map(|p| p.get()),
                in_range,
                "i64 presentation for {v}"
            );
            assert_eq!(
                Percentage::deserialize(I64Deserializer::<ValueError>::new(-i64::from(v)))
                    .ok()
                    .map(|p| p.get()),
                (v == 0).then_some(0),
                "negative i64 presentation for {v}"
            );
            assert_eq!(
                Percentage::deserialize(U64Deserializer::<ValueError>::new(u64::from(v)))
                    .ok()
                    .map(|p| p.get()),
                in_range,
                "u64 presentation for {v}"
            );
            assert_eq!(
                Percentage::deserialize(F64Deserializer::<ValueError>::new(f64::from(v)))
                    .ok()
                    .map(|p| p.get()),
                None,
                "f64 presentation for {v}"
            );
            assert_eq!(
                Percentage::deserialize(StrDeserializer::<ValueError>::new(&text))
                    .ok()
                    .map(|p| p.get()),
                None,
                "str presentation for {v}"
            );
            assert_eq!(
                Percentage::deserialize(BoolDeserializer::<ValueError>::new(true))
                    .ok()
                    .map(|p| p.get()),
                None,
                "bool presentation for {v}"
            );
        }

        // Value variants: only the unsigned-integer shape may accept.
        // Floats refuse even when integral — 10.0 is not an integer
        // rate a producer sent, and 10.5 must never truncate to 10.
        // The negative-integer shape accepts only -0, which is the
        // integer 0. Strings/bools/null/containers never coerce.
        let variants: [(serde_json::Value, Option<u8>); 8] = [
            (serde_json::Value::from(u64::from(v)), in_range),
            (
                serde_json::Value::from(-i64::from(v)),
                (v == 0).then_some(0),
            ),
            (serde_json::Value::from(f64::from(v)), None),
            (serde_json::Value::from(f64::from(v) + 0.5), None),
            (serde_json::Value::from(v.to_string()), None),
            (serde_json::Value::Bool(true), None),
            (serde_json::Value::Null, None),
            (serde_json::Value::from(vec![u64::from(v)]), None),
        ];
        for (value, expected) in variants {
            assert_eq!(
                serde_json::from_value::<Percentage>(value.clone())
                    .ok()
                    .map(|p| p.get()),
                expected,
                "from_value door for {value} (v={v})"
            );
        }
    }

    // ── Arithmetic over arbitrary Money values ─────────────────────
    if data.len() >= 8 {
        let minor = i64::from_le_bytes(data[0..8].try_into().expect("8 bytes"));
        let currency: Currency = "USD".parse().expect("USD is valid");
        let money = Money {
            minor_units: minor,
            currency,
        };

        // Fixed percentages spanning the range, each checked exactly;
        // results must also be monotone in the percentage (rising for
        // a positive amount, falling for a negative one).
        let mut previous: Option<i64> = None;
        for &pct_val in &[0u8, 1, 10, 33, 50, 99, 100] {
            let pct = Percentage::new(pct_val).expect("fixed pct in range");
            assert_exact_pair(pct, money);
            let out = pct.apply_to(money).expect("total").minor_units;
            if let Some(prev) = previous {
                if minor >= 0 {
                    assert!(out >= prev, "apply_to monotone rising for {minor}");
                } else {
                    assert!(out <= prev, "apply_to monotone falling for {minor}");
                }
            }
            previous = Some(out);
        }

        // A data-derived percentage (any byte folded into range) over
        // the same amount, plus a second amount/currency when the
        // input carries one — currency must ride through untouched.
        if let Some(&byte) = data.get(8) {
            let pct = Percentage::new(byte % 101).expect("folded pct in range");
            assert_exact_pair(pct, money);
            if data.len() >= 17 {
                let minor2 = i64::from_le_bytes(data[9..17].try_into().expect("8 bytes"));
                let eur: Currency = "EUR".parse().expect("EUR is valid");
                assert_exact_pair(
                    pct,
                    Money {
                        minor_units: minor2,
                        currency: eur,
                    },
                );
            }
        }
    }

    // ── Serde: arbitrary text as a JSON number ─────────────────────
    if let Ok(s) = std::str::from_utf8(data) {
        // Accepted iff, after JSON whitespace (space/tab/CR/LF) is
        // trimmed, the text is a canonical JSON integer — digits, no
        // leading zero unless the value is exactly "0", no sign, no
        // fraction/exponent — whose value is in 0..=100. Floats such
        // as "10.0"/"1e2", "-0", and integers above the u8 range all
        // refuse at the u8 deserializer before the range check.
        let trimmed = s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        let canonical_value: Option<u8> = if !trimmed.is_empty()
            && trimmed.len() <= 3
            && trimmed.bytes().all(|b| b.is_ascii_digit())
            && (trimmed.len() == 1 || !trimmed.starts_with('0'))
        {
            trimmed.parse::<u16>().ok().and_then(
                |n| {
                    if n <= 100 { u8::try_from(n).ok() } else { None }
                },
            )
        } else {
            None
        };
        match serde_json::from_str::<Percentage>(s) {
            Ok(p) => {
                assert_eq!(
                    Some(p.get()),
                    canonical_value,
                    "accepted non-canonical percentage JSON: {s:?}"
                );
            }
            Err(_) => {
                assert_eq!(
                    canonical_value, None,
                    "rejected canonical percentage JSON: {s:?}"
                );
            }
        }

        // Text -> Value -> Percentage chain: a payload parsed to
        // `Value` first must accept exactly the unsigned-integer
        // Values in 0..=100. This pins the chain against the bare
        // text door above for every input that is valid JSON at all
        // (floats/exponents/huge numbers become f64 Values and must
        // refuse; containers/strings/bools/null likewise).
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(s) {
            let expected = value
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n <= 100);
            assert_eq!(
                serde_json::from_value::<Percentage>(value.clone())
                    .ok()
                    .map(|p| p.get()),
                expected,
                "text->Value->Percentage chain for {s:?}"
            );

            // The same valid-JSON text re-wrapped in the containers a
            // Percentage rides in — sequence element, map/struct-field
            // value, Option — must accept exactly the canonical
            // integers (Option additionally maps `null` to absent).
            // A float/string/container that the bare door refuses must
            // not become acceptable by nesting, and vice versa.
            let seq: Result<Vec<Percentage>, _> = serde_json::from_str(&format!("[{s}]"));
            assert_eq!(
                seq.ok()
                    .map(|xs| xs.iter().map(|p| p.get()).collect::<Vec<_>>()),
                canonical_value.map(|x| vec![x]),
                "nested sequence door for {s:?}"
            );
            let field: Result<std::collections::BTreeMap<String, Percentage>, _> =
                serde_json::from_str(&format!("{{\"p\":{s}}}"));
            assert_eq!(
                field.ok().and_then(|m| m.get("p").map(|p| p.get())),
                canonical_value,
                "nested field door for {s:?}"
            );
            let optional: Result<Option<Percentage>, _> = serde_json::from_str(s);
            assert_eq!(
                optional.ok().map(|o| o.map(|p| p.get())),
                if value.is_null() {
                    Some(None)
                } else {
                    canonical_value.map(Some)
                },
                "nested Option door for {s:?}"
            );
        }
    }
});
