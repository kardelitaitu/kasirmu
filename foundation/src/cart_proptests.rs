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
}
