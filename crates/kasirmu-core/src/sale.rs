//! Sale domain type — re-exported from `foundation` (moved down 2026-09-28, ADR-61 / C26).
//!
//! The pure sale validators moved down to the type's tier
//! (`foundation::sales::validate_sale_money` and friends, from
//! `db::sales_crud`); only the `CoreError`-preserving wrapper for the
//! public `validate_sale_charges` door stays here, following the
//! `regional` extraction precedent.

use crate::error::CoreError;

pub use foundation::sales::{Sale, SaleLine, default_version};

/// Validate a sale's charge-side fields (tip, service charge, discount,
/// tender, tender-currency metadata and the money ceiling) before any
/// settlement door persists it.
///
/// Thin wrapper over `foundation::sales::validate_sale_charges` that
/// preserves this crate's public `CoreError` signature; the
/// field/message pair is carried across unchanged by
/// `From<ValidationError> for CoreError`.
pub fn validate_sale_charges(sale: &Sale) -> Result<(), CoreError> {
    foundation::sales::validate_sale_charges(sale).map_err(CoreError::from)
}
