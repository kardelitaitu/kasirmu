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
//! (`[id, currency, lines, …]`, likewise per line, trailing
//! defaulted fields omissible), so raw fields are read by name from
//! objects and by position from arrays. `Money` is the exception:
//! its hand-written deserializer is map-only, so a sequence-form
//! amount (`[500, "IDR"]`) is refused at unit and override level
//! alike and the structural oracle below pins that refusal.
//!
//! Refusal-side structural oracle (added 2026-12-30): the raw
//! re-parse above collapses duplicate object keys (last wins) and
//! reads sequence fields by position, so it cannot see two
//! acceptance widenings — a duplicate known key at cart/line/money
//! level (including an escaped spelling of the same key, and
//! defaulted fields such as `course`) silently resolving last-wins
//! instead of refusing, and a sequence form carrying extra trailing
//! elements that are silently dropped. Both are refused today
//! (derive `duplicate field`; trailing elements surface as trailing
//! characters). The input is therefore also scanned as a
//! duplicate-preserving raw tree (map entries in declaration order,
//! keys already unescaped by the parser) and an accepted cart must
//! carry each known key at most once per level and sequence lengths
//! inside the schema range (cart 3..=6, line 5..=9; trailing
//! defaulted fields omissible) and every `Money` in object form.
//! The scan is path-aware:
//! duplicate unknown keys, and known names duplicated inside an
//! unknown field's value, remain accepted exactly as production
//! accepts them today — the oracle pins refusal of declared-schema
//! ambiguity, not a stricter JSON dialect.
//!
//! Path-aware raw tree (fixed 2026-12-30): production skips an
//! unknown field's value with `IgnoredAny`, and that skip is laxer
//! than materialising the value — it accepts nesting hundreds of
//! arrays deep, numbers outside `f64` range (`5e1000`, a 400-digit
//! integer), invalid UTF-8 inside a string, and lone-surrogate
//! escapes, all of which a `serde_json::Value` re-parse refuses.
//! An oracle that materialises unknown values therefore panics on
//! accepted carts: false crashes that mask real findings in Fuzz
//! Nightly (the depth case first, then `5e1000` in a line-level
//! unknown field in run 52735058408). The raw tree now follows
//! only declared schema paths (cart / lines / line / money, by
//! name from objects and by position from sequences) and collapses
//! every unknown field's value via `IgnoredAny` — the same skip
//! production performs — so no declared field can hide in a
//! collapsed subtree and the oracle is exactly as strict as the
//! door it judges, no stricter.
//!
//! Byte door (added 2026-12-30): the target feeds the raw fuzz
//! bytes to `serde_json::from_slice` instead of skipping non-UTF-8
//! input. An accepted byte cart always runs the money/round-trip
//! oracle; the raw-fidelity oracle additionally runs when the bytes
//! are UTF-8. Non-UTF-8 can only survive inside a skipped unknown
//! field (known strings refuse it), so no declared value escapes
//! fidelity that way. Exponent/float integer spellings (`1e2`,
//! `2.0`, `-0`), a BOM prefix, and trailing data after the cart
//! are refused today and seeded; an accepted cart must also
//! round-trip through `serde_json::Value` (`to_value`/`from_value`
//! twin door), not only through text.
//!
//! Mutation-door oracle (added 2026-12-30): a deserialized cart is
//! not read-only in production — a held cart is reloaded and then
//! edited through `add_line` / `remove_sku` / the discount setters /
//! `set_overridden_price` and the course/status/modifier/note
//! setters. The read oracle above cannot see a door that mutates on
//! refusal, appends by rewriting existing lines, removes only the
//! first duplicate SKU, matches a padded SKU against the trimmed
//! stored one, leaves a fixed discount beside a fresh percentage
//! (or a stale label beside no discount), or lets a
//! foreign-currency line or override in. Every accepted cart is
//! therefore cloned through each door deterministically: refusals
//! must leave the clone identical, successes must change exactly
//! the documented fields, and totals after every door must still
//! equal the exact oracle — a corrupt line keeps the whole cart
//! fail-closed until it is removed. Setter normalisation is
//! asserted only where the setter documents it (`drinks` ->
//! `beverage`, status trim/lowercase, blank clears);
//! deserialization itself remains verbatim, as noted below.
//!
//! Metamorphic refusal oracle (added 2026-12-31): the corpus seeds
//! for refused spellings are toothless on their own — a refused
//! input passes the target vacuously, so a parser that started
//! coercing a string/bool/integral-float/null money field
//! (`"qty":"10"`, `"minor_units":10.0`), reading a case-variant
//! key (`Qty`, `Discount_percent`) as the declared field, wrapping
//! a non-array `lines`, or accepting a prefix of the serialised
//! cart (trailing data, BOM, one-byte truncation — the last had no
//! seed at all) would pass every seed whose stored cart stayed
//! self-consistent. Every accepted cart's own serialisation is
//! therefore mutated deterministically and each mutation must
//! refuse at BOTH serde doors (text and `Value`, which need not
//! coerce alike): money numerics replaced by string/float/bool/
//! null, required keys renamed to a case variant, currency
//! replaced by a number/bool/null, and `lines` replaced by an
//! object/string/null or a bare line object. A case-variant of a
//! defaulted money key added beside the real key must refuse or
//! leave the cart identical (never override the declared value;
//! plain unknown-field refusal is not asserted, see below). The
//! converse respelling must stay accepted and identical: keys in
//! reverse order with the first letter `\uXXXX`-escaped and
//! whitespace between tokens, at every level. The mutation-door
//! oracle also covers the doors it previously skipped:
//! `lines_mut` corruption (qty zeroed or unit currency made
//! foreign through the mutable slice must fail closed, reversing
//! the lines must preserve the exact totals), `remove_sku` with a
//! case-flipped SKU (must refuse, never remove the stored line),
//! `add_line` carrying a foreign-currency override on an
//! in-currency unit price (appends, but totals fail closed — the
//! override is not laundered), and `set_fixed_discount(0, label)`
//! clearing the label.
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
//! letters are a currency, ISO-4217 or not. Foundation-level
//! `add_line`/`set_overridden_price` check currency only; the
//! negative-price refusal lives in the POS helper layer above
//! them, so this oracle pins neither acceptance nor refusal of a
//! negative price at the foundation door — totals fail closed
//! either way, which the money oracle does assert.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
use foundation::cart::{Cart, CartError, CartLine, CartLineError};
#[cfg(feature = "kasirmu-core-fuzz")]
use foundation::money::{Currency, Money};
#[cfg(feature = "kasirmu-core-fuzz")]
use foundation::percentage::Percentage;
#[cfg(feature = "kasirmu-core-fuzz")]
use foundation::sku::Sku;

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

/// One raw field of an accepted cart/line/money node: by name from
/// the object form, by declaration position from the sequence form
/// the derive also accepts. `None` means absent (only defaulted or
/// optional fields may be absent in an accepted cart).
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_field<'a>(node: &'a RawNode, name: &str, index: usize) -> Option<&'a RawNode> {
    match node {
        RawNode::Map(entries) => entries
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value),
        RawNode::Seq(items) => items.get(index),
        RawNode::Scalar(_) => None,
    }
}

/// Scalar payload of a raw node, when it is one.
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_scalar(node: &RawNode) -> Option<&serde_json::Value> {
    match node {
        RawNode::Scalar(value) => Some(value),
        RawNode::Map(_) | RawNode::Seq(_) => None,
    }
}

/// Raw integer field of an accepted cart: present, a JSON integer,
/// and inside `i64` (a float/exponent or out-of-range spelling is
/// refused by production, so it cannot appear here).
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_i64(node: &RawNode, name: &str, index: usize) -> i64 {
    raw_field(node, name, index)
        .and_then(raw_scalar)
        .and_then(serde_json::Value::as_i64)
        .unwrap_or_else(|| panic!("accepted cart raw field {name} is not an i64"))
}

/// Raw optional-string field: absent or `null` reads as `None`, a
/// string is stored verbatim (no setter normalisation on this door).
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_opt_str(node: &RawNode, name: &str, index: usize) -> Option<String> {
    match raw_field(node, name, index) {
        None => None,
        Some(raw) => match raw_scalar(raw) {
            Some(serde_json::Value::Null) => None,
            Some(value) => Some(
                value
                    .as_str()
                    .unwrap_or_else(|| panic!("accepted cart raw field {name} is not a string"))
                    .to_owned(),
            ),
            None => panic!("accepted cart raw field {name} is not a string"),
        },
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
fn assert_currency_fidelity(raw: &RawNode, stored: foundation::money::Currency) {
    let spelling = raw_scalar(raw)
        .and_then(serde_json::Value::as_str)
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
fn assert_money_fidelity(raw: &RawNode, stored: Money) {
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

/// Duplicate-preserving raw JSON tree serving both raw oracles:
/// map entries keep declaration order and duplicates (keys arrive
/// unescaped, so an escaped spelling of a known key is the same
/// entry), sequences keep every element, and declared scalar
/// fields carry their value for the fidelity oracle.
///
/// Path-aware materialisation: only declared schema paths are
/// walked (cart, its `lines`, each line, each money amount).
/// An unknown field's value is collapsed via `IgnoredAny` — the
/// same skip production performs — and reads as `Scalar(Null)`.
/// Materialising it instead would make the oracle stricter than
/// production: the skip accepts deep nesting, numbers outside
/// `f64` range, invalid UTF-8 in strings, and lone-surrogate
/// escapes that a value parse refuses, so the oracle panicked on
/// accepted carts (see module docs). Collapsing cannot hide a
/// declared field: the structural scan follows only schema paths,
/// and a known name inside an unknown value is not schema.
#[cfg(feature = "kasirmu-core-fuzz")]
#[derive(Debug)]
enum RawNode {
    Map(Vec<(String, RawNode)>),
    Seq(Vec<RawNode>),
    Scalar(serde_json::Value),
}

/// Which schema level a raw node sits at, deciding which of its
/// children are declared fields worth materialising.
#[cfg(feature = "kasirmu-core-fuzz")]
#[derive(Clone, Copy)]
enum RawContext {
    Cart,
    Lines,
    Line,
    Money,
    /// A declared scalar field (id, sku, qty, label, ...).
    Scalar,
    /// An unknown field's value, or content production refuses
    /// structurally (extra sequence elements, sequence-form money
    /// elements, a container where a scalar belongs): collapsed so
    /// the structural/fidelity assertions report the shape instead
    /// of the re-parse dying on a value production never reads.
    Ignored,
}

/// The context of one child of `parent`, addressed by name from a
/// map or by declaration position from a sequence.
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_child_context(parent: RawContext, key: Option<&str>, index: Option<usize>) -> RawContext {
    use RawContext::{Cart, Ignored, Line, Lines, Money, Scalar};
    match parent {
        Cart => match (key, index) {
            (Some("lines"), _) | (None, Some(2)) => Lines,
            (Some(name), _) if CART_KEYS.contains(&name) => Scalar,
            (None, Some(position)) if position < CART_KEYS.len() => Scalar,
            _ => Ignored,
        },
        Lines => match index {
            Some(_) => Line,
            None => Ignored,
        },
        Line => match (key, index) {
            (Some("unit_price" | "overridden_price"), _) | (None, Some(3 | 4)) => Money,
            (Some(name), _) if LINE_KEYS.contains(&name) => Scalar,
            (None, Some(position)) if position < LINE_KEYS.len() => Scalar,
            _ => Ignored,
        },
        Money => match key {
            Some(name) if MONEY_KEYS.contains(&name) => Scalar,
            _ => Ignored,
        },
        Scalar | Ignored => Ignored,
    }
}

#[cfg(feature = "kasirmu-core-fuzz")]
struct RawSeed(RawContext);

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> serde::de::DeserializeSeed<'de> for RawSeed {
    type Value = RawNode;

    fn deserialize<D>(self, deserializer: D) -> Result<RawNode, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if matches!(self.0, RawContext::Ignored) {
            let _ = <serde::de::IgnoredAny as serde::Deserialize>::deserialize(deserializer)?;
            return Ok(RawNode::Scalar(serde_json::Value::Null));
        }
        deserializer.deserialize_any(RawVisitor(self.0))
    }
}

#[cfg(feature = "kasirmu-core-fuzz")]
struct RawVisitor(RawContext);

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> serde::de::Visitor<'de> for RawVisitor {
    type Value = RawNode;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_map<A>(self, mut access: A) -> Result<RawNode, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut entries = Vec::new();
        while let Some(key) = access.next_key::<String>()? {
            let child = raw_child_context(self.0, Some(&key), None);
            let value = access.next_value_seed(RawSeed(child))?;
            entries.push((key, value));
        }
        Ok(RawNode::Map(entries))
    }

    fn visit_seq<A>(self, mut access: A) -> Result<RawNode, A::Error>
    where
        A: serde::de::SeqAccess<'de>,
    {
        let mut items = Vec::new();
        while let Some(value) =
            access.next_element_seed(RawSeed(raw_child_context(self.0, None, Some(items.len()))))?
        {
            items.push(value);
        }
        Ok(RawNode::Seq(items))
    }

    fn visit_bool<E>(self, value: bool) -> Result<RawNode, E> {
        Ok(RawNode::Scalar(serde_json::Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<RawNode, E> {
        Ok(RawNode::Scalar(serde_json::Value::from(value)))
    }

    fn visit_u64<E>(self, value: u64) -> Result<RawNode, E> {
        Ok(RawNode::Scalar(serde_json::Value::from(value)))
    }

    fn visit_f64<E>(self, value: f64) -> Result<RawNode, E> {
        // JSON numbers are finite, so the conversion holds; a
        // float/exponent spelling stays a float scalar, which the
        // fidelity oracle refuses to read as an integer.
        let number = serde_json::Number::from_f64(value)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null);
        Ok(RawNode::Scalar(number))
    }

    fn visit_str<E>(self, value: &str) -> Result<RawNode, E> {
        Ok(RawNode::Scalar(serde_json::Value::from(value)))
    }

    fn visit_string<E>(self, value: String) -> Result<RawNode, E> {
        Ok(RawNode::Scalar(serde_json::Value::from(value)))
    }

    fn visit_unit<E>(self) -> Result<RawNode, E> {
        Ok(RawNode::Scalar(serde_json::Value::Null))
    }
}

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> serde::Deserialize<'de> for RawNode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        serde::de::DeserializeSeed::deserialize(RawSeed(RawContext::Cart), deserializer)
    }
}

/// Schema keys per level, in declaration order (the sequence-form
/// positions the fidelity oracle reads by index).
#[cfg(feature = "kasirmu-core-fuzz")]
const CART_KEYS: [&str; 6] = [
    "id",
    "currency",
    "lines",
    "discount_percent",
    "discount_label",
    "fixed_discount_minor",
];
#[cfg(feature = "kasirmu-core-fuzz")]
const LINE_KEYS: [&str; 9] = [
    "id",
    "sku",
    "qty",
    "unit_price",
    "overridden_price",
    "course",
    "coursing_status",
    "modifiers_json",
    "note",
];
#[cfg(feature = "kasirmu-core-fuzz")]
const MONEY_KEYS: [&str; 2] = ["minor_units", "currency"];

/// An accepted level must declare each known key at most once:
/// a duplicate known key is ambiguous money/identity input the
/// derive refuses today, never a last-wins resolution. Duplicate
/// unknown keys stay accepted (see module docs).
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_no_duplicate_known(entries: &[(String, RawNode)], known: &[&str], level: &str) {
    for key in known {
        assert!(
            entries.iter().filter(|(name, _)| name == key).count() <= 1,
            "accepted {level} carries duplicate known key {key:?}"
        );
    }
}

/// Money level: object form only, no duplicate known keys. The
/// hand-written `Money` deserializer refuses the sequence form
/// (`[minor_units, currency]`) so an array minted for another
/// context cannot be read as an amount; an accepted sequence-form
/// amount at unit or override level is therefore a crash here.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_money_structure(node: &RawNode) {
    match node {
        RawNode::Map(entries) => assert_no_duplicate_known(entries, &MONEY_KEYS, "money"),
        RawNode::Seq(_) => panic!("accepted money in sequence form; Money is map-only"),
        RawNode::Scalar(_) => panic!("accepted money is not an object"),
    }
}

/// Line level: no duplicate known keys; sequence form carries the
/// five required fields plus omissible trailing defaulted fields,
/// never a tenth element.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_line_structure(node: &RawNode) {
    match node {
        RawNode::Map(entries) => assert_no_duplicate_known(entries, &LINE_KEYS, "line"),
        RawNode::Seq(items) => assert!(
            (5..=LINE_KEYS.len()).contains(&items.len()),
            "accepted line sequence length {} outside schema range",
            items.len()
        ),
        RawNode::Scalar(_) => panic!("accepted line is not an object/array"),
    }
    let unit_price = raw_field(node, "unit_price", 3).expect("accepted line missing unit_price");
    check_money_structure(unit_price);
    // An absent or `null` override is legitimate; a present one is
    // held to the money shape.
    if let Some(overridden @ (RawNode::Map(_) | RawNode::Seq(_))) =
        raw_field(node, "overridden_price", 4)
    {
        check_money_structure(overridden);
    }
}

/// Cart level: no duplicate known keys; sequence form carries the
/// three required fields plus omissible trailing defaulted fields,
/// never a seventh element. Only the declared `lines` are walked —
/// unknown fields' values are not schema, however they spell.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_cart_structure(node: &RawNode) {
    match node {
        RawNode::Map(entries) => assert_no_duplicate_known(entries, &CART_KEYS, "cart"),
        RawNode::Seq(items) => assert!(
            (3..=CART_KEYS.len()).contains(&items.len()),
            "accepted cart sequence length {} outside schema range",
            items.len()
        ),
        RawNode::Scalar(_) => panic!("accepted cart is not an object/array"),
    }
    match raw_field(node, "lines", 2) {
        Some(RawNode::Seq(lines)) => {
            for line in lines {
                check_line_structure(line);
            }
        }
        _ => panic!("accepted cart lines is not an array"),
    }
}

/// Raw-vs-stored fidelity plus refusal-side structure for an
/// accepted cart (see module docs), from one path-aware raw
/// re-parse: duplicate known keys, extra sequence elements, and
/// sequence-form money must stay refused, so their presence in an
/// accepted cart is a crash, and every declared field must match
/// the stored cart. Duplicate unknown keys are preserved by the
/// tree but ignored by both parses, exactly as production ignores
/// them, so no declared value can hide behind one.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_raw_fidelity(input: &str, cart: &Cart) {
    let raw: RawNode =
        serde_json::from_str(input).expect("accepted cart must re-parse as a raw JSON tree");
    check_cart_structure(&raw);

    let raw_id = raw_field(&raw, "id", 0)
        .and_then(raw_scalar)
        .and_then(serde_json::Value::as_str)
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
        .map(|v| {
            raw_scalar(v)
                .and_then(serde_json::Value::as_i64)
                .expect("accepted discount_percent is not an i64")
        })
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
            raw_scalar(v)
                .and_then(serde_json::Value::as_i64)
                .expect("accepted fixed_discount_minor is not an i64")
        })
        .unwrap_or(0);
    assert_eq!(
        raw_fixed,
        cart.fixed_discount_minor(),
        "stored fixed_discount_minor diverged from the declared value"
    );

    let raw_lines = match raw_field(&raw, "lines", 2) {
        Some(RawNode::Seq(items)) => items,
        _ => panic!("accepted cart lines is not an array"),
    };
    assert_eq!(
        raw_lines.len(),
        cart.line_count(),
        "stored line count diverged from the declared lines"
    );
    for (raw_line, line) in raw_lines.iter().zip(cart.lines()) {
        let raw_line_id = raw_field(raw_line, "id", 0)
            .and_then(raw_scalar)
            .and_then(serde_json::Value::as_str)
            .expect("accepted line id is not a string");
        assert_eq!(
            uuid_digits(raw_line_id),
            uuid_digits(&line.id.to_string()),
            "stored line id diverged from the declared identity"
        );
        let raw_sku = raw_field(raw_line, "sku", 1)
            .and_then(raw_scalar)
            .and_then(serde_json::Value::as_str)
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
            (None | Some(RawNode::Scalar(serde_json::Value::Null)), None) => {}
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

/// Exact total/discount oracle for any cart state, deserialized or
/// reached through a mutation door below.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_totals_exact(cart: &Cart) {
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
}

/// A currency guaranteed foreign to `currency`.
#[cfg(feature = "kasirmu-core-fuzz")]
fn foreign_currency(currency: Currency) -> Currency {
    if currency == Currency(*b"IDR") {
        Currency(*b"USD")
    } else {
        Currency(*b"IDR")
    }
}

/// Line-level mutation doors on a deserialized line (see module
/// docs): foreign override refused without mutating, zero override
/// exact against the line oracle, documented setter normalisation.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_line_doors(line: &CartLine) {
    let foreign = foreign_currency(line.unit_price.currency);
    let mut mutated = line.clone();
    match mutated.set_overridden_price(Money {
        minor_units: 1,
        currency: foreign,
    }) {
        Err(CartError::CurrencyMismatch { cart, line: got }) => {
            assert_eq!(cart, line.unit_price.currency.to_string());
            assert_eq!(got, foreign.to_string());
        }
        other => panic!("foreign override must refuse CurrencyMismatch, got {other:?}"),
    }
    assert_eq!(&mutated, line, "refused override must not mutate the line");

    let zero = Money {
        minor_units: 0,
        currency: line.unit_price.currency,
    };
    let mut mutated = line.clone();
    mutated
        .set_overridden_price(zero)
        .expect("zero override in the unit currency is a legitimate comp");
    assert_eq!(mutated.overridden_price, Some(zero));
    assert_eq!(
        mutated.total(),
        expected_line_minor(&mutated).map(|minor_units| Money {
            minor_units,
            currency: line.unit_price.currency,
        }),
        "zero-override line total must stay exact, corrupt qty/unit still refusing"
    );

    let mut mutated = line.clone();
    mutated.set_course(Some(" drinks "));
    assert_eq!(mutated.course.as_deref(), Some("beverage"));
    mutated.set_course(Some("   "));
    assert_eq!(mutated.course, None, "blank course clears");
    mutated.set_coursing_status(Some(" FIRED "));
    assert_eq!(mutated.coursing_status(), Some("fired"));
    mutated.set_coursing_status(Some(""));
    assert_eq!(mutated.coursing_status(), None, "blank status clears");
    mutated.set_modifiers(Some("  ".to_owned()));
    assert_eq!(mutated.modifiers_json, None, "blank modifiers clear");
    mutated.set_modifiers(Some(" [] ".to_owned()));
    assert_eq!(
        mutated.modifiers_json.as_deref(),
        Some(" [] "),
        "non-blank modifiers are stored verbatim"
    );
    mutated.set_note(Some("  ".to_owned()));
    assert_eq!(mutated.note, None, "blank note clears");
    mutated.set_note(Some(" less ice ".to_owned()));
    assert_eq!(
        mutated.note.as_deref(),
        Some(" less ice "),
        "non-blank note is stored verbatim"
    );
}

/// Cart-level mutation doors on a deserialized cart (see module
/// docs). Deterministic clones only; the accepted cart itself is
/// never mutated.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_mutation_doors(cart: &Cart) {
    assert_eq!(
        i64::from(cart.discount_percentage().get()),
        cart.discount_percent(),
        "discount_percentage and discount_percent accessors diverged"
    );
    let foreign = foreign_currency(cart.currency());

    // Foreign line refused, cart identical afterwards.
    let mut mutated = cart.clone();
    let foreign_line = CartLine::new(
        Sku::new("FUZZ-ORACLE-FOREIGN"),
        1,
        Money {
            minor_units: 1,
            currency: foreign,
        },
    );
    match mutated.add_line(foreign_line) {
        Err(CartError::CurrencyMismatch { cart: got, line }) => {
            assert_eq!(got, cart.currency().to_string());
            assert_eq!(line, foreign.to_string());
        }
        other => panic!("foreign add_line must refuse CurrencyMismatch, got {other:?}"),
    }
    assert_eq!(&mutated, cart, "refused foreign add_line must not mutate");

    // In-currency line appends exactly; existing lines untouched and
    // totals still exact (a corrupt cart stays fail-closed).
    let mut mutated = cart.clone();
    let added = CartLine::new(
        Sku::new("FUZZ-ORACLE-ADD"),
        2,
        Money {
            minor_units: 3,
            currency: cart.currency(),
        },
    );
    let added_id = added.id;
    assert_eq!(
        mutated.add_line(added).expect("in-currency add_line"),
        added_id,
        "add_line must return the appended line id"
    );
    assert_eq!(mutated.line_count(), cart.line_count() + 1);
    assert_eq!(
        &mutated.lines()[..cart.line_count()],
        cart.lines(),
        "add_line must append, not rewrite existing lines"
    );
    assert_eq!(
        mutated.lines()[cart.line_count()].sku.as_str(),
        "FUZZ-ORACLE-ADD"
    );
    assert_totals_exact(&mutated);

    // Absent SKU refused without mutating.
    let mut absent = "FUZZ-ORACLE-ABSENT".to_owned();
    while cart.lines().iter().any(|line| line.sku.as_str() == absent) {
        absent.push('X');
    }
    let mut mutated = cart.clone();
    match mutated.remove_sku(&absent) {
        Err(CartError::SkuNotInCart(sku)) => assert_eq!(sku, absent),
        other => panic!("absent remove_sku must refuse SkuNotInCart, got {other:?}"),
    }
    assert_eq!(&mutated, cart, "refused remove_sku must not mutate");

    if let Some(first) = cart.lines().first() {
        // Exact match only: a padded spelling must not remove the
        // trimmed stored SKU.
        let padded = format!(" {} ", first.sku.as_str());
        let mut mutated = cart.clone();
        assert!(
            matches!(mutated.remove_sku(&padded), Err(CartError::SkuNotInCart(_))),
            "remove_sku must not match a padded sku against the trimmed stored sku"
        );
        assert_eq!(&mutated, cart, "padded remove_sku must not mutate");

        // Case-flipped SKU must not remove the stored line: SKU
        // identity is exact, never case-folded.
        let flipped: String = first
            .sku
            .as_str()
            .chars()
            .map(|c| {
                if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect();
        if flipped != first.sku.as_str()
            && !cart.lines().iter().any(|line| line.sku.as_str() == flipped)
        {
            let mut mutated = cart.clone();
            assert!(
                matches!(
                    mutated.remove_sku(&flipped),
                    Err(CartError::SkuNotInCart(_))
                ),
                "remove_sku must not case-fold {flipped:?} onto the stored sku",
            );
            assert_eq!(&mutated, cart, "case-flipped remove_sku must not mutate");
        }

        // Present SKU removes every duplicate, in order, exactly.
        let sku = first.sku.as_str().to_owned();
        let occurrences = cart
            .lines()
            .iter()
            .filter(|line| line.sku.as_str() == sku)
            .count();
        let mut mutated = cart.clone();
        assert_eq!(
            mutated.remove_sku(&sku).expect("present sku removes"),
            occurrences,
            "remove_sku must remove and count every duplicate"
        );
        let remaining: Vec<CartLine> = cart
            .lines()
            .iter()
            .filter(|line| line.sku.as_str() != sku)
            .cloned()
            .collect();
        assert_eq!(
            mutated.lines(),
            remaining.as_slice(),
            "remove_sku must keep exactly the other lines, in order"
        );
        assert_totals_exact(&mutated);

        check_line_doors(first);
    }

    // Percentage setter clears the fixed discount; zero percent
    // clears the label too, however stale the persisted label was.
    let mut mutated = cart.clone();
    mutated.set_discount(
        Percentage::new(37).expect("37 is in range"),
        Some("oracle".to_owned()),
    );
    assert_eq!(mutated.discount_percent(), 37);
    assert_eq!(
        mutated.fixed_discount_minor(),
        0,
        "set_discount must clear the fixed discount"
    );
    assert_eq!(mutated.discount_label(), Some("oracle"));
    assert_eq!(mutated.lines(), cart.lines());
    assert_totals_exact(&mutated);

    let mut mutated = cart.clone();
    mutated.set_discount(Percentage::zero(), Some("oracle".to_owned()));
    assert_eq!(
        (
            mutated.discount_percent(),
            mutated.fixed_discount_minor(),
            mutated.discount_label()
        ),
        (0, 0, None),
        "zero percent must clear fixed discount and label"
    );
    assert_totals_exact(&mutated);

    // Fixed setter clamps negative to none (label cleared) and
    // leaves the percentage alone; an unbounded fixed amount is
    // stored exactly and capped only by the totals oracle.
    let mut mutated = cart.clone();
    mutated.set_fixed_discount(-7, Some("oracle".to_owned()));
    assert_eq!(mutated.fixed_discount_minor(), 0);
    assert_eq!(mutated.discount_label(), None);
    assert_eq!(
        mutated.discount_percent(),
        cart.discount_percent(),
        "set_fixed_discount must leave the percentage alone"
    );
    assert_totals_exact(&mutated);

    let mut mutated = cart.clone();
    mutated.set_fixed_discount(i64::MAX, Some("oracle".to_owned()));
    assert_eq!(mutated.fixed_discount_minor(), i64::MAX);
    assert_eq!(mutated.discount_label(), Some("oracle"));
    assert_eq!(mutated.discount_percent(), cart.discount_percent());
    assert_totals_exact(&mutated);

    // `lines_mut` is a production door too: corrupting a line
    // through the mutable slice (zeroed qty, foreign unit
    // currency) must fail the totals closed, and merely reversing
    // the lines must preserve them exactly.
    if cart.line_count() > 0 {
        let mut mutated = cart.clone();
        mutated.lines_mut()[0].qty = 0;
        assert_eq!(
            (mutated.total(), mutated.discount_amount()),
            (None, None),
            "qty zeroed through lines_mut must fail closed"
        );
        let mut mutated = cart.clone();
        mutated.lines_mut()[0].unit_price.currency = foreign;
        assert_eq!(
            (mutated.total(), mutated.discount_amount()),
            (None, None),
            "foreign unit currency through lines_mut must fail closed"
        );
        let mut mutated = cart.clone();
        mutated.lines_mut().reverse();
        assert_eq!(
            (mutated.total(), mutated.discount_amount()),
            (cart.total(), cart.discount_amount()),
            "reversing lines through lines_mut must preserve totals"
        );
        assert_totals_exact(&mutated);
    }

    // A line whose unit price is in-currency but whose override is
    // foreign appends through `add_line` (which checks the unit
    // currency); the totals must then fail closed, never launder
    // the foreign override into a payable.
    let mut mutated = cart.clone();
    let mut laundered = CartLine::new(
        Sku::new("FUZZ-ORACLE-OVERRIDE"),
        1,
        Money {
            minor_units: 100,
            currency: cart.currency(),
        },
    );
    laundered.overridden_price = Some(Money {
        minor_units: 1,
        currency: foreign,
    });
    mutated
        .add_line(laundered)
        .expect("in-currency unit price appends");
    assert_eq!(
        (mutated.total(), mutated.discount_amount()),
        (None, None),
        "foreign override must fail closed after add_line"
    );

    // Zero fixed discount clears the label exactly as a clamped
    // negative does, leaving the percentage alone.
    let mut mutated = cart.clone();
    mutated.set_fixed_discount(0, Some("oracle".to_owned()));
    assert_eq!(
        (mutated.fixed_discount_minor(), mutated.discount_label()),
        (0, None),
        "zero fixed discount must clear the label"
    );
    assert_eq!(mutated.discount_percent(), cart.discount_percent());
    assert_totals_exact(&mutated);

    // Fallible line constructor refuses non-positive quantities
    // instead of minting a corrupt line.
    for qty in [0, -1, i64::MIN] {
        match CartLine::try_new(
            Sku::new("FUZZ-ORACLE-QTY"),
            qty,
            Money::zero(cart.currency()),
        ) {
            Err(CartLineError::NonPositiveQty(got)) => assert_eq!(got, qty),
            other => panic!("try_new qty {qty} must refuse NonPositiveQty, got {other:?}"),
        }
    }
}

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
        None => String::new(),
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
fn check_metamorphic_refusals(cart: &Cart) {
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

    assert_totals_exact(cart);
    check_mutation_doors(cart);
    check_metamorphic_refusals(cart);

    // Serde must not silently drop or rewrite any stored field: a
    // persisted cart that reloads as a different cart has lost money
    // or metadata without any door refusing it.
    let json = serde_json::to_string(cart).expect("cart serialises");
    let restored: Cart = serde_json::from_str(&json).expect("serialised cart deserialises");
    assert_eq!(&restored, cart, "cart must round-trip through serde");
    // Twin door: the same cart through a `serde_json::Value` must
    // restore identically — the map-only `Money`, range-checked
    // `Percentage`, and validating `Sku`/`Currency` deserializers
    // must not diverge between text and value inputs.
    let value = serde_json::to_value(cart).expect("cart serialises to a value");
    let restored_value: Cart =
        serde_json::from_value(value).expect("serialised cart value deserialises");
    assert_eq!(
        &restored_value, cart,
        "cart must round-trip through serde_json::Value"
    );
}

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    // Deserialize a Cart from arbitrary bytes. This must never
    // panic — only return Err or Ok — and an accepted cart must
    // satisfy the exact oracle above. Non-UTF-8 bytes can only be
    // accepted inside a skipped unknown field, so the money and
    // round-trip oracle always runs and raw fidelity runs whenever
    // the accepted bytes are UTF-8 (every declared field is then
    // visible to it).
    if let Ok(cart) = serde_json::from_slice::<Cart>(data) {
        check_cart(&cart);
        if let Ok(s) = std::str::from_utf8(data) {
            check_raw_fidelity(s, &cart);
        }
    }
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz cart_deser
});
