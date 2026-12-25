//! Shared money wire type (Specta H2, 2026-12-25).
//!
//! One [`MoneyDto`](crate::money::MoneyDto) for every bridge domain that crosses IPC with a flat
//! money amount. It replaces five identical definitions (products,
//! product_variants, receivables, payables, hardware) so the Specta
//! bindings name a single generated type instead of five mirrors that
//! could drift apart.
//!
//! Wire shape: serializes snake_case (`minor_units`), matching the
//! front-end `Money` type and four of the five replaced definitions.
//! Deserialization additionally accepts the camelCase `minorUnits` key
//! the hardware definition used (its args are deserialize-only on the
//! wire: receipt/kasbon print payloads the UI sends), so both key
//! spellings keep working in both directions that ever carried them.

use serde::{Deserialize, Serialize};

use kasirmu_core::{Currency, Money};

use crate::error::BridgeError;

/// Flat serialisable money — snake_case keys matching the front-end
/// `Money` type; `minorUnits` accepted as a deserialize alias for the
/// hardware print payloads that historically sent camelCase.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct MoneyDto {
    /// Amount in minor units.
    #[serde(alias = "minorUnits")]
    pub minor_units: i64,
    /// ISO-4217 currency code.
    pub currency: String,
}

impl MoneyDto {
    /// Convert to a `kasirmu_core::Money`, validating the currency code.
    ///
    /// # Errors
    ///
    /// [`BridgeError::Invalid`] when `currency` is not a known ISO-4217 code.
    pub fn to_money(&self) -> Result<Money, BridgeError> {
        let currency: Currency = self.currency.parse().map_err(|_| {
            BridgeError::Invalid(format!("invalid currency code '{}'", self.currency))
        })?;
        Ok(Money {
            minor_units: self.minor_units,
            currency,
        })
    }
}

impl From<Money> for MoneyDto {
    fn from(m: Money) -> Self {
        Self {
            minor_units: m.minor_units,
            currency: m.currency.to_string(),
        }
    }
}

#[cfg(test)]
#[path = "money_tests.rs"]
mod tests;
