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
        }
    }
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz cart_deser
});
