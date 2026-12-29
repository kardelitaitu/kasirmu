//! Property-based tests for cart money conservation.
//!
//! The unit tests sample individual carts; these pin the identity every
//! cart must satisfy however its lines and discounts combine:
//! `subtotal == total + discount_amount`, with neither side negative
//! nor above the subtotal, and the payable derived percent-first then
//! fixed-capped. A persisted cart is included because `Deserialize`
//! bypasses the setters that clamp discount fields, the same bypass
//! class `CartLine::total` already fails closed for on `qty <= 0`.
//!
//! Wired from `cart.rs` via `#[cfg(test)] #[path = "cart_proptests.rs"]
//! mod proptests;`.

use super::*;
use proptest::prelude::*;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

/// One generated line: (qty, unit price minor, optional override minor).
fn line_strategy() -> impl Strategy<Value = (i64, i64, Option<i64>)> {
    (
        1_i64..=20,
        0_i64..=100_000,
        prop::option::of(0_i64..=100_000),
    )
}

fn build_cart(lines: &[(i64, i64, Option<i64>)]) -> (Cart, i64) {
    let mut cart = Cart::new(usd());
    let mut subtotal: i128 = 0;
    for (i, &(qty, price, overridden)) in lines.iter().enumerate() {
        let mut line = CartLine::new(
            Sku::new(format!("SKU-{i}")),
            qty,
            Money {
                minor_units: price,
                currency: usd(),
            },
        );
        if let Some(overridden) = overridden {
            line.set_overridden_price(Money {
                minor_units: overridden,
                currency: usd(),
            })
            .unwrap();
        }
        subtotal += i128::from(qty) * i128::from(overridden.unwrap_or(price));
        cart.add_line(line).unwrap();
    }
    (cart, i64::try_from(subtotal).unwrap())
}

/// One generated line at i64 scale: quantities and prices reach past
/// `i64::MAX / 2`, so a single line total — let alone a many-line
/// subtotal — routinely crosses the representable boundary. The small
/// `line_strategy` above never leaves the comfortable middle, where
/// checked arithmetic and saturating arithmetic are indistinguishable.
fn large_line_strategy() -> impl Strategy<Value = (i64, i64, Option<i64>)> {
    (
        prop_oneof![1_i64..=20, 1_i64..=1_000_000, (i64::MAX / 2)..=i64::MAX,],
        prop_oneof![
            0_i64..=100_000,
            0_i64..=1_000_000_000_000,
            (i64::MAX / 2)..=i64::MAX,
        ],
        prop::option::of(prop_oneof![0_i64..=100_000, (i64::MAX / 2)..=i64::MAX,]),
    )
}

/// Build a cart from large lines, returning the exact subtotal in
/// `i128`, or `None` when even `i128` cannot hold it (which still
/// proves the subtotal exceeds `i64::MAX`, every term being
/// non-negative).
fn build_large_cart(lines: &[(i64, i64, Option<i64>)]) -> (Cart, Option<i128>) {
    let mut cart = Cart::new(usd());
    let mut subtotal: Option<i128> = Some(0);
    for (i, &(qty, price, overridden)) in lines.iter().enumerate() {
        let mut line = CartLine::new(
            Sku::new(format!("SKU-{i}")),
            qty,
            Money {
                minor_units: price,
                currency: usd(),
            },
        );
        if let Some(overridden) = overridden {
            line.set_overridden_price(Money {
                minor_units: overridden,
                currency: usd(),
            })
            .unwrap();
        }
        subtotal = subtotal.and_then(|acc| {
            i128::from(qty)
                .checked_mul(i128::from(overridden.unwrap_or(price)))
                .and_then(|term| acc.checked_add(term))
        });
        cart.add_line(line).unwrap();
    }
    (cart, subtotal)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Conservation over generated carts with stacked discounts: the
    /// payable plus the reported discount rebuilds the subtotal
    /// exactly (no minor unit created or lost to rounding), both stay
    /// within `[0, subtotal]`, and the payable matches the
    /// percent-first, fixed-capped derivation computed independently
    /// in `i128`.
    #[test]
    fn cart_total_plus_discount_conserves_subtotal(
        lines in prop::collection::vec(line_strategy(), 0..=8),
        percent in 0_u8..=100,
        fixed in 0_i64..=200_000,
    ) {
        let (mut cart, subtotal) = build_cart(&lines);
        cart.set_discount(Percentage::new(percent).unwrap(), None);
        cart.set_fixed_discount(fixed, None);

        let total = cart.total().unwrap().minor_units;
        let discount = cart.discount_amount().unwrap().minor_units;

        prop_assert_eq!(total + discount, subtotal, "conservation");
        prop_assert!((0..=subtotal).contains(&total), "payable in range: {total}");
        prop_assert!((0..=subtotal).contains(&discount), "discount in range: {discount}");

        let discounted = i128::from(subtotal) * i128::from(100 - percent) / 100;
        let expected = discounted - i128::from(fixed).min(discounted);
        prop_assert_eq!(i128::from(total), expected, "percent-first, fixed capped");
    }

    /// Splitting one line into two lines of the same SKU and price, or
    /// merging them back, never moves the payable: line grouping is
    /// presentation, not money.
    #[test]
    fn splitting_a_line_never_moves_the_payable(
        qty_a in 1_i64..=20,
        qty_b in 1_i64..=20,
        price in 0_i64..=100_000,
        percent in 0_u8..=100,
        fixed in 0_i64..=200_000,
    ) {
        let (mut split, _) = build_cart(&[(qty_a, price, None), (qty_b, price, None)]);
        let (mut merged, _) = build_cart(&[(qty_a + qty_b, price, None)]);
        for cart in [&mut split, &mut merged] {
            cart.set_discount(Percentage::new(percent).unwrap(), None);
            cart.set_fixed_discount(fixed, None);
        }
        prop_assert_eq!(split.total(), merged.total());
        prop_assert_eq!(split.discount_amount(), merged.discount_amount());
    }

    /// A persisted cart whose `fixed_discount_minor` is negative (the
    /// setter clamps it to zero; `Deserialize` does not run the
    /// setter) must read the same way `total()` already reads it — as
    /// no fixed discount — so the reported discount never goes
    /// negative and conservation still holds.
    #[test]
    fn persisted_negative_fixed_discount_conserves_subtotal(
        lines in prop::collection::vec(line_strategy(), 1..=8),
        percent in 0_u8..=100,
        fixed in -200_000_i64..0,
    ) {
        let (mut cart, subtotal) = build_cart(&lines);
        cart.set_discount(Percentage::new(percent).unwrap(), None);
        let mut persisted = serde_json::to_value(&cart).unwrap();
        persisted["fixed_discount_minor"] = serde_json::json!(fixed);
        let restored: Cart = serde_json::from_value(persisted).unwrap();

        let total = restored.total().unwrap().minor_units;
        let discount = restored.discount_amount().unwrap().minor_units;
        prop_assert_eq!(total + discount, subtotal, "conservation");
        prop_assert!(discount >= 0, "discount never negative: {discount}");
        prop_assert_eq!(total, cart.total().unwrap().minor_units, "negative fixed is no fixed");
    }

    /// Conservation at i64 scale: however large the lines, quantity
    /// times price, line count, percentage and fixed discount, the
    /// cart either refuses BOTH figures (`None` total and `None`
    /// discount — never one saturated, wrapped or floored figure
    /// beside a refused one) when the exact subtotal exceeds
    /// `i64::MAX`, or reports a payable and discount that rebuild
    /// the subtotal exactly, stay inside `[0, subtotal]`, and match
    /// the percent-first, fixed-capped derivation in `i128`. A
    /// discount must never resurrect an overflowing subtotal into a
    /// plausible payable: refusal happens at the subtotal, before
    /// any discount is applied.
    #[test]
    fn large_magnitude_cart_conserves_or_refuses_wholly(
        lines in prop::collection::vec(large_line_strategy(), 0..=16),
        percent in 0_u8..=100,
        fixed in any::<i64>(),
    ) {
        let (mut cart, subtotal) = build_large_cart(&lines);
        cart.set_discount(Percentage::new(percent).unwrap(), None);
        // The setter clamps a negative fixed discount to zero.
        cart.set_fixed_discount(fixed, None);

        match subtotal {
            Some(subtotal) if subtotal <= i128::from(i64::MAX) => {
                let total = cart.total().unwrap().minor_units;
                let discount = cart.discount_amount().unwrap().minor_units;

                prop_assert_eq!(
                    i128::from(total) + i128::from(discount),
                    subtotal,
                    "conservation at scale"
                );
                prop_assert!(
                    (0..=subtotal).contains(&i128::from(total)),
                    "payable in range: {total}"
                );
                prop_assert!(
                    (0..=subtotal).contains(&i128::from(discount)),
                    "discount in range: {discount}"
                );

                let discounted = subtotal * i128::from(100 - percent) / 100;
                let fixed_effective = i128::from(fixed.max(0));
                let expected = discounted - fixed_effective.min(discounted);
                prop_assert_eq!(i128::from(total), expected, "percent-first, fixed capped");
            }
            _ => {
                prop_assert_eq!(cart.total(), None, "overflowing subtotal refuses total");
                prop_assert_eq!(
                    cart.discount_amount(),
                    None,
                    "overflowing subtotal refuses discount"
                );
            }
        }
    }

    /// Line grouping stays presentation, not money, at the overflow
    /// boundary too: splitting a huge line in two (each half perhaps
    /// representable alone, their sum not) yields exactly the merged
    /// line's payable and discount — both figures, or both refusals.
    #[test]
    fn splitting_a_large_line_never_moves_the_payable(
        qty_a in prop_oneof![1_i64..=20, 1_i64..=(i64::MAX / 2)],
        qty_b in prop_oneof![1_i64..=20, 1_i64..=(i64::MAX / 2)],
        price in prop_oneof![0_i64..=100_000, (i64::MAX / 2)..=i64::MAX],
        percent in 0_u8..=100,
        fixed in any::<i64>(),
    ) {
        let (mut split, _) = build_large_cart(&[(qty_a, price, None), (qty_b, price, None)]);
        let (mut merged, _) = build_large_cart(&[(qty_a + qty_b, price, None)]);
        for cart in [&mut split, &mut merged] {
            cart.set_discount(Percentage::new(percent).unwrap(), None);
            cart.set_fixed_discount(fixed, None);
        }
        prop_assert_eq!(split.total(), merged.total());
        prop_assert_eq!(split.discount_amount(), merged.discount_amount());
    }
}
