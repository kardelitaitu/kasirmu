//! Unit tests for `Cart` / `CartLine` — sibling test file per AGENTS.md
//! (tests must never live inside production `.rs` files; COR-33).
//!
//! Wired from `cart.rs` via `#[cfg(test)] #[path = "cart_tests.rs"]
//! mod tests;.

use super::*;

fn usd() -> Currency {
    "USD".parse().unwrap()
}
fn eur() -> Currency {
    "EUR".parse().unwrap()
}

#[test]
fn empty_cart_has_zero_total() {
    let cart = Cart::new(usd());
    assert_eq!(cart.total().unwrap().minor_units, 0);
    assert_eq!(cart.line_count(), 0);
}

#[test]
fn add_line_appends_and_returns_id() {
    let mut cart = Cart::new(usd());
    let line = CartLine::new(
        Sku::new("COFFEE"),
        2,
        Money {
            minor_units: 350,
            currency: usd(),
        },
    );
    let id = cart.add_line(line).unwrap();
    assert_eq!(cart.line_count(), 1);
    assert_eq!(cart.lines()[0].id, id);
    assert_eq!(cart.total().unwrap().minor_units, 700);
}

#[test]
fn add_line_currency_mismatch_rejected() {
    let mut cart = Cart::new(usd());
    let bad = CartLine::new(
        Sku::new("TEA"),
        1,
        Money {
            minor_units: 200,
            currency: eur(),
        },
    );
    // The refusal names both currencies (the operator-facing error
    // is built from these fields) and leaves the cart untouched.
    assert!(matches!(
        cart.add_line(bad),
        Err(CartError::CurrencyMismatch { ref cart, ref line })
            if cart == "USD" && line == "EUR"
    ));
    assert_eq!(cart.line_count(), 0);
}

#[test]
fn remove_sku_drops_matching_lines() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("B"),
        1,
        Money {
            minor_units: 200,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 150,
            currency: usd(),
        },
    ))
    .unwrap();
    let removed = cart.remove_sku("A").unwrap();
    assert_eq!(removed, 2);
    assert_eq!(cart.line_count(), 1);
}

#[test]
fn total_overflow_returns_none() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("BIG"),
        1,
        Money {
            minor_units: i64::MAX,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("PLUS"),
        1,
        Money {
            minor_units: 1,
            currency: usd(),
        },
    ))
    .unwrap();
    assert!(cart.total().is_none());
}

#[test]
fn cart_id_new_generates_unique_ids() {
    let a = CartId::new();
    let b = CartId::new();
    assert_ne!(a, b);
}

#[test]
fn cart_id_default() {
    let id = CartId::default();
    assert_ne!(format!("{id}"), "");
}

#[test]
fn cart_id_display() {
    let id = CartId::new();
    let display = format!("{id}");
    assert_ne!(display, "");
    // UUID format: 8-4-4-4-12 hex chars
    assert_eq!(display.len(), 36);
}

#[test]
fn cart_id_serializes_as_uuid_string() {
    let id = CartId::new();
    let json = serde_json::to_string(&id).unwrap();
    // CartId is a newtype over Uuid — serializes as bare UUID string.
    assert!(
        json.starts_with('"'),
        "cart ID should serialize as a bare string, got: {json}"
    );
    let back: CartId = serde_json::from_str(&json).unwrap();
    assert_eq!(id, back);
}

#[test]
fn cart_currency_accessor() {
    let cart = Cart::new(usd());
    assert_eq!(cart.currency(), usd());
}

#[test]
fn cart_id_accessor() {
    let cart = Cart::new(usd());
    assert_ne!(format!("{}", cart.id()), "");
}

#[test]
fn cart_default_discount() {
    let cart = Cart::new(usd());
    assert_eq!(cart.discount_percent(), 0);
    assert!(cart.discount_label().is_none());
}

#[test]
fn set_discount_valid_range() {
    let mut cart = Cart::new(usd());
    cart.set_discount(Percentage::new(10).unwrap(), Some("VIP 10% off".into()));
    assert_eq!(cart.discount_percent(), 10);
    assert_eq!(cart.discount_label(), Some("VIP 10% off"));
}

#[test]
fn set_discount_zero_clears_label() {
    let mut cart = Cart::new(usd());
    cart.set_discount(Percentage::new(10).unwrap(), Some("sale".into()));
    cart.set_discount(Percentage::zero(), None);
    assert_eq!(cart.discount_percent(), 0);
    assert!(cart.discount_label().is_none());
}

#[test]
fn discount_applied_to_total() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        2,
        Money {
            minor_units: 1000,
            currency: usd(),
        },
    ))
    .unwrap();
    // 2 x 1000 = 2000, with 10% discount = 1800
    cart.set_discount(Percentage::new(10).unwrap(), None);
    assert_eq!(cart.total().unwrap().minor_units, 1800);
}

#[test]
fn discount_amount_calculated_correctly() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        3,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    // 3 x 500 = 1500, with 10% discount = 150 discount
    cart.set_discount(Percentage::new(10).unwrap(), Some("10%".into()));
    assert_eq!(cart.discount_amount().unwrap().minor_units, 150);
}

#[test]
fn discount_amount_zero_when_no_discount() {
    let cart = Cart::new(usd());
    assert_eq!(cart.discount_amount().unwrap().minor_units, 0);
}

#[test]
fn fixed_discount_is_capped_and_survives_serialization() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        1,
        Money {
            minor_units: 1000,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_fixed_discount(1500, Some("Loyalty points".into()));
    assert_eq!(cart.total().unwrap().minor_units, 0);
    assert_eq!(cart.discount_amount().unwrap().minor_units, 1000);

    let json = serde_json::to_string(&cart).unwrap();
    let restored: Cart = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.fixed_discount_minor(), 1500);
    assert_eq!(restored.total().unwrap().minor_units, 0);
}

#[test]
fn discount_overflow_returns_none() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("BIG"),
        1,
        Money {
            minor_units: i64::MAX,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("HUGE"),
        1,
        Money {
            minor_units: i64::MAX,
            currency: usd(),
        },
    ))
    .unwrap();
    // Subtotal = i64::MAX + i64::MAX overflows → total and discount_amount
    // must be None. (A single line with 50% discount succeeds now — the
    // overflow-free Percentage decomposition computes i64::MAX * 50 / 100
    // = i64::MAX/2 without overflowing the intermediate product.)
    cart.set_discount(Percentage::new(50).unwrap(), None);
    assert!(cart.total().is_none());
    assert!(cart.discount_amount().is_none());
}

#[test]
fn remove_sku_not_found_returns_error() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    ))
    .unwrap();
    assert!(matches!(
        cart.remove_sku("Z"),
        Err(CartError::SkuNotInCart(..))
    ));
}

#[test]
fn cart_line_new_panics_on_zero_qty() {
    use std::panic::catch_unwind;
    let sku = Sku::new("TEST");
    let price = Money {
        minor_units: 100,
        currency: usd(),
    };
    let result = catch_unwind(|| CartLine::new(sku, 0, price));
    assert!(result.is_err());
}

#[test]
fn cart_line_new_panics_on_negative_qty() {
    use std::panic::catch_unwind;
    let sku = Sku::new("TEST");
    let price = Money {
        minor_units: 100,
        currency: usd(),
    };
    let result = catch_unwind(|| CartLine::new(sku, -1, price));
    assert!(result.is_err());
}

#[test]
fn cart_line_total_calculated() {
    let line = CartLine::new(
        Sku::new("TEA"),
        3,
        Money {
            minor_units: 150,
            currency: usd(),
        },
    );
    assert_eq!(line.total().unwrap().minor_units, 450);
}

#[test]
fn cart_line_total_overflow_returns_none() {
    let line = CartLine::new(
        Sku::new("BIG"),
        2,
        Money {
            minor_units: i64::MAX,
            currency: usd(),
        },
    );
    assert!(line.total().is_none());
}

/// MONEY-AUDIT-3: `CartLine::total()` must return `None` (fail closed)
/// when `qty <= 0` arrives via serde deserialization — `CartLine::new`
/// asserts `qty > 0`, but the public fields + `Deserialize` bypass the
/// constructor, so a corrupt persisted cart could otherwise silently
/// compute a zero or negative line total.
#[test]
fn cart_line_total_fails_closed_on_zero_or_negative_qty_from_serde() {
    // The JSON payloads below hard-code the unit price, so no local
    // `unit_price` binding is needed (the MONEY-AUDIT-3 invariant is
    // about qty, not price).
    // qty = 0 via JSON (would be free money without the guard).
    let json_zero = r#"{"id":"00000000-0000-0000-0000-000000000001","sku":"TEA","qty":0,"unit_price":{"minor_units":500,"currency":"USD"},"overridden_price":null}"#;
    let line: CartLine = serde_json::from_str(json_zero).unwrap();
    assert_eq!(line.qty, 0);
    assert!(line.total().is_none(), "qty=0 must fail closed");

    // qty = -2 via JSON (would be a negative total / money creation).
    let json_neg = r#"{"id":"00000000-0000-0000-0000-000000000002","sku":"TEA","qty":-2,"unit_price":{"minor_units":500,"currency":"USD"},"overridden_price":null}"#;
    let line: CartLine = serde_json::from_str(json_neg).unwrap();
    assert_eq!(line.qty, -2);
    assert!(line.total().is_none(), "qty<0 must fail closed");
}

/// MONEY-AUDIT-3b: `Cart::total()` propagates the fail-closed `None`
/// from a corrupted line (qty=0 via serde) instead of summing a free
/// item into the cart total.
#[test]
fn cart_total_fails_closed_when_serde_line_has_zero_qty() {
    let json = r#"{"id":"00000000-0000-0000-0000-000000000003","currency":"USD","lines":[{"id":"00000000-0000-0000-0000-000000000004","sku":"TEA","qty":0,"unit_price":{"minor_units":500,"currency":"USD"},"overridden_price":null}],"discount_percent":0,"discount_label":null,"fixed_discount_minor":0}"#;
    let cart: Cart = serde_json::from_str(json).unwrap();
    assert!(cart.total().is_none(), "corrupt line must fail closed");
    assert!(
        cart.discount_amount().is_none(),
        "corrupt line must fail closed in discount_amount too"
    );
}

#[test]
fn cart_line_total_fails_closed_on_negative_price_from_serde() {
    // Every door refuses a negative price (add-line, price override,
    // tax preview) and zero is a legitimate comped line, but a
    // persisted cart deserializes past those doors -- the same bypass
    // `qty <= 0` already fails closed for. A negative unit price
    // otherwise mints money: at 10% discount a -101 line totals -90
    // and reports a -11 discount, raising the payable toward zero.
    let json_unit = r#"{"id":"00000000-0000-0000-0000-000000000011","sku":"TEA","qty":1,"unit_price":{"minor_units":-101,"currency":"USD"},"overridden_price":null}"#;
    let line: CartLine = serde_json::from_str(json_unit).unwrap();
    assert!(
        line.total().is_none(),
        "negative unit price must fail closed"
    );

    // The boundary itself: -1 minor unit is already money creation
    // (a guard relaxed to `< -1` survived the -101 case above), while
    // zero stays a legitimate comped line.
    let json_minus_one = r#"{"id":"00000000-0000-0000-0000-000000000016","sku":"TEA","qty":1,"unit_price":{"minor_units":-1,"currency":"USD"},"overridden_price":null}"#;
    let line: CartLine = serde_json::from_str(json_minus_one).unwrap();
    assert!(
        line.total().is_none(),
        "unit price of -1 minor unit must fail closed"
    );

    let json_override = r#"{"id":"00000000-0000-0000-0000-000000000012","sku":"TEA","qty":1,"unit_price":{"minor_units":500,"currency":"USD"},"overridden_price":{"minor_units":-1,"currency":"USD"}}"#;
    let line: CartLine = serde_json::from_str(json_override).unwrap();
    assert!(
        line.total().is_none(),
        "negative overridden price must fail closed"
    );

    // A positive override does not launder a corrupt negative unit
    // price: the line itself is outside the model either way.
    let json_masked = r#"{"id":"00000000-0000-0000-0000-000000000013","sku":"TEA","qty":1,"unit_price":{"minor_units":-500,"currency":"USD"},"overridden_price":{"minor_units":100,"currency":"USD"}}"#;
    let line: CartLine = serde_json::from_str(json_masked).unwrap();
    assert!(
        line.total().is_none(),
        "negative unit price must fail closed even when overridden"
    );
}

#[test]
fn cart_total_and_discount_fail_closed_on_negative_price_line() {
    let json = r#"{"id":"00000000-0000-0000-0000-000000000014","currency":"USD","lines":[{"id":"00000000-0000-0000-0000-000000000015","sku":"TEA","qty":1,"unit_price":{"minor_units":-101,"currency":"USD"},"overridden_price":null}],"discount_percent":10,"discount_label":null,"fixed_discount_minor":0}"#;
    let cart: Cart = serde_json::from_str(json).unwrap();
    assert!(cart.total().is_none(), "corrupt line must fail closed");
    assert!(
        cart.discount_amount().is_none(),
        "discount must never report negative for a corrupt line"
    );
}

#[test]
fn cart_totals_fail_closed_on_currency_mismatch_from_serde() {
    // add_line and set_overridden_price refuse a foreign currency, but a
    // persisted cart deserializes past both doors. The totals must fail
    // closed (None) in every profile -- not panic on a debug_assert, and
    // not total plausibly when the override happens to match the cart
    // currency while the unit price does not (that launders a foreign
    // base price into a payable total).
    let json_line = r#"{"id":"00000000-0000-0000-0000-000000000021","currency":"IDR","lines":[{"id":"00000000-0000-0000-0000-000000000022","sku":"TEA","qty":1,"unit_price":{"minor_units":500,"currency":"USD"},"overridden_price":null}],"discount_percent":0,"discount_label":null,"fixed_discount_minor":0}"#;
    let cart: Cart = serde_json::from_str(json_line).unwrap();
    assert!(
        cart.total().is_none(),
        "foreign-currency line must fail closed"
    );
    assert!(
        cart.discount_amount().is_none(),
        "foreign-currency line must fail closed in discount_amount too"
    );

    let json_laundered = r#"{"id":"00000000-0000-0000-0000-000000000023","currency":"IDR","lines":[{"id":"00000000-0000-0000-0000-000000000024","sku":"TEA","qty":2,"unit_price":{"minor_units":500,"currency":"USD"},"overridden_price":{"minor_units":50,"currency":"IDR"}}],"discount_percent":0,"discount_label":null,"fixed_discount_minor":0}"#;
    let cart: Cart = serde_json::from_str(json_laundered).unwrap();
    assert!(
        cart.total().is_none(),
        "override matching the cart must not launder a foreign unit price"
    );
    assert!(cart.discount_amount().is_none());
    assert!(
        cart.lines()[0].total().is_none(),
        "line total must fail closed when override and unit currencies differ"
    );
}

#[test]
fn zero_price_is_a_legitimate_comped_line() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("COMP"),
        2,
        Money {
            minor_units: 0,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_discount(Percentage::new(10).unwrap(), None);
    assert_eq!(cart.total().unwrap().minor_units, 0);
    assert_eq!(cart.discount_amount().unwrap().minor_units, 0);

    // Comping through a zero override is equally legitimate.
    let mut line = CartLine::new(
        Sku::new("COMP-OVERRIDE"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    );
    line.set_overridden_price(Money {
        minor_units: 0,
        currency: usd(),
    })
    .unwrap();
    assert_eq!(line.total().unwrap().minor_units, 0);
}

#[test]
fn cart_error_display_currency_mismatch() {
    let err = CartError::CurrencyMismatch {
        cart: "USD".into(),
        line: "EUR".into(),
    };
    let msg = err.to_string();
    assert!(msg.contains("USD"), "msg should contain USD, got: {msg}");
    assert!(msg.contains("EUR"), "msg should contain EUR, got: {msg}");
}

#[test]
fn cart_error_display_sku_not_in_cart() {
    let err = CartError::SkuNotInCart("XYZ".into());
    assert_eq!(err.to_string(), "sku not in cart: XYZ");
}

#[test]
fn cart_error_debug() {
    let err = CartError::SkuNotInCart("TEST".into());
    assert_ne!(format!("{err:?}"), "");
}

#[test]
fn cart_error_partial_eq() {
    assert_eq!(
        CartError::SkuNotInCart("A".into()),
        CartError::SkuNotInCart("A".into()),
    );
    assert_ne!(
        CartError::SkuNotInCart("A".into()),
        CartError::SkuNotInCart("B".into()),
    );
}

// ── CartLine overridden price ──

#[test]
fn cartline_overridden_price_none_by_default() {
    let line = CartLine::new(
        Sku::new("TEA"),
        2,
        Money {
            minor_units: 150,
            currency: usd(),
        },
    );
    assert!(line.overridden_price.is_none());
}

#[test]
fn cartline_set_overridden_price() {
    let mut line = CartLine::new(
        Sku::new("TEA"),
        2,
        Money {
            minor_units: 150,
            currency: usd(),
        },
    );
    line.set_overridden_price(Money {
        minor_units: 100,
        currency: usd(),
    })
    .unwrap();
    assert_eq!(line.overridden_price.unwrap().minor_units, 100);
}

#[test]
fn cartline_total_uses_overridden_price() {
    let mut line = CartLine::new(
        Sku::new("TEA"),
        3,
        Money {
            minor_units: 200,
            currency: usd(),
        },
    );
    // Without override: 3 x 200 = 600
    assert_eq!(line.total().unwrap().minor_units, 600);
    // With override: 3 x 150 = 450
    line.set_overridden_price(Money {
        minor_units: 150,
        currency: usd(),
    })
    .unwrap();
    assert_eq!(line.total().unwrap().minor_units, 450);
}

#[test]
fn cartline_clone_preserves_fields() {
    let mut line = CartLine::new(
        Sku::new("LATTE"),
        1,
        Money {
            minor_units: 450,
            currency: usd(),
        },
    );
    line.set_overridden_price(Money {
        minor_units: 400,
        currency: usd(),
    })
    .unwrap();
    let clone = line.clone();
    assert_eq!(clone.sku, line.sku);
    assert_eq!(clone.qty, line.qty);
    assert_eq!(clone.unit_price, line.unit_price);
    assert_eq!(clone.overridden_price, line.overridden_price);
}

#[test]
fn cartline_serialization_roundtrip() {
    let line = CartLine::new(
        Sku::new("MOCHA"),
        2,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    );
    let json = serde_json::to_string(&line).unwrap();
    let back: CartLine = serde_json::from_str(&json).unwrap();
    assert_eq!(back.sku, line.sku);
    assert_eq!(back.qty, line.qty);
    assert_eq!(back.unit_price, line.unit_price);
}

#[test]
fn cartline_set_overridden_price_currency_mismatch_returns_error() {
    let mut line = CartLine::new(
        Sku::new("TEA"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    );
    let eur_price = Money {
        minor_units: 90,
        currency: eur(),
    };
    let result = line.set_overridden_price(eur_price);
    assert!(matches!(result, Err(CartError::CurrencyMismatch { .. })));
    // The original price should not have been overwritten
    assert!(line.overridden_price.is_none());
}
#[test]
fn cartline_total_fails_closed_on_currency_mismatch_direct_mutation() {
    // set_overridden_price validates currency, but the fields are pub
    // so a caller (or serde) could bypass it; total() fails closed.
    let mut line = CartLine::new(
        Sku::new("TEA"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    );
    // Direct mutation bypasses set_overridden_price validation
    line.overridden_price = Some(Money {
        minor_units: 90,
        currency: eur(),
    });
    assert!(
        line.total().is_none(),
        "currency mismatch must fail closed, not panic"
    );
}

#[test]
fn cart_total_fails_closed_on_line_currency_mismatch() {
    // Cart::total() checks every line's unit_price.currency matches the cart.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    ))
    .unwrap();
    // Direct mutation: change unit_price currency via pub field
    cart.lines_mut()[0].unit_price.currency = eur();
    assert!(
        cart.total().is_none(),
        "currency mismatch must fail closed, not panic"
    );
}

#[test]
fn cart_discount_amount_fails_closed_on_line_currency_mismatch() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_discount(Percentage::new(10).unwrap(), None);
    // Direct mutation
    cart.lines_mut()[0].unit_price.currency = eur();
    assert!(
        cart.discount_amount().is_none(),
        "currency mismatch must fail closed, not panic"
    );
}

// ── Cart accessors & serialization ──

#[test]
fn cart_discount_percentage_accessor() {
    let mut cart = Cart::new(usd());
    cart.set_discount(Percentage::new(15).unwrap(), None);
    assert_eq!(cart.discount_percentage().get(), 15);
}

#[test]
fn cart_lines_and_lines_mut() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 100,
            currency: usd(),
        },
    ))
    .unwrap();
    assert_eq!(cart.lines().len(), 1);
    cart.lines_mut()[0]
        .set_overridden_price(Money {
            minor_units: 50,
            currency: usd(),
        })
        .unwrap();
    assert_eq!(cart.lines()[0].overridden_price.unwrap().minor_units, 50);
}

#[test]
fn cart_serialization_roundtrip() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        2,
        Money {
            minor_units: 300,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_discount(Percentage::new(10).unwrap(), Some("sale".into()));
    let json = serde_json::to_string(&cart).unwrap();
    let back: Cart = serde_json::from_str(&json).unwrap();
    assert_eq!(back.line_count(), 1);
    assert_eq!(back.currency(), usd());
    assert_eq!(back.discount_percent(), 10);
    assert_eq!(back.fixed_discount_minor(), 0);
    assert_eq!(back.discount_label(), Some("sale"));
}

// ── Additional Cart edge-case tests ──────────────────────────────────

#[test]
fn fixed_discount_capped_to_total() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    // Total is 500. Fixed discount of 1000 should be capped to 500.
    cart.set_fixed_discount(1000, Some("Over-cap".into()));
    assert_eq!(cart.fixed_discount_minor(), 1000);
    // ...but total() caps the effective discount to the available amount.
    assert_eq!(cart.total().unwrap().minor_units, 0);
}

#[test]
fn fixed_discount_exactly_equals_total() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_fixed_discount(500, Some("Exact".into()));
    assert_eq!(cart.total().unwrap().minor_units, 0);
}

#[test]
fn fixed_discount_less_than_total() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 1000,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_fixed_discount(300, Some("Partial".into()));
    assert_eq!(cart.total().unwrap().minor_units, 700);
}

#[test]
fn discount_amount_with_fixed_discount() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        2,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    // Total = 1000. Fixed discount = 250.
    cart.set_fixed_discount(250, Some("Coupon".into()));
    assert_eq!(cart.discount_amount().unwrap().minor_units, 250);
}

#[test]
fn discount_amount_with_percentage_discount() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 1000,
            currency: usd(),
        },
    ))
    .unwrap();
    // 15% of 1000 = 150
    cart.set_discount(Percentage::new(15).unwrap(), Some("VIP".into()));
    assert_eq!(cart.discount_amount().unwrap().minor_units, 150);
}

#[test]
fn cart_with_multiple_lines_total() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        2,
        Money {
            minor_units: 300,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("B"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    // 2*300 + 1*500 = 1100
    assert_eq!(cart.total().unwrap().minor_units, 1100);
    assert_eq!(cart.line_count(), 2);
}

#[test]
fn cart_total_with_all_lines_removed() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("A"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("B"),
        1,
        Money {
            minor_units: 300,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.remove_sku("A").unwrap();
    cart.remove_sku("B").unwrap();
    assert_eq!(cart.line_count(), 0);
    assert_eq!(cart.total().unwrap().minor_units, 0);
}

#[test]
fn set_fixed_discount_zero_clears_label() {
    let mut cart = Cart::new(usd());
    cart.set_fixed_discount(100, Some("Test".into()));
    assert!(cart.discount_label().is_some());
    cart.set_fixed_discount(0, None);
    assert!(cart.discount_label().is_none());
    assert_eq!(cart.fixed_discount_minor(), 0);
}

#[test]
fn set_fixed_discount_negative_treated_as_zero() {
    let mut cart = Cart::new(usd());
    cart.set_fixed_discount(-500, Some("Neg".into()));
    assert_eq!(cart.fixed_discount_minor(), 0);
    assert!(cart.discount_label().is_none());
}

#[test]
fn discount_percentage_accessor() {
    let mut cart = Cart::new(usd());
    assert_eq!(cart.discount_percentage().get(), 0);
    cart.set_discount(Percentage::new(25).unwrap(), None);
    assert_eq!(cart.discount_percentage().get(), 25);
}

#[test]
fn set_discount_clears_fixed_discount() {
    let mut cart = Cart::new(usd());
    cart.set_fixed_discount(500, Some("Fixed".into()));
    assert_eq!(cart.fixed_discount_minor(), 500);
    cart.set_discount(Percentage::new(10).unwrap(), None);
    assert_eq!(cart.fixed_discount_minor(), 0);
}

#[test]
fn cart_serialization_roundtrip_with_lines_and_discount() {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("SKU-1"),
        3,
        Money {
            minor_units: 250,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_discount(Percentage::new(5).unwrap(), Some("test".into()));
    let json = serde_json::to_string(&cart).unwrap();
    let back: Cart = serde_json::from_str(&json).unwrap();
    assert_eq!(back.line_count(), 1);
    // 3*250 = 750. 5% discount via complement_apply: 750 * 95 / 100 = 712
    assert_eq!(back.total().unwrap().minor_units, 712);
    assert_eq!(back.discount_percentage().get(), 5);
}

#[test]
fn normalize_course_maps_legacy_drinks_to_beverage() {
    assert_eq!(normalize_course(None), None);
    assert_eq!(normalize_course(Some("")), None);
    assert_eq!(normalize_course(Some("   ")), None);
    assert_eq!(
        normalize_course(Some("drinks")),
        Some("beverage".to_owned())
    );
    assert_eq!(normalize_course(Some("main")), Some("main".to_owned()));
}

#[test]
fn set_course_assigns_and_clears_with_normalization() {
    let mut line = CartLine::new(
        Sku::new("STEAK"),
        1,
        Money {
            minor_units: 1500,
            currency: usd(),
        },
    );
    assert_eq!(line.course, None);
    line.set_course(Some("main"));
    assert_eq!(line.course.as_deref(), Some("main"));
    line.set_course(Some("drinks"));
    assert_eq!(line.course.as_deref(), Some("beverage"));
    line.set_course(Some(""));
    assert_eq!(line.course, None);
    line.set_course(None);
    assert_eq!(line.course, None);
}

#[test]
fn cart_line_deserializes_without_course_for_legacy_carts() {
    // Carts persisted before the course field existed must still load:
    // `course` is #[serde(default)] and reads as None.
    let line: CartLine = serde_json::from_str(
        r#"{"id":"11111111-1111-1111-1111-111111111111","sku":"COFFEE","qty":2,"unit_price":{"minor_units":350,"currency":"USD"},"overridden_price":null}"#,
    )
    .unwrap();
    assert_eq!(line.course, None);
    assert_eq!(line.coursing_status, None);
    assert_eq!(line.sku.as_str(), "COFFEE");
}

#[test]
fn set_coursing_status_assigns_normalizes_and_clears() {
    let mut line = CartLine::new(
        Sku::new("STEAK"),
        1,
        Money {
            minor_units: 1500,
            currency: usd(),
        },
    );
    assert_eq!(line.coursing_status(), None);
    line.set_coursing_status(Some("hold"));
    assert_eq!(line.coursing_status(), Some("hold"));
    assert_eq!(line.coursing_status.as_deref(), Some("hold"));

    // Case normalization and trimming
    line.set_coursing_status(Some("  FIRED  "));
    assert_eq!(line.coursing_status(), Some("fired"));

    // Empty or None clears
    line.set_coursing_status(Some(""));
    assert_eq!(line.coursing_status(), None);
    line.set_coursing_status(Some("hold"));
    line.set_coursing_status(None);
    assert_eq!(line.coursing_status(), None);
}

#[test]
fn cart_line_roundtrips_coursing_status() {
    let mut line = CartLine::new(
        Sku::new("STEAK"),
        1,
        Money {
            minor_units: 1500,
            currency: usd(),
        },
    );
    line.set_course(Some("main"));
    line.set_coursing_status(Some("hold"));

    let json = serde_json::to_string(&line).unwrap();
    let deserialized: CartLine = serde_json::from_str(&json).unwrap();

    assert_eq!(deserialized.course.as_deref(), Some("main"));
    assert_eq!(deserialized.coursing_status(), Some("hold"));
}

/// IPC-QTY-ASSERT-01: the mobile shells build cart lines straight from an IPC
/// payload, and `CartLine::new` ASSERTS — so a non-positive quantity arriving over
/// IPC panicked the command task (the invoke never returned an error) where the
/// desktop bridge returns `BridgeError::Invalid`. `try_new` is the fallible door
/// that entry points need.
#[test]
fn try_new_refuses_a_non_positive_qty_without_panicking() {
    let price = Money {
        minor_units: 1000,
        currency: usd(),
    };

    for qty in [0_i64, -1, -250] {
        let err = CartLine::try_new(Sku::new("SKU-1"), qty, price).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("cart line quantity must be positive, got {qty}")
        );
    }

    let line = CartLine::try_new(Sku::new("SKU-1"), 2, price).expect("qty 2 is valid");
    assert_eq!(line.qty, 2);
    assert_eq!(line.total().expect("price set").minor_units, 2000);
}

// ── Coverage-floor repair (2026-12-25): modifiers / note setters ──

#[test]
fn set_modifiers_stores_verbatim_and_clears_on_blank_or_none() {
    let mut line = CartLine::new(
        Sku::new("COFFEE"),
        1,
        Money {
            minor_units: 350,
            currency: usd(),
        },
    );
    assert_eq!(line.modifiers_json, None);

    line.set_modifiers(Some(r#"[{"name":"extra shot"}]"#.to_owned()));
    assert_eq!(
        line.modifiers_json.as_deref(),
        Some(r#"[{"name":"extra shot"}]"#)
    );

    // Stored verbatim, not trimmed: the JSON payload is the caller's, and
    // surrounding whitespace is legal JSON the parser downstream accepts.
    line.set_modifiers(Some("  []  ".to_owned()));
    assert_eq!(line.modifiers_json.as_deref(), Some("  []  "));

    // Blank and absent both mean "no modifiers" — an empty string must
    // not survive as a payload a consumer would try to parse.
    line.set_modifiers(Some("   ".to_owned()));
    assert_eq!(line.modifiers_json, None);
    line.set_modifiers(Some("[]".to_owned()));
    line.set_modifiers(None);
    assert_eq!(line.modifiers_json, None);
    line.set_modifiers(Some(String::default()));
    assert_eq!(line.modifiers_json, None);
}

#[test]
fn set_note_stores_verbatim_and_clears_on_blank_or_none() {
    let mut line = CartLine::new(
        Sku::new("COFFEE"),
        1,
        Money {
            minor_units: 350,
            currency: usd(),
        },
    );
    assert_eq!(line.note, None);

    line.set_note(Some("less ice".to_owned()));
    assert_eq!(line.note.as_deref(), Some("less ice"));

    // Verbatim: the kitchen reads exactly what the customer typed.
    line.set_note(Some("  allergies: peanuts  ".to_owned()));
    assert_eq!(line.note.as_deref(), Some("  allergies: peanuts  "));

    line.set_note(Some(" \t ".to_owned()));
    assert_eq!(line.note, None);
    line.set_note(Some("no sugar".to_owned()));
    line.set_note(None);
    assert_eq!(line.note, None);
    line.set_note(Some(String::default()));
    assert_eq!(line.note, None);
}

#[test]
fn percent_and_fixed_discounts_stack_percent_first() {
    // Both discounts set at once (a percentage promotion plus loyalty
    // points) was untested: each alone was pinned, the stack was not.
    // Order is money: percent first, then fixed off the discounted total.
    // Fixed-first would give (2000 - 300) * 90% = 1530, not 1500.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        2,
        Money {
            minor_units: 1000,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_discount(Percentage::new(10).unwrap(), Some("10%".into()));
    cart.set_fixed_discount(300, Some("Loyalty points".into()));
    assert_eq!(cart.total().unwrap().minor_units, 1500);
    assert_eq!(cart.discount_amount().unwrap().minor_units, 500);
    // The two views of the same cart must reconcile to the subtotal.
    assert_eq!(
        cart.total().unwrap().minor_units + cart.discount_amount().unwrap().minor_units,
        2000
    );
}

#[test]
fn stacked_fixed_discount_caps_at_the_discounted_total_not_the_subtotal() {
    // The fixed cap applies after the percentage: a fixed discount larger
    // than the discounted total zeroes the cart and the discount amount is
    // the whole subtotal — never the fixed amount, never negative payable.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("ITEM"),
        2,
        Money {
            minor_units: 1000,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.set_discount(Percentage::new(10).unwrap(), None);
    cart.set_fixed_discount(5000, None);
    assert_eq!(cart.total().unwrap().minor_units, 0);
    assert_eq!(cart.discount_amount().unwrap().minor_units, 2000);

    // Exactly the discounted total also lands on zero, not below it.
    cart.set_fixed_discount(1800, None);
    assert_eq!(cart.total().unwrap().minor_units, 0);
    assert_eq!(cart.discount_amount().unwrap().minor_units, 2000);
}

#[test]
fn cartid_specta_shape_is_string() {
    // The manual specta impl delegates to String so generated IPC
    // bindings carry the UUID string serde writes; a derive-shaped
    // definition would lie about every value crossing IPC.
    use specta::Type as _;
    assert_eq!(
        CartId::definition(&mut specta::Types::default()),
        String::definition(&mut specta::Types::default())
    );
}

#[test]
fn unknown_fields_with_unmaterialisable_values_are_skipped_not_refused() {
    // Regression pin for Fuzz Nightly run 52735058408: a line-level
    // unknown field carrying `5e1000` crashed the cart_deser oracle,
    // which materialised unknown values a `Value` parse refuses.
    // Production's contract is the opposite: unknown fields at
    // cart, line, and money level are skipped unmaterialised
    // (forward compatibility), so values only the ignored-any skip
    // tolerates — numbers outside `f64` range, lone-surrogate
    // escapes, invalid UTF-8 in a string — must not refuse the
    // cart, must not survive re-serialisation, and must not move
    // the total. Declared fields stay strict (pinned elsewhere).
    let json = r#"{"id":"11111111-1111-1111-1111-111111111111","currency":"USD",
        "lines":[{"id":"00000000-0000-0000-0000-000000000001","sku":"TEA","qty":2,
        "unit_price":{"minor_units":500,"currency":"USD","future":-5e1000},
        "":5e1000,"future":"\ud800"}],
        "future":{"nested":"\udc00"}}"#;
    let cart: Cart = serde_json::from_str(json).expect("unknown fields are skipped");
    assert_eq!(cart.total().unwrap().minor_units, 1000);
    let reserialised = serde_json::to_string(&cart).unwrap();
    assert!(
        !reserialised.contains("future"),
        "unknown fields must be dropped, got {reserialised}"
    );

    let mut bytes =
        br#"{"id":"11111111-1111-1111-1111-111111111111","currency":"USD","lines":[],"future":""#
            .to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(br#"A"}"#);
    let cart: Cart = serde_json::from_slice(&bytes).expect("invalid UTF-8 unknown is skipped");
    assert_eq!(cart.line_count(), 0);
}
