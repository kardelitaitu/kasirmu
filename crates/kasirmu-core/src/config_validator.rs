//! Startup configuration validator — core shim over `foundation`.
//!
//! The pure validation logic (collect-all-failures checks over a
//! caller-supplied map, URL userinfo redaction) moved to
//! `foundation::config_validator` on 2026-12-28 (core-ceiling
//! extraction). This module keeps the live-environment entry point,
//! which reads process state and therefore does not belong in the
//! foundation tier, and re-exports the moved surface so
//! `kasirmu_core::config_validator::…` call sites are unchanged.

use std::collections::HashMap;

pub use foundation::config_validator::{ConfigValidationError, validate_config_with};

/// Validate all known configuration variables from the live environment.
/// Returns a list of errors (empty list means all checks passed).
///
/// This function is designed to be called at startup — it collects *all*
/// failures rather than short-circuiting on the first one, so the operator
/// can fix everything in one pass.
///
/// # Errors
///
/// Returns every [`ConfigValidationError`] found, in check order.
pub fn validate_config() -> Result<(), Vec<ConfigValidationError>> {
    let vars: HashMap<String, String> = std::env::vars().collect();
    validate_config_with(&vars)
}

#[cfg(test)]
#[path = "config_validator_tests.rs"]
mod tests;
