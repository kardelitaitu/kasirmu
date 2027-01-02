//! Promotion discount engine — `CoreError`-preserving wrappers.
//!
//! The pure engine lives in `foundation::promotion_engine` since
//! 2026-12-31 (core-ceiling extraction); only these wrappers stay here
//! so `kasirmu_core::promotion_engine::…` call sites and the public
//! `CoreError` signature are unchanged, following the `sale` extraction
//! precedent. The field/message pair is carried across unchanged by
//! `From<ValidationError> for CoreError`.

use chrono::{DateTime, Utc};

use crate::error::CoreError;
use crate::promotion::Promotion;
use crate::sale::Sale;

/// Compute the discount (minor units, `0 <= d <= sale.total`) that
/// `promo` yields against `sale` at instant `now`.
///
/// Thin wrapper over `foundation::promotion_engine::compute_discount`
/// that preserves this crate's public `CoreError` signature; see the
/// foundation engine for the gate pipeline and error coverage.
pub fn compute_discount(
    promo: &Promotion,
    sale: &Sale,
    now: DateTime<Utc>,
    category_of: impl Fn(&str) -> Option<String>,
) -> Result<i64, CoreError> {
    foundation::promotion_engine::compute_discount(promo, sale, now, category_of)
        .map_err(CoreError::from)
}

/// [`compute_discount`] for promotions without a category scope.
pub fn compute_discount_unscoped(
    promo: &Promotion,
    sale: &Sale,
    now: DateTime<Utc>,
) -> Result<i64, CoreError> {
    foundation::promotion_engine::compute_discount_unscoped(promo, sale, now)
        .map_err(CoreError::from)
}
