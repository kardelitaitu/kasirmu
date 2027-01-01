/*
last audited 25-07-26 by RSA-Agent (modules-kitchen slice A: error verified)
crate: modules-kitchen | status: SAFE | lint: CLEAN
findings: clean thiserror kitchen error taxonomy (stub)
next: none | perf: N/A
*/
//! Error type for the kitchen domain.
//!
//! Mirrors the shape used by the other module crates (`Db`, `NotFound`,
//! `Validation`). Since the 2026-12-30 promotion the service layer also
//! surfaces core failures typed (`Core`), internal faults (`Internal`)
//! and the routing door's named order refusal (`OrderNotFound`); the
//! bridge rebuilds its exact error arms from these, arm-for-arm.

use thiserror::Error;

/// Errors that can originate in the kitchen domain.
///
/// The non_exhaustive attribute is load-bearing: the service layer
/// has already grown variants at promotion (Core, Internal,
/// OrderNotFound) and may grow more, and downstream callers
/// matching on this error to classify a kitchen refusal must
/// already carry a wildcard arm so that addition is not a
/// breaking change. Nothing in-crate can see the attribute (it
/// only restricts downstream crates), so it is pinned from
/// outside the crate by this doctest - an exhaustive downstream
/// match must not compile:
///
/// ```compile_fail
/// use modules_kitchen::KitchenError;
///
/// fn classify(err: &KitchenError) -> &str {
///     match err {
///         KitchenError::Db(_) => "db",
///         KitchenError::NotFound { .. } => "not_found",
///         KitchenError::Core(_) => "core",
///         KitchenError::Internal(_) => "internal",
///         KitchenError::OrderNotFound(_) => "order_not_found",
///         KitchenError::Validation { .. } => "validation",
///     }
/// }
/// ```
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum KitchenError {
    /// A database operation failed.
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    /// A lookup by id returned no row.
    #[error("not found: {entity} {id}")]
    NotFound {
        /// The kind of entity that was being looked up.
        entity: &'static str,
        /// The id that was looked up.
        id: String,
    },

    /// A core store operation failed; the typed discriminator and
    /// message are preserved for the bridge to rebuild.
    #[error(transparent)]
    Core(#[from] kasirmu_core::CoreError),

    /// An internal fault that is neither a store nor a caller error
    /// (for example an unparseable stored runtime plan).
    #[error("{0}")]
    Internal(String),

    /// Routing was asked for an order that does not exist. The text
    /// is the exact refusal the bridge door has always returned.
    #[error("KDS order not found: {0}")]
    OrderNotFound(String),

    /// Input validation failure.
    #[error("validation error on {field}: {message}")]
    Validation {
        /// The field that failed validation.
        field: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },
}

impl KitchenError {
    /// Create a validation error for a specific field.
    pub fn validation(field: &'static str, message: impl Into<String>) -> Self {
        Self::Validation {
            field,
            message: message.into(),
        }
    }
}
