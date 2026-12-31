//! Fuzz target for money parsing and arithmetic — feeds arbitrary byte
//! sequences to `Currency::from_str()` and `Money` operations.
//!
//! Oracle (strengthened 2026-12-29): the previous target discarded every
//! arithmetic result (`let _ =`), so a checked op returning a wrong value,
//! a wrong `None`, or silently combining currencies would have passed as
//! long as it did not panic. Every operation below is now checked against
//! an exact `i128` reference: `Some` iff the true result fits `i64`, with
//! the exact value and currency preserved. Currency parsing is checked
//! both ways (accepted iff exactly three ASCII letters, normalised to
//! uppercase, Display/serde round-trip, exponent table), cross-currency
//! combination must refuse, and `format_minor` output must parse back to
//! the exact minor units for exponents 0, 2, and 3.
//!
//! Residual gaps closed 2026-12-29 (second strengthening): the refund
//! claim ceiling (`refund_line_claim_ceiling`, the split-refund
//! money-creation bound) was not exercised at all; `negate`/`abs`, the
//! `Default` stand-in, and the `MAX_MINOR_UNITS` value itself were
//! unpinned; `format_minor` was only checked by parsing back, which
//! accepts non-canonical renderings (leading zeros); and serde was
//! only round-tripped on valid values, so a deserializer accepting a
//! wrong value (float/overflow `minor_units`, escaped or digit-bearing
//! currency strings) would have passed. All are now checked exactly,
//! serde in both directions against an independent `serde_json::Value`
//! reading of the input.
//!
//! Third strengthening (2026-12-30): `Currency` bytes are pub, so a
//! caller can mint a non-canonical code (`usd`, `U1D`, non-UTF-8)
//! bypassing `FromStr` — producers canonicalise or refuse
//! (`currency_str` in kasirmu-core), but `Serialize` emitted the raw
//! bytes verbatim, so a written `Money` could read back as a
//! different currency or not at all. Raw-byte currencies are now
//! checked exactly: exponent table on the raw bytes, `Display`
//! verbatim-or-`???`, and serialisation canonical-or-refuse with
//! identity round-trip. `Money` deserialisation must also refuse
//! the derived positional seq form (`[5,"USD"]`): the wire shape
//! is the named-field object, and an amount arriving positionally
//! is shape confusion, not money.
//!
//! Fourth strengthening (2026-12-31): raw-byte currencies were
//! checked for exponent/Display/serialisation only, never for
//! arithmetic identity or scale. A minted `idr` (exponent 2) and
//! canonical `IDR` (exponent 0) serialise to the same code, so a
//! case-insensitive `Eq`/`checked_add` — or `format_minor` /
//! `from_major` canonicalising before scaling — would silently
//! combine or render minor units at a 100x wrong scale. Minted
//! amounts now pin: same raw bytes combine exactly, the canonical
//! twin refuses add/sub/min/cmp and hashes distinctly, and
//! formatting/scaling key on the raw exponent. The exact Money
//! serialisation shape and the `InvalidCurrencyCode` message are
//! pinned too, not just round-tripped.
//!
//! Fifth strengthening (2026-12-31): only the bare doors were
//! checked — a `Money`/`Currency` nested where it actually rides
//! (`Option`, sequence element, map/struct-field value, already
//! parsed `serde_json::Value`, currency as a JSON map KEY) was
//! never exercised, so nesting coercion (an invalid amount
//! collapsing to `None`, a float minor units accepted from a
//! `Value`) would have passed. Nested doors must now accept
//! exactly what the bare door accepts, with the exact value.
//! The map-key door is a measured hazard, pinned as-is:
//! `{"usd":100,"USD":200}` deserialises to a single `USD` entry
//! (the 100 silently overwritten), and serialising a map holding
//! both minted `usd` and canonical `USD` keys emits duplicate
//! `"USD"` keys that collapse the same way on reparse — no
//! production `HashMap<Currency, _>` exists today, so this is a
//! latent money-loss door, not a live one. Minted-currency
//! `checked_mul`/`checked_div`/`checked_negate`/`checked_abs`
//! preservation and `Money` Eq/Hash twin distinctness (a
//! canonicalising `PartialEq` would merge exponent-2 and
//! exponent-0 amounts in a set) were likewise unpinned, as were
//! the format-agnostic `Currency` presentations (str/bytes accept
//! exactly three letters; numeric/bool/sequence never coerce a
//! numeric code like 840 into a currency).

#![no_main]

use foundation::money::{
    Currency, MAX_MINOR_UNITS, Money, format_minor, minor_within_ceiling, refund_line_claim_ceiling,
};
use libfuzzer_sys::fuzz_target;
use serde::Deserialize as _;

/// The exact `i64` value of an `i128` reference result, or `None` when it
/// does not fit — the contract every `checked_*` Money op must meet.
fn exact(reference: i128) -> Option<i64> {
    i64::try_from(reference).ok()
}

/// Assert a checked op met the exact-reference contract, currency included.
fn assert_exact(got: Option<Money>, reference: i128, currency: Currency, op: &str) {
    assert_eq!(
        got.map(|m| m.minor_units),
        exact(reference),
        "{op}: Some iff the exact result fits i64, with that exact value"
    );
    if let Some(m) = got {
        assert_eq!(m.currency, currency, "{op}: currency must be preserved");
    }
}

/// Parse `format_minor` output back to minor units, independently of the
/// production formatter: optional `-`, integer part, and (for exponent > 0)
/// a `.` plus exactly `exp` fraction digits.
fn parse_formatted(s: &str, exp: u32) -> i128 {
    let (sign, body) = match s.strip_prefix('-') {
        Some(rest) => (-1i128, rest),
        None => (1i128, s),
    };
    let (major, frac) = match body.split_once('.') {
        Some((major, frac)) => (major, frac),
        None => (body, ""),
    };
    assert!(
        !major.is_empty() && major.bytes().all(|b| b.is_ascii_digit()),
        "format_minor integer part must be digits: {s:?}"
    );
    if exp == 0 {
        assert!(
            !body.contains('.'),
            "exponent-0 format has no fraction: {s:?}"
        );
    } else {
        assert_eq!(
            frac.len(),
            exp as usize,
            "fraction must have exactly {exp} digits: {s:?}"
        );
        assert!(
            frac.bytes().all(|b| b.is_ascii_digit()),
            "format_minor fraction must be digits: {s:?}"
        );
    }
    let scale = 10i128.pow(exp);
    let major: i128 = major.parse().expect("digit string parses");
    let frac: i128 = if frac.is_empty() {
        0
    } else {
        frac.parse().expect("digit string parses")
    };
    sign * (major * scale + frac)
}

/// The canonical `format_minor` rendering, reconstructed independently:
/// sign, integer part with no leading zeros (a lone `0` below one major
/// unit), and exactly `exp` zero-padded fraction digits. Parsing back
/// alone would accept `00.05`; this pins the exact string.
fn expected_format(minor: i64, exp: u32) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let magnitude = minor.unsigned_abs();
    if exp == 0 {
        return format!("{sign}{magnitude}");
    }
    let scale = 10u64.pow(exp);
    format!(
        "{sign}{}.{:0width$}",
        magnitude / scale,
        magnitude % scale,
        width = exp as usize
    )
}

/// Assert `refund_line_claim_ceiling` meets its documented contract
/// exactly, over the full `i64` domain: the tighter of the per-refund
/// pro-rata share plus one tolerance unit and the cumulative remainder
/// `booked + 1 - prior_claimed`, with a negative booked value
/// conserving against zero, a negative `prior_claimed` conserving
/// like zero prior claims (it must never expand the cumulative arm
/// above `booked + 1`), and a non-positive `sold_qty` floored to 1
/// (defensive; callers gate quantities, the ceiling must still never
/// mint). Also: neither arm may be exceeded, and the ceiling never
/// rises as prior claims grow.
fn assert_refund_ceiling(booked: i64, sold_qty: i64, refund_qty: i64, prior_claimed: i64) {
    let per_refund =
        (i128::from(booked) * i128::from(refund_qty) / i128::from(sold_qty.max(1))).max(0) + 1;
    let cumulative = i128::from(booked.max(0)) + 1 - i128::from(prior_claimed.max(0));
    let ceiling = refund_line_claim_ceiling(booked, sold_qty, refund_qty, prior_claimed);
    assert_eq!(
        ceiling,
        per_refund.min(cumulative),
        "refund ceiling({booked}, {sold_qty}, {refund_qty}, {prior_claimed}): tighter arm wins"
    );
    assert!(
        ceiling <= per_refund,
        "refund ceiling exceeds per-refund arm: {ceiling} > {per_refund}"
    );
    assert!(
        ceiling <= cumulative,
        "refund ceiling exceeds cumulative arm: {ceiling} > {cumulative}"
    );
    if let Some(prior_plus_one) = prior_claimed.checked_add(1) {
        let later = refund_line_claim_ceiling(booked, sold_qty, refund_qty, prior_plus_one);
        assert!(
            later <= ceiling,
            "refund ceiling rose with prior claims: {ceiling} -> {later}"
        );
        assert!(
            later >= ceiling - 1,
            "refund ceiling fell by more than the prior growth: {ceiling} -> {later}"
        );
    }
}

/// Raw field census of a JSON object, read through `MapAccess` so
/// duplicate and escape-encoded keys stay visible — a `serde_json::Value`
/// collapses duplicates, which would make the oracle demand acceptance
/// of `{"minor_units":5,"minor_units":6,...}` that the derive rightly
/// refuses. Values are kept as `Value` for independent type checking.
#[derive(Default)]
struct MoneyFields {
    minor_units: Option<serde_json::Value>,
    minor_count: usize,
    currency: Option<serde_json::Value>,
    currency_count: usize,
    unknown_count: usize,
}

impl<'de> serde::Deserialize<'de> for MoneyFields {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = MoneyFields;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A>(self, mut access: A) -> Result<MoneyFields, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut fields = MoneyFields::default();
                while let Some(key) = access.next_key::<String>()? {
                    match key.as_str() {
                        "minor_units" => {
                            fields.minor_count += 1;
                            fields.minor_units = Some(access.next_value::<serde_json::Value>()?);
                        }
                        "currency" => {
                            fields.currency_count += 1;
                            fields.currency = Some(access.next_value::<serde_json::Value>()?);
                        }
                        // Unknown fields are skipped unmaterialised,
                        // exactly as production's `Money` deserializer
                        // skips them: that skip accepts numbers
                        // outside `f64` range, lone-surrogate
                        // escapes, and deep nesting that a `Value`
                        // parse refuses, so materialising one here
                        // would make the census (and the verdicts
                        // derived from it) stricter than the door.
                        _ => {
                            fields.unknown_count += 1;
                            access.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(fields)
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        // ── Currency parsing: accepted iff 3 ASCII letters ────
        let well_formed = s.len() == 3 && s.bytes().all(|b| b.is_ascii_alphabetic());
        match s.parse::<Currency>() {
            Ok(currency) => {
                assert!(well_formed, "accepted a malformed currency code: {s:?}");
                // Normalised to uppercase, byte for byte.
                let upper: Vec<u8> = s.bytes().map(|b| b.to_ascii_uppercase()).collect();
                assert_eq!(
                    currency.0.as_slice(),
                    upper.as_slice(),
                    "currency must normalise to uppercase"
                );
                // Case-insensitive: lower/mixed case is the same currency.
                assert_eq!(
                    s.to_ascii_lowercase().parse::<Currency>(),
                    Ok(currency),
                    "currency parse must be case-insensitive"
                );
                // Display and serde round-trip to the same value.
                assert_eq!(
                    currency.to_string().parse::<Currency>(),
                    Ok(currency),
                    "Display must round-trip through FromStr"
                );
                let json = serde_json::to_string(&currency).expect("currency serialises");
                assert_eq!(
                    serde_json::from_str::<Currency>(&json).ok(),
                    Some(currency),
                    "serde must round-trip"
                );
                // Exponent table: 0 / 3 classes named, everything else 2.
                let expected_exp = match &currency.0 {
                    b"IDR" | b"JPY" | b"KRW" | b"VND" | b"CLP" | b"ISK" | b"HUF" => 0,
                    b"KWD" | b"OMR" | b"BHD" | b"JOD" | b"TND" => 3,
                    _ => 2,
                };
                assert_eq!(
                    currency.minor_unit_exponent(),
                    expected_exp,
                    "minor-unit exponent table drifted for {currency}"
                );
                // Zero-value arithmetic must always succeed exactly.
                let zero = Money::zero(currency);
                assert!(zero.is_zero());
                assert_eq!(zero.checked_add(zero), Some(zero));
                assert_eq!(zero.checked_sub(zero), Some(zero));
                assert_eq!(zero.checked_mul(1), Some(zero));
                assert_eq!(zero.checked_div(1), Some(zero));
            }
            Err(err) => {
                assert!(!well_formed, "rejected a well-formed currency code: {s:?}");
                assert_eq!(
                    err.to_string(),
                    "expected a 3-letter ISO-4217 currency code",
                    "refusal must name the expected shape: {s:?}"
                );
            }
        }

        // ── Serde, both ways, against an independent Value reading ──
        // Currency: accepted iff the input is a JSON string (escapes
        // decoded, so "\u0055SD" is USD) of exactly three ASCII
        // letters, normalised to uppercase. Money: a missing or
        // wrongly-typed known field must refuse (float or overflowing
        // `minor_units`, digit-bearing currency), an accepted value
        // must carry exactly the fields the input named, and a clean
        // two-field object must be accepted with those exact values.
        // Unknown fields are deliberately not pinned either way
        // (forward-compatibility is a wire-policy choice); only the
        // known fields' exactness and refusal are asserted.
        let value: Option<serde_json::Value> = serde_json::from_str(s).ok();
        let json_currency: Option<Currency> = match &value {
            Some(serde_json::Value::String(text))
                if text.len() == 3 && text.bytes().all(|b| b.is_ascii_alphabetic()) =>
            {
                let upper: Vec<u8> = text.bytes().map(|b| b.to_ascii_uppercase()).collect();
                Some(Currency([upper[0], upper[1], upper[2]]))
            }
            _ => None,
        };
        assert_eq!(
            serde_json::from_str::<Currency>(s).ok(),
            json_currency,
            "currency serde must accept exactly a 3-letter JSON string: {s:?}"
        );

        let fields: Option<MoneyFields> = serde_json::from_str(s).ok();
        let field_minor: Option<i64> = fields
            .as_ref()
            .and_then(|f| f.minor_units.as_ref())
            .and_then(serde_json::Value::as_i64);
        let field_currency: Option<Currency> =
            match fields.as_ref().and_then(|f| f.currency.as_ref()) {
                Some(serde_json::Value::String(text))
                    if text.len() == 3 && text.bytes().all(|b| b.is_ascii_alphabetic()) =>
                {
                    let upper: Vec<u8> = text.bytes().map(|b| b.to_ascii_uppercase()).collect();
                    Some(Currency([upper[0], upper[1], upper[2]]))
                }
                _ => None,
            };
        // Exactly the two known fields, once each, both valid:
        // acceptance with those exact values is mandatory.
        let clean_object = fields
            .as_ref()
            .is_some_and(|f| f.minor_count == 1 && f.currency_count == 1 && f.unknown_count == 0);
        match serde_json::from_str::<Money>(s) {
            Ok(money) => {
                assert_eq!(
                    Some(money.minor_units),
                    field_minor,
                    "accepted money must carry the named minor_units: {s:?}"
                );
                assert_eq!(
                    Some(money.currency),
                    field_currency,
                    "accepted money must carry the named currency: {s:?}"
                );
                // Re-serialisation reparses to the same value.
                let json = serde_json::to_string(&money).expect("money serialises");
                assert_eq!(
                    serde_json::from_str::<Money>(&json).ok(),
                    Some(money),
                    "money serde must round-trip: {json}"
                );
            }
            Err(_) => {
                assert!(
                    !(clean_object && field_minor.is_some() && field_currency.is_some()),
                    "rejected a clean money object: {s:?}"
                );
            }
        }
        // Missing, duplicated, or invalid known fields refuse even
        // when unknown fields are present — tolerance never rescues
        // bad money, and a duplicated amount is never last-one-wins.
        if fields.as_ref().is_some_and(|f| {
            f.minor_count != 1
                || f.currency_count != 1
                || field_minor.is_none()
                || field_currency.is_none()
        }) {
            assert!(
                serde_json::from_str::<Money>(s).is_err(),
                "money with missing/duplicate/invalid known field must refuse: {s:?}"
            );
        }
        // A `Value` re-parse can refuse an object production
        // accepts when an unknown field carries a value only the
        // ignored-any skip tolerates (see the census above); the
        // census succeeding proves the input is such an object,
        // and the known-field verdicts above already judge it.
        // Only when neither reading parses is the input non-JSON
        // (or a known field unreadable, which also refuses).
        if value.is_none() && fields.is_none() {
            assert!(
                serde_json::from_str::<Money>(s).is_err(),
                "non-JSON money must refuse: {s:?}"
            );
        }
        // Positional seq form is not the wire shape: a derived
        // struct visitor would accept `[5,"USD"]` as Money, letting
        // an array from another context be read as an amount.
        if matches!(value, Some(serde_json::Value::Array(_))) {
            assert!(
                serde_json::from_str::<Money>(s).is_err(),
                "seq-form money must refuse: {s:?}"
            );
        }

        // ── Nested doors: nesting must not coerce ────────────────
        // The same valid-JSON text re-wrapped where money actually
        // rides — `Option` (only `null` means absent; an invalid
        // amount must refuse, never collapse to `None`), sequence
        // element, and map/struct-field value — must accept exactly
        // what the bare door accepts, with the exact value. The
        // already-parsed `Value` door (IPC payloads parsed before
        // the amount is read) is checked the same way: an accepted
        // value carries exactly the named fields, a clean object
        // must accept, and a non-object or an object whose known
        // fields are missing/invalid in the `Value` must refuse —
        // a float or overflowing `minor_units` must not become
        // acceptable by arriving pre-parsed.
        if let Some(value) = &value {
            let bare_money = serde_json::from_str::<Money>(s).ok();
            assert_eq!(
                serde_json::from_str::<Option<Money>>(s).ok(),
                if value.is_null() {
                    Some(None)
                } else {
                    bare_money.map(Some)
                },
                "Option<Money> door must mirror the bare door: {s:?}"
            );
            assert_eq!(
                serde_json::from_str::<Vec<Money>>(&format!("[{s}]")).ok(),
                bare_money.map(|m| vec![m]),
                "sequence-element Money door must mirror the bare door: {s:?}"
            );
            assert_eq!(
                serde_json::from_str::<std::collections::BTreeMap<String, Money>>(&format!(
                    "{{\"p\":{s}}}"
                ))
                .ok()
                .and_then(|m| m.get("p").copied()),
                bare_money,
                "field-value Money door must mirror the bare door: {s:?}"
            );
            assert_eq!(
                serde_json::from_str::<Option<Currency>>(s).ok(),
                if value.is_null() {
                    Some(None)
                } else {
                    json_currency.map(Some)
                },
                "Option<Currency> door must mirror the bare door: {s:?}"
            );
            assert_eq!(
                serde_json::from_str::<Vec<Currency>>(&format!("[{s}]")).ok(),
                json_currency.map(|c| vec![c]),
                "sequence-element Currency door must mirror the bare door: {s:?}"
            );
            assert_eq!(
                serde_json::from_value::<Currency>(value.clone()).ok(),
                json_currency,
                "Value-door currency must mirror the bare door: {s:?}"
            );
            match serde_json::from_value::<Money>(value.clone()) {
                Ok(money) => {
                    let object = value
                        .as_object()
                        .expect("accepted Value-door money must be an object");
                    assert_eq!(
                        Some(money.minor_units),
                        object
                            .get("minor_units")
                            .and_then(serde_json::Value::as_i64),
                        "Value-door money must carry the named minor_units: {s:?}"
                    );
                    assert_eq!(
                        Some(money.currency),
                        match object.get("currency") {
                            Some(serde_json::Value::String(text))
                                if text.len() == 3
                                    && text.bytes().all(|b| b.is_ascii_alphabetic()) =>
                            {
                                text.parse::<Currency>().ok()
                            }
                            _ => None,
                        },
                        "Value-door money must carry the named currency: {s:?}"
                    );
                }
                Err(_) => {
                    assert!(
                        !(clean_object && field_minor.is_some() && field_currency.is_some()),
                        "Value door rejected a clean money object: {s:?}"
                    );
                    if let Some(object) = value.as_object() {
                        let known_valid = object
                            .get("minor_units")
                            .and_then(serde_json::Value::as_i64)
                            .is_some()
                            && matches!(
                                object.get("currency"),
                                Some(serde_json::Value::String(text))
                                    if text.len() == 3
                                        && text.bytes().all(|b| b.is_ascii_alphabetic())
                            );
                        assert!(
                            !known_valid || !clean_object,
                            "Value door refused valid known fields: {s:?}"
                        );
                    }
                }
            }
        }
    }

    // ── Raw i64 arithmetic against an exact i128 reference ────
    if data.len() >= 16 {
        let a = i64::from_le_bytes(data[0..8].try_into().expect("8 bytes"));
        let b = i64::from_le_bytes(data[8..16].try_into().expect("8 bytes"));
        let (a128, b128) = (i128::from(a), i128::from(b));

        let usd: Currency = "USD".parse().expect("USD is valid");
        let eur: Currency = "EUR".parse().expect("EUR is valid");
        let ma = Money {
            minor_units: a,
            currency: usd,
        };
        let mb = Money {
            minor_units: b,
            currency: usd,
        };

        assert_exact(ma.checked_add(mb), a128 + b128, usd, "checked_add");
        assert_eq!(
            ma.checked_add(mb),
            mb.checked_add(ma),
            "checked_add must commute, including refusal"
        );
        assert_exact(ma.checked_sub(mb), a128 - b128, usd, "checked_sub");
        // checked_sub undoes checked_add whenever the sum exists.
        if let Some(sum) = ma.checked_add(mb) {
            assert_eq!(sum.checked_sub(mb), Some(ma), "sub must undo add");
        }

        // Cross-currency combination refuses — never silent minor-unit math.
        let foreign = Money {
            minor_units: b,
            currency: eur,
        };
        assert_eq!(ma.checked_add(foreign), None, "cross-currency add");
        assert_eq!(ma.checked_sub(foreign), None, "cross-currency sub");
        assert_eq!(ma.min(foreign), None, "cross-currency min");
        assert_eq!(ma.partial_cmp(&foreign), None, "cross-currency cmp");

        // Same-currency ordering/min agree with the raw values.
        assert_eq!(ma.partial_cmp(&mb), Some(a.cmp(&b)), "partial_cmp");
        assert_eq!(
            ma.min(mb).map(|m| m.minor_units),
            Some(a.min(b)),
            "min must pick the smaller amount"
        );

        // Multiply/divide: fixed scalars plus the full-range second word.
        for scalar in [0i64, 1, 2, 10, 100, -1, -10, b] {
            assert_exact(
                ma.checked_mul(scalar),
                a128 * i128::from(scalar),
                usd,
                "checked_mul",
            );
        }
        for divisor in [0i64, 1, -1, 2, -3, 100, b] {
            // None iff divisor is 0 or the MIN / -1 overflow; otherwise
            // exact truncation toward zero (i128 division truncates too).
            let reference = if divisor == 0 {
                None
            } else {
                exact(a128 / i128::from(divisor))
            };
            assert_eq!(
                ma.checked_div(divisor).map(|m| m.minor_units),
                reference,
                "checked_div by {divisor}"
            );
        }

        assert_exact(ma.checked_negate(), -a128, usd, "checked_negate");
        assert_exact(ma.checked_abs(), a128.abs(), usd, "checked_abs");
        assert_eq!(ma.is_zero(), a == 0, "is_zero");

        // Unchecked negate/abs agree exactly with the checked forms
        // wherever those succeed (only i64::MIN is excluded — there
        // they panic by documented design, so the harness must not
        // call them).
        if a != i64::MIN {
            assert_eq!(ma.negate(), ma.checked_negate().expect("non-MIN negates"));
            assert_eq!(ma.abs(), ma.checked_abs().expect("non-MIN abs"));
            assert_eq!(ma.negate().negate(), ma, "negate is an involution");
            assert!(ma.abs().minor_units >= 0, "abs is non-negative");
        }

        // The serde-default stand-in is exactly zero USD, and the
        // ingest ceiling value itself is pinned: an accidental edit
        // to MAX_MINOR_UNITS must fail here, not silently re-policy
        // every ingest boundary that reads it.
        assert_eq!(Money::default(), Money::zero(usd), "Default is zero USD");
        assert_eq!(MAX_MINOR_UNITS, 1_000_000_000_000, "ceiling value pinned");

        // Exact wire shape, not just round-trip: field names, order,
        // and no extra fields — a symmetric rename of both serde
        // directions would round-trip while breaking every stored
        // and synced payload that names `minor_units`.
        assert_eq!(
            serde_json::to_string(&ma).expect("money serialises"),
            format!("{{\"minor_units\":{a},\"currency\":\"USD\"}}"),
            "money serialisation shape must stay exact"
        );

        // Exact `Value` shape and the pre-parsed door, fixed probes:
        // a float/string/overflowing/seq `minor_units` arriving as a
        // `Value` refuses exactly as it does as text, and a lowercase
        // currency canonicalises to the same amount.
        assert_eq!(
            serde_json::to_value(ma).expect("money to_value"),
            serde_json::json!({"minor_units": a, "currency": "USD"}),
            "money to_value shape must stay exact"
        );
        assert_eq!(
            serde_json::from_value::<Money>(
                serde_json::json!({"minor_units": a, "currency": "usd"})
            )
            .ok(),
            Some(ma),
            "Value-door lowercase currency must canonicalise exactly"
        );
        for bad in [
            serde_json::json!({"minor_units": 5.0, "currency": "USD"}),
            serde_json::json!({"minor_units": "5", "currency": "USD"}),
            serde_json::json!({"minor_units": u64::MAX, "currency": "USD"}),
            serde_json::json!({"currency": "USD"}),
            serde_json::json!({"minor_units": 5}),
            serde_json::json!([5, "USD"]),
            serde_json::json!(5),
            serde_json::Value::Null,
        ] {
            assert!(
                serde_json::from_value::<Money>(bad.clone()).is_err(),
                "Value-door money must refuse {bad}"
            );
        }

        // Currency as a JSON map KEY. A single key round-trips
        // exactly (escapes decoded, lowercase canonicalised, digit
        // codes refused), a minted key serialises canonically or
        // refuses, and `Money` itself can never be a key. The
        // hazard, pinned as measured: two spellings of one code in
        // a single object collapse to one entry with the later
        // amount silently overwriting the earlier, and serialising
        // a map holding both minted and canonical keys emits
        // duplicate `"USD"` keys that collapse identically on
        // reparse (and in `to_value`). No production
        // `HashMap<Currency, _>` exists today; if one appears, the
        // collapse — not this pin — is the bug to fix first.
        assert_eq!(
            serde_json::from_str::<std::collections::HashMap<Currency, i64>>(&format!(
                "{{\"USD\":{a}}}"
            ))
            .ok(),
            Some(std::collections::HashMap::from([(usd, a)])),
            "map-key currency must read exactly"
        );
        assert_eq!(
            serde_json::from_str::<std::collections::HashMap<Currency, i64>>("{\"\\u0055SD\":5}")
                .ok(),
            Some(std::collections::HashMap::from([(usd, 5)])),
            "escaped map-key currency must decode exactly"
        );
        assert!(
            serde_json::from_str::<std::collections::HashMap<Currency, i64>>("{\"U1D\":5}")
                .is_err(),
            "digit-bearing map-key currency must refuse"
        );
        assert_eq!(
            serde_json::from_str::<std::collections::HashMap<Currency, i64>>(
                "{\"usd\":100,\"USD\":200}"
            )
            .ok(),
            Some(std::collections::HashMap::from([(usd, 200)])),
            "map-key spelling collapse: later amount overwrites earlier"
        );
        assert_eq!(
            serde_json::to_string(&std::collections::HashMap::from([(
                Currency(*b"usd"),
                1i64
            )]))
            .expect("minted key serialises canonically"),
            "{\"USD\":1}",
            "minted map key must serialise as the canonical code"
        );
        assert!(
            serde_json::to_string(&std::collections::HashMap::from([(
                Currency(*b"U1D"),
                1i64
            )]))
            .is_err(),
            "digit-bearing map key must refuse to serialise"
        );
        let twin_keys = std::collections::HashMap::from([
            (Currency(*b"usd"), 100i64),
            (Currency(*b"USD"), 200i64),
        ]);
        let twin_json = serde_json::to_string(&twin_keys).expect("twin keys serialise");
        assert_eq!(
            twin_json.matches("\"USD\"").count(),
            2,
            "twin map keys must emit duplicate canonical keys: {twin_json}"
        );
        let reparsed: std::collections::HashMap<Currency, i64> =
            serde_json::from_str(&twin_json).expect("duplicate keys reparse");
        assert_eq!(reparsed.len(), 1, "twin keys collapse on reparse");
        assert!(
            matches!(reparsed.get(&usd), Some(100) | Some(200)),
            "collapsed twin amount is one of the two, the other lost"
        );
        let twin_value = serde_json::to_value(&twin_keys).expect("twin keys to_value");
        assert_eq!(
            twin_value.as_object().map(serde_json::Map::len),
            Some(1),
            "twin keys collapse in to_value too"
        );
        assert!(
            serde_json::to_string(&std::collections::HashMap::from([(ma, 1i64)])).is_err(),
            "Money must never serialise as a map key"
        );

        // Ingest ceiling: accepted iff |a| <= MAX_MINOR_UNITS, MIN included.
        let within = a128.abs() <= i128::from(MAX_MINOR_UNITS);
        assert_eq!(minor_within_ceiling(a), within, "minor_within_ceiling");
        assert_eq!(ma.within_ceiling(), within, "within_ceiling");
        assert_eq!(
            Money::try_from_minor(a, usd),
            within.then_some(ma),
            "try_from_minor must refuse exactly above the ceiling"
        );

        // from_major scales by the exponent exactly, or refuses overflow;
        // format_minor parses back to the exact minor units. Exponents
        // 0 (IDR), 2 (USD), and 3 (KWD) all exercised every iteration.
        for code in ["IDR", "USD", "KWD"] {
            let currency: Currency = code.parse().expect("known code");
            let exp = currency.minor_unit_exponent();
            assert_exact(
                Money::from_major(a, currency),
                a128 * 10i128.pow(exp),
                currency,
                "from_major",
            );
            let rendered = format_minor(a, currency);
            assert_eq!(
                parse_formatted(&rendered, exp),
                a128,
                "format_minor({a}, {code}) = {rendered:?} must round-trip"
            );
            assert_eq!(
                rendered.starts_with('-'),
                a < 0,
                "format_minor sign for {a} {code}: {rendered:?}"
            );
            // Exact canonical rendering, not just parse-back: no
            // leading zeros, fraction zero-padded to the exponent.
            assert_eq!(
                rendered,
                expected_format(a, exp),
                "format_minor({a}, {code}) must render canonically"
            );
        }

        // ── Refund claim ceiling over derived combinations ───────
        // Full-range booked/prior from the pair, quantities folded
        // into a small range so the pro-rata arm binds often; plus
        // the full-refund and exhausted-sequence corners exactly.
        let sold_qty = i64::try_from(b.unsigned_abs() % 50).expect("small") + 1;
        let refund_qty = i64::try_from(a.unsigned_abs() % 50).expect("small") + 1;
        assert_refund_ceiling(a, sold_qty, refund_qty, b);
        assert_refund_ceiling(a, sold_qty, refund_qty, b % 1_000);
        assert_eq!(
            refund_line_claim_ceiling(a, sold_qty, sold_qty, 0),
            i128::from(a.max(0)) + 1,
            "full first refund ceilings at booked + 1 exactly"
        );
        if let Some(exhausted_prior) = a.max(0).checked_add(1) {
            assert!(
                refund_line_claim_ceiling(a, sold_qty, refund_qty, exhausted_prior) <= 0,
                "exhausted sequence must refuse positive claims"
            );
        }
    }

    // ── Raw-byte (directly minted) currency ──────────────────────
    // `Currency(pub [u8; 3])` lets any caller bypass `FromStr`
    // normalisation. Whatever bytes were minted: the exponent
    // table keys on the raw bytes (lowercase `idr` is exponent 2,
    // NOT 0 — which is why producers must canonicalise), `Display`
    // is verbatim or `???` for non-UTF-8, and serialisation is
    // canonical-or-refuse — emitting `usd`/`U1D`/NUL bytes would
    // write money that reads back as another currency or fails to
    // read at all. Accepted serialisation round-trips identically.
    if data.len() >= 19 {
        let raw = [data[16], data[17], data[18]];
        let minted = Currency(raw);
        let expected_exp = match &raw {
            b"IDR" | b"JPY" | b"KRW" | b"VND" | b"CLP" | b"ISK" | b"HUF" => 0,
            b"KWD" | b"OMR" | b"BHD" | b"JOD" | b"TND" => 3,
            _ => 2,
        };
        assert_eq!(
            minted.minor_unit_exponent(),
            expected_exp,
            "exponent must key on raw bytes {raw:?}"
        );
        assert_eq!(
            minted.to_string(),
            std::str::from_utf8(&raw).unwrap_or("???"),
            "Display must be verbatim or ??? for {raw:?}"
        );
        let canonical: Option<Currency> = std::str::from_utf8(&raw)
            .ok()
            .and_then(|text| text.parse::<Currency>().ok());
        match serde_json::to_string(&minted) {
            Ok(json) => {
                let expected = canonical.expect("only canonicalisable codes serialise");
                assert_eq!(
                    json,
                    format!("\"{expected}\""),
                    "serialisation must emit the canonical code for {raw:?}"
                );
                assert_eq!(
                    serde_json::from_str::<Currency>(&json).ok(),
                    Some(expected),
                    "serialised currency must read back identically"
                );
            }
            Err(_) => {
                assert!(
                    canonical.is_none(),
                    "refused to serialise canonicalisable code {raw:?}"
                );
            }
        }
        // The same contract through Money: a minted-currency amount
        // either serialises canonically and round-trips to the
        // canonical-currency amount, or refuses to serialise.
        let amount = Money {
            minor_units: 5,
            currency: minted,
        };
        match (serde_json::to_string(&amount), canonical) {
            (Ok(json), Some(expected)) => {
                assert_eq!(
                    serde_json::from_str::<Money>(&json).ok(),
                    Some(Money {
                        minor_units: 5,
                        currency: expected,
                    }),
                    "minted-currency money must round-trip canonically: {json}"
                );
            }
            (Err(_), None) => {}
            (got, _) => panic!("money serialisation disagrees with currency: {got:?}"),
        }

        // Arithmetic identity keys on the raw bytes, exactly like
        // the exponent: same minted bytes combine with the exact
        // i128 contract, while the canonical twin (`idr` vs `IDR`)
        // is a DIFFERENT currency for add/sub/min/cmp/Eq/Hash even
        // though both serialise to the same code. Combining them
        // would mix exponent-2 and exponent-0 minor units — money
        // moved at a 100x wrong scale. Formatting and major-unit
        // scaling likewise key on the raw exponent, never a
        // canonicalised one.
        let a = i64::from_le_bytes(data[0..8].try_into().expect("8 bytes"));
        let b = i64::from_le_bytes(data[8..16].try_into().expect("8 bytes"));
        let (a128, b128) = (i128::from(a), i128::from(b));
        let minted_a = Money {
            minor_units: a,
            currency: minted,
        };
        let minted_b = Money {
            minor_units: b,
            currency: minted,
        };
        assert_exact(
            minted_a.checked_add(minted_b),
            a128 + b128,
            minted,
            "minted checked_add",
        );
        assert_exact(
            minted_a.checked_sub(minted_b),
            a128 - b128,
            minted,
            "minted checked_sub",
        );
        assert_eq!(
            minted_a.partial_cmp(&minted_b),
            Some(a.cmp(&b)),
            "minted partial_cmp must order by minor units"
        );
        assert_eq!(
            minted_a.min(minted_b).map(|m| m.minor_units),
            Some(a.min(b)),
            "minted min must pick the smaller amount"
        );
        assert_eq!(
            Money::zero(minted).currency,
            minted,
            "zero keeps minted code"
        );
        assert_eq!(
            Money::try_from_minor(a, minted).map(|m| m.currency),
            minor_within_ceiling(a).then_some(minted),
            "try_from_minor must preserve the minted code exactly"
        );
        assert_exact(
            Money::from_major(a, minted),
            a128 * 10i128.pow(expected_exp),
            minted,
            "minted from_major must scale by the raw exponent",
        );
        assert_eq!(
            format_minor(a, minted),
            expected_format(a, expected_exp),
            "format_minor must render at the raw exponent for {raw:?}"
        );
        // Scalar ops preserve the minted code exactly, like add/sub:
        // a canonicalising `checked_mul` would rescale the result
        // against the canonical exponent on every later render.
        for scalar in [0i64, 1, 2, 100, -1, b] {
            assert_exact(
                minted_a.checked_mul(scalar),
                a128 * i128::from(scalar),
                minted,
                "minted checked_mul",
            );
        }
        for divisor in [0i64, 1, -1, 2, -3, b] {
            let reference = if divisor == 0 {
                None
            } else {
                exact(a128 / i128::from(divisor))
            };
            assert_eq!(
                minted_a.checked_div(divisor),
                reference.map(|minor_units| Money {
                    minor_units,
                    currency: minted,
                }),
                "minted checked_div by {divisor} must preserve the minted code"
            );
        }
        assert_exact(
            minted_a.checked_negate(),
            -a128,
            minted,
            "minted checked_negate",
        );
        assert_exact(
            minted_a.checked_abs(),
            a128.abs(),
            minted,
            "minted checked_abs",
        );
        assert_eq!(minted_a.is_zero(), a == 0, "minted is_zero");
        assert_eq!(
            minted_a.within_ceiling(),
            minor_within_ceiling(a),
            "minted within_ceiling"
        );
        if a != i64::MIN {
            assert_eq!(
                minted_a.negate().currency,
                minted,
                "minted negate preserves the code"
            );
            assert_eq!(
                minted_a.abs().currency,
                minted,
                "minted abs preserves the code"
            );
        }

        // Format-agnostic presentations: a deserializer presenting
        // the code as str or bytes (TOML/binary-style doors) accepts
        // exactly the three-letter codes, canonicalised; numeric,
        // bool, and sequence presentations never coerce — the
        // numeric ISO code 840 is not USD money.
        assert_eq!(
            Currency::deserialize(
                serde::de::value::BytesDeserializer::<serde::de::value::Error>::new(&raw[..])
            )
            .ok(),
            canonical,
            "bytes-door currency must mirror the text door for {raw:?}"
        );
        if let Ok(text) = std::str::from_utf8(&raw) {
            assert_eq!(
                Currency::deserialize(
                    serde::de::value::StrDeserializer::<serde::de::value::Error>::new(text)
                )
                .ok(),
                canonical,
                "str-door currency must mirror the text door for {raw:?}"
            );
        }
        assert!(
            Currency::deserialize(
                serde::de::value::U64Deserializer::<serde::de::value::Error>::new(840)
            )
            .is_err(),
            "numeric currency code must never coerce"
        );
        assert!(
            Currency::deserialize(
                serde::de::value::I64Deserializer::<serde::de::value::Error>::new(840)
            )
            .is_err(),
            "signed numeric currency code must never coerce"
        );
        assert!(
            Currency::deserialize(
                serde::de::value::F64Deserializer::<serde::de::value::Error>::new(840.0)
            )
            .is_err(),
            "float currency code must never coerce"
        );
        assert!(
            Currency::deserialize(
                serde::de::value::BoolDeserializer::<serde::de::value::Error>::new(true)
            )
            .is_err(),
            "bool currency must never coerce"
        );
        assert!(
            Currency::deserialize(serde::de::value::SeqDeserializer::<
                _,
                serde::de::value::Error,
            >::new([85u8, 83, 68].into_iter()))
            .is_err(),
            "byte-sequence currency must never coerce"
        );
        if let Some(canonical) = canonical {
            if canonical != minted {
                let twin = Money {
                    minor_units: b,
                    currency: canonical,
                };
                assert_ne!(minted, canonical, "minted twin must not equal canonical");
                assert_eq!(minted_a.checked_add(twin), None, "twin add must refuse");
                assert_eq!(minted_a.checked_sub(twin), None, "twin sub must refuse");
                assert_eq!(minted_a.min(twin), None, "twin min must refuse");
                assert_eq!(
                    minted_a.partial_cmp(&twin),
                    None,
                    "twin cmp must be incomparable"
                );
                let mut seen = std::collections::HashSet::new();
                seen.insert(minted);
                assert!(
                    !seen.contains(&canonical),
                    "minted and canonical twins must hash as distinct currencies"
                );
                seen.insert(canonical);
                assert_eq!(seen.len(), 2, "both twins coexist as distinct keys");
                // The same distinctness at the Money level: equal
                // minor units under minted vs canonical codes are
                // different amounts (different exponents), so Eq
                // must refuse and a set must keep both — a
                // canonicalising PartialEq/Hash would silently
                // dedupe one amount away.
                let twin_same = Money {
                    minor_units: a,
                    currency: canonical,
                };
                assert_ne!(
                    minted_a, twin_same,
                    "minted and canonical amounts must not be equal"
                );
                let mut amounts = std::collections::HashSet::new();
                amounts.insert(minted_a);
                amounts.insert(twin_same);
                assert_eq!(amounts.len(), 2, "both twin amounts coexist in a set");
                assert!(amounts.contains(&minted_a), "set finds the minted amount");
                assert!(
                    amounts.contains(&twin_same),
                    "set finds the canonical amount"
                );
                amounts.insert(minted_a);
                assert_eq!(amounts.len(), 2, "identical minted amount dedupes");
            }
        }
    }

    // ── Refund claim ceiling over four raw words ─────────────────
    // The full i64 domain jointly: corrupt quantities (zero/negative
    // sold, refund above sold), negative booked/prior, and the
    // extremes where an i64 product would wrap.
    if data.len() >= 32 {
        let word =
            |i: usize| i64::from_le_bytes(data[i * 8..i * 8 + 8].try_into().expect("8 bytes"));
        assert_refund_ceiling(word(0), word(1), word(2), word(3));
    }
});
