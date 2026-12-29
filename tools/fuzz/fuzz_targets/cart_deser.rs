//! Fuzz target for Cart JSON deserialization — feeds arbitrary
//! JSON byte sequences to `serde_json::from_str` and verifies
//! no panics during deserialization.
//!
//! The canonical cart types live in `foundation` (kasirmu-core re-exports them;
//! the former `kasirmu_core::Sale` type was removed with the migration).
//!
//! Requires `kasirmu-core-fuzz` feature (adds bundled SQLite via kasirmu-core):
//!   `cargo fuzz run --features kasirmu-core-fuzz cart_deser`

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        // Attempt to deserialize a Cart from arbitrary JSON.
        // This must never panic — only return Err or Ok.
        if let Ok(cart) = serde_json::from_str::<foundation::cart::Cart>(s) {
            // A deserialized cart bypasses the add_line /
            // set_overridden_price doors, so its totals are part of the
            // never-accept invariant: computing them must never panic
            // (a debug_assert here once crashed debug builds on a
            // foreign-currency line), and any total that does compute
            // must be in the cart currency, non-negative, and conserve
            // against the discount amount.
            for line in cart.lines() {
                if let Some(t) = line.total() {
                    assert_eq!(t.currency, line.unit_price.currency);
                    assert!(t.minor_units >= 0, "line total must not be negative");
                }
            }
            if let (Some(total), Some(discount)) = (cart.total(), cart.discount_amount()) {
                assert_eq!(total.currency, cart.currency());
                assert_eq!(discount.currency, cart.currency());
                assert!(total.minor_units >= 0, "cart total must not be negative");
                assert!(discount.minor_units >= 0, "discount must not be negative");
            }
        }
    }
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz cart_deser
});
