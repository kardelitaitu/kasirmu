//! Cross-crate drift pin for the TAX-04 tax-rate ceiling.
//!
//! `kasirmu-lua` mirrors `kasirmu-core`'s `MAX_TAX_RATE_BPS` as a local
//! constant because it must not depend on the core store. A mirror with
//! no pin drifts silently: if core ever moves the ceiling, plugin tax
//! overrides would be bounded by a stale value with every suite green.
//! This crate is the seam — production code depends on `kasirmu-lua`,
//! and the dev-dependency on `kasirmu-core` exists only for this pin.

#[test]
fn lua_tax_rate_ceiling_mirrors_core_tax_04_ceiling() {
    assert_eq!(
        kasirmu_lua::MAX_TAX_RATE_BPS,
        kasirmu_core::db::tax::MAX_TAX_RATE_BPS,
        "kasirmu-lua MAX_TAX_RATE_BPS mirror drifted from kasirmu-core TAX-04 ceiling"
    );
}
