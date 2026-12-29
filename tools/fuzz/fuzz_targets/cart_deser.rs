//! Fuzz target for Cart JSON deserialization — feeds arbitrary
//! JSON byte sequences to `serde_json::from_str` and checks the
//! deserialized cart against an exact money oracle.
//!
//! The canonical cart types live in `foundation` (kasirmu-core re-exports them;
//! the former `kasirmu_core::Sale` type was removed with the migration).
//!
//! Requires `kasirmu-core-fuzz` feature (adds bundled SQLite via kasirmu-core):
//!   `cargo fuzz run --features kasirmu-core-fuzz cart_deser`
//!
//! Oracle (strengthened 2026-12-29): the previous target only asserted
//! that totals which happened to compute were non-negative and in the
//! right currency, and only when BOTH `total()` and
//! `discount_amount()` returned `Some`. That passes a line total that
//! ignores the price override, multiplies by the wrong quantity,
//! returns zero for `qty == 0`, or returns a positive amount for a
//! negative quantity times a negative price; a cart total that
//! ignores either discount, applies the percentage after the fixed
//! discount, or rounds the percentage up; a discount amount that is
//! always zero or larger than the subtotal; and either figure
//! returning `None` for a perfectly valid cart (or `Some` beside a
//! refused twin). A deserialized cart bypasses the `add_line` /
//! `set_overridden_price` / discount-setter doors, so every figure is
//! now recomputed exactly in `i128` from the stored fields:
//!
//! - a line total is `Some` iff qty > 0, unit and override prices are
//!   non-negative, the override currency matches the unit currency,
//!   and `effective_price * qty` fits `i64`; then it equals that
//!   product in the unit currency (override wins over unit price);
//! - `total()` and `discount_amount()` are both `None` iff any line
//!   is corrupt as above, any line's unit currency differs from the
//!   cart currency (an in-currency override must not launder a
//!   foreign base price), or the exact subtotal exceeds `i64::MAX`
//!   (a 100% discount must not resurrect an overflowing subtotal);
//! - otherwise the payable is percent-first with truncating
//!   division, then the fixed discount (a negative persisted fixed
//!   discount reads as none) capped at the discounted payable, and
//!   `discount_amount == subtotal - total` exactly, so
//!   `subtotal == total + discount_amount` with both figures inside
//!   `[0, subtotal]`;
//! - the cart round-trips through serde unchanged, so no stored
//!   field (discount percent/label, fixed discount, course, note,
//!   modifiers, line identity) is silently dropped or rewritten.
//!
//! Raw-fidelity oracle (added 2026-12-29): the money oracle above
//! derives its expectations from the *stored* fields, so it cannot
//! see a first-parse regression that drops, defaults, or remaps a
//! declared value — the stored cart would be self-consistent and
//! round-trip cleanly while no longer being the cart that was
//! persisted. The input is therefore also re-parsed as a raw
//! `serde_json::Value` and every declared field is checked against
//! the stored cart: identity (any UUID spelling the parser accepts
//! — hyphenated, simple, braced, URN, any case — must name the
//! stored id), currency (three ASCII letters, stored uppercased),
//! line count and order, per-line id/sku (stored trimmed,
//! non-empty)/qty/prices/optionals, and the discount triple with
//! its absent-field defaults (percent 0, label none, fixed 0;
//! explicit `null` for percent/fixed is refused by production, so
//! an accepted cart never carries it). Both serde shapes are
//! covered: the derive also accepts the sequence form
//! (`[id, currency, lines, …]`, likewise per line and per `Money`,
//! trailing defaulted fields omissible), so raw fields are read by
//! name from objects and by position from arrays.
//!
//! Deliberately NOT asserted, because production does not claim
//! them (flagged for the coordinator, not invented here): unknown
//! fields are accepted and dropped at every level — there is no
//! `deny_unknown_fields` on `Cart`/`CartLine`/`Money`, so a lying
//! `total`/`tax_total` field is silently ignored (harmless for
//! money, which is always recomputed, but a forward-compatibility
//! ambiguity); the oracle pins only that unknown fields do not
//! survive re-serialisation. Duplicate line ids and duplicate SKUs
//! are preserved, never merged or refused. Course, coursing
//! status, note, and modifiers are stored verbatim — the setter
//! normalisation (`drinks` → `beverage`, trimming, lowercasing,
//! empty-clears) is bypassed by deserialization, and
//! `modifiers_json` is not validated as JSON. Any three ASCII
//! letters are a currency, ISO-4217 or not.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
use foundation::cart::{Cart, CartLine};
#[cfg(feature = "kasirmu-core-fuzz")]
use foundation::money::Money;

/// Exact reference line total in minor units, or `None` when the
/// line must fail closed. Computed in `i128`: a product of two
/// `i64`s always fits, so the only refusal left is the `i64` bound.
#[cfg(feature = "kasirmu-core-fuzz")]
fn expected_line_minor(line: &CartLine) -> Option<i64> {
    if line.qty <= 0 || line.unit_price.minor_units < 0 {
        return None;
    }
    let price = match line.overridden_price {
        Some(overridden) => {
            if overridden.minor_units < 0 || overridden.currency != line.unit_price.currency {
                return None;
            }
            overridden.minor_units
        }
        None => line.unit_price.minor_units,
    };
    let exact = i128::from(price) * i128::from(line.qty);
    i64::try_from(exact).ok()
}

/// Exact reference `(total, discount_amount)` minor units. Both are
/// `None` together on any corrupt line, foreign-currency line, or
/// subtotal overflow; both are exact figures otherwise.
#[cfg(feature = "kasirmu-core-fuzz")]
fn expected_cart_minor(cart: &Cart) -> (Option<i64>, Option<i64>) {
    // Every term is non-negative, so the running sum crossing
    // `i64::MAX` (or even `i128`, with enough huge lines) is exactly
    // the checked-add overflow production must refuse on.
    let mut subtotal: Option<i128> = Some(0);
    for line in cart.lines() {
        if line.unit_price.currency != cart.currency() {
            return (None, None);
        }
        let Some(line_minor) = expected_line_minor(line) else {
            return (None, None);
        };
        subtotal = subtotal.and_then(|acc| acc.checked_add(i128::from(line_minor)));
    }
    let Some(subtotal) = subtotal.filter(|s| *s <= i128::from(i64::MAX)) else {
        return (None, None);
    };

    // Percent first, truncating toward zero (the subtotal is
    // non-negative, so this is a floor): 10% off 999 is 899, and the
    // lost minor unit lands in the discount, never in the payable.
    let percent = i128::from(cart.discount_percent());
    let discounted = subtotal * (100 - percent) / 100;
    // A negative persisted fixed discount reads as none, the same
    // reading both production figures give it; the cap keeps the
    // payable at or above zero however large the fixed amount is.
    let fixed = i128::from(cart.fixed_discount_minor().max(0));
    let total = discounted - fixed.min(discounted);
    let discount = subtotal - total;
    (
        Some(i64::try_from(total).expect("payable within subtotal")),
        Some(i64::try_from(discount).expect("discount within subtotal")),
    )
}

/// One raw field of an accepted cart/line/money value: by name from
/// the object form, by declaration position from the sequence form
/// the derive also accepts. `None` means absent (only defaulted or
/// optional fields may be absent in an accepted cart).
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_field<'a>(
    value: &'a serde_json::Value,
    name: &str,
    index: usize,
) -> Option<&'a serde_json::Value> {
    match value {
        serde_json::Value::Object(map) => map.get(name),
        serde_json::Value::Array(seq) => seq.get(index),
        other => panic!("accepted cart field container is not object/array: {other}"),
    }
}

/// Raw integer field of an accepted cart: present, a JSON integer,
/// and inside `i64` (a float or out-of-range spelling is refused by
/// production, so it cannot appear here).
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_i64(value: &serde_json::Value, name: &str, index: usize) -> i64 {
    raw_field(value, name, index)
        .unwrap_or_else(|| panic!("accepted cart is missing raw field {name}"))
        .as_i64()
        .unwrap_or_else(|| panic!("accepted cart raw field {name} is not an i64"))
}

/// Raw optional-string field: absent or `null` reads as `None`, a
/// string is stored verbatim (no setter normalisation on this door).
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_opt_str(value: &serde_json::Value, name: &str, index: usize) -> Option<String> {
    match raw_field(value, name, index) {
        None | Some(serde_json::Value::Null) => None,
        Some(raw) => Some(
            raw.as_str()
                .unwrap_or_else(|| panic!("accepted cart raw field {name} is not a string"))
                .to_owned(),
        ),
    }
}

/// Canonical UUID digits for comparison: every spelling the UUID
/// parser accepts (hyphenated, simple, braced, URN, any case) must
/// name the same stored identity.
#[cfg(feature = "kasirmu-core-fuzz")]
fn uuid_digits(spelling: &str) -> String {
    let lower = spelling.to_ascii_lowercase();
    let bare = lower
        .strip_prefix("urn:uuid:")
        .unwrap_or(&lower)
        .trim_start_matches('{')
        .trim_end_matches('}');
    let digits: String = bare.chars().filter(|c| *c != '-').collect();
    assert!(
        digits.len() == 32 && digits.chars().all(|c| c.is_ascii_hexdigit()),
        "accepted cart carries a non-UUID identity spelling: {spelling:?}"
    );
    digits
}

/// Raw currency field: three ASCII letters, stored uppercased.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_currency_fidelity(raw: &serde_json::Value, stored: foundation::money::Currency) {
    let spelling = raw
        .as_str()
        .expect("accepted cart currency is not a string");
    assert!(
        spelling.len() == 3 && spelling.bytes().all(|b| b.is_ascii_alphabetic()),
        "accepted cart currency is not three ASCII letters: {spelling:?}"
    );
    assert_eq!(
        spelling.to_ascii_uppercase(),
        stored.to_string(),
        "stored currency diverged from the declared spelling"
    );
}

/// Raw `Money` fidelity, in either serde shape.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_money_fidelity(raw: &serde_json::Value, stored: Money) {
    assert_eq!(
        raw_i64(raw, "minor_units", 0),
        stored.minor_units,
        "stored minor_units diverged from the declared amount"
    );
    let currency = raw_field(raw, "currency", 1).expect("accepted money missing currency");
    assert_currency_fidelity(currency, stored.currency);
}

/// The serialised cart must carry exactly the schema keys at every
/// level: unknown input fields are dropped, never preserved, and no
/// schema field is omitted from the persisted form.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_serialised_keys(cart: &Cart) {
    fn keys(value: &serde_json::Value) -> Vec<String> {
        let mut keys: Vec<String> = value
            .as_object()
            .expect("serialised cart level is not an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    }
    let serialised = serde_json::to_value(cart).expect("cart serialises to a value");
    assert_eq!(
        keys(&serialised),
        [
            "currency",
            "discount_label",
            "discount_percent",
            "fixed_discount_minor",
            "id",
            "lines",
        ],
        "serialised cart keys are not exactly the schema"
    );
    for line in serialised["lines"]
        .as_array()
        .expect("serialised lines is not an array")
    {
        assert_eq!(
            keys(line),
            [
                "course",
                "coursing_status",
                "id",
                "modifiers_json",
                "note",
                "overridden_price",
                "qty",
                "sku",
                "unit_price",
            ],
            "serialised line keys are not exactly the schema"
        );
        assert_eq!(
            keys(&line["unit_price"]),
            ["currency", "minor_units"],
            "serialised money keys are not exactly the schema"
        );
        if !line["overridden_price"].is_null() {
            assert_eq!(
                keys(&line["overridden_price"]),
                ["currency", "minor_units"],
                "serialised override keys are not exactly the schema"
            );
        }
    }
}

/// Raw-vs-stored fidelity for an accepted cart (see module docs).
/// Duplicate known keys never reach here — the derive refuses them
/// (including escaped spellings of the same key) — while duplicate
/// unknown keys collapse in the raw re-parse exactly as they are
/// ignored by the typed parse, so no declared value can hide.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_raw_fidelity(input: &str, cart: &Cart) {
    let raw: serde_json::Value =
        serde_json::from_str(input).expect("accepted cart must re-parse as a raw JSON value");

    let raw_id = raw_field(&raw, "id", 0)
        .and_then(|v| v.as_str())
        .expect("accepted cart id is not a string");
    assert_eq!(
        uuid_digits(raw_id),
        uuid_digits(&cart.id().to_string()),
        "stored cart id diverged from the declared identity"
    );
    assert_currency_fidelity(
        raw_field(&raw, "currency", 1).expect("accepted cart missing currency"),
        cart.currency(),
    );

    // Discount triple: absent reads as the documented default, a
    // declared value is stored exactly (percent bounded 0..=100 by
    // its type; a negative fixed amount is stored verbatim and
    // only read as none by the totals).
    let raw_percent = raw_field(&raw, "discount_percent", 3)
        .map(|v| v.as_i64().expect("accepted discount_percent is not an i64"))
        .unwrap_or(0);
    assert!(
        (0..=100).contains(&raw_percent),
        "accepted discount_percent out of range: {raw_percent}"
    );
    assert_eq!(
        raw_percent,
        cart.discount_percent(),
        "stored discount_percent diverged from the declared value"
    );
    assert_eq!(
        raw_opt_str(&raw, "discount_label", 4).as_deref(),
        cart.discount_label(),
        "stored discount_label diverged from the declared value"
    );
    let raw_fixed = raw_field(&raw, "fixed_discount_minor", 5)
        .map(|v| {
            v.as_i64()
                .expect("accepted fixed_discount_minor is not an i64")
        })
        .unwrap_or(0);
    assert_eq!(
        raw_fixed,
        cart.fixed_discount_minor(),
        "stored fixed_discount_minor diverged from the declared value"
    );

    let raw_lines = raw_field(&raw, "lines", 2)
        .and_then(|v| v.as_array())
        .expect("accepted cart lines is not an array");
    assert_eq!(
        raw_lines.len(),
        cart.line_count(),
        "stored line count diverged from the declared lines"
    );
    for (raw_line, line) in raw_lines.iter().zip(cart.lines()) {
        let raw_line_id = raw_field(raw_line, "id", 0)
            .and_then(|v| v.as_str())
            .expect("accepted line id is not a string");
        assert_eq!(
            uuid_digits(raw_line_id),
            uuid_digits(&line.id.to_string()),
            "stored line id diverged from the declared identity"
        );
        let raw_sku = raw_field(raw_line, "sku", 1)
            .and_then(|v| v.as_str())
            .expect("accepted line sku is not a string");
        assert_eq!(
            raw_sku.trim(),
            line.sku.as_str(),
            "stored sku diverged from the declared sku"
        );
        assert!(
            !line.sku.as_str().is_empty() && line.sku.as_str().trim() == line.sku.as_str(),
            "stored sku is empty or untrimmed: {:?}",
            line.sku.as_str()
        );
        assert_eq!(
            raw_i64(raw_line, "qty", 2),
            line.qty,
            "stored qty diverged from the declared quantity"
        );
        assert_money_fidelity(
            raw_field(raw_line, "unit_price", 3).expect("accepted line missing unit_price"),
            line.unit_price,
        );
        match (
            raw_field(raw_line, "overridden_price", 4),
            line.overridden_price,
        ) {
            (None | Some(serde_json::Value::Null), None) => {}
            (Some(raw_override), Some(stored_override)) => {
                assert_money_fidelity(raw_override, stored_override);
            }
            (raw_override, stored_override) => panic!(
                "override presence diverged: raw {raw_override:?} vs stored {stored_override:?}"
            ),
        }
        assert_eq!(
            raw_opt_str(raw_line, "course", 5),
            line.course,
            "stored course diverged from the declared value"
        );
        assert_eq!(
            raw_opt_str(raw_line, "coursing_status", 6),
            line.coursing_status,
            "stored coursing_status diverged from the declared value"
        );
        assert_eq!(
            raw_opt_str(raw_line, "modifiers_json", 7),
            line.modifiers_json,
            "stored modifiers_json diverged from the declared value"
        );
        assert_eq!(
            raw_opt_str(raw_line, "note", 8),
            line.note,
            "stored note diverged from the declared value"
        );
    }

    assert_serialised_keys(cart);
}

#[cfg(feature = "kasirmu-core-fuzz")]
fn check_cart(cart: &Cart) {
    for line in cart.lines() {
        assert_eq!(
            line.total(),
            expected_line_minor(line).map(|minor_units| Money {
                minor_units,
                currency: line.unit_price.currency,
            }),
            "line total must be exactly effective_price * qty, \
             refusing corrupt lines: {line:?}"
        );
    }

    let (expected_total, expected_discount) = expected_cart_minor(cart);
    assert_eq!(
        cart.total(),
        expected_total.map(|minor_units| Money {
            minor_units,
            currency: cart.currency(),
        }),
        "cart total must be the exact percent-first, fixed-capped \
         payable, refusing corrupt/foreign/overflowing carts: {cart:?}"
    );
    assert_eq!(
        cart.discount_amount(),
        expected_discount.map(|minor_units| Money {
            minor_units,
            currency: cart.currency(),
        }),
        "discount amount must conserve exactly against the subtotal: {cart:?}"
    );

    // Serde must not silently drop or rewrite any stored field: a
    // persisted cart that reloads as a different cart has lost money
    // or metadata without any door refusing it.
    let json = serde_json::to_string(cart).expect("cart serialises");
    let restored: Cart = serde_json::from_str(&json).expect("serialised cart deserialises");
    assert_eq!(&restored, cart, "cart must round-trip through serde");
}

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        // Attempt to deserialize a Cart from arbitrary JSON.
        // This must never panic — only return Err or Ok — and an
        // accepted cart must satisfy the exact oracle above.
        if let Ok(cart) = serde_json::from_str::<Cart>(s) {
            check_cart(&cart);
            check_raw_fidelity(s, &cart);
        }
    }
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz cart_deser
});
