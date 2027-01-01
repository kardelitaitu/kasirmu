/*
last audited 25-07-26 by RSA-Agent (modules-giftcards slice A: error verified)
crate: modules-giftcards | status: SAFE | lint: CLEAN
findings: clean thiserror gift-cards error taxonomy (stub)
next: none | perf: N/A
*/
//! Error type for the gift-card domain.
//!
//! Mirrors the shape used by the other module crates (`Db`, `NotFound`,
//! `Validation`) so that promoting this stub to an owning module does not
//! change the error surface its callers already match on. The command
//! bodies in [`commands`](crate::commands) return core failures typed
//! as `CoreError` directly, so they add no variant here.

use thiserror::Error;

/// Errors that can originate in the gift-card domain.
///
/// `#[non_exhaustive]` is load-bearing: promotion will add variants
/// (an insufficient-balance refusal, say), and downstream callers
/// matching on this error to classify a redemption refusal must
/// already carry a wildcard arm so that addition is not a breaking
/// change. Nothing in-crate can see the attribute (it only restricts
/// downstream crates), so it is pinned from outside the crate by
/// this doctest - an exhaustive downstream match must not compile:
///
/// ```compile_fail
/// use modules_giftcards::GiftCardsError;
///
/// fn classify(err: &GiftCardsError) -> &str {
///     match err {
///         GiftCardsError::Db(_) => "db",
///         GiftCardsError::NotFound { .. } => "not_found",
///         GiftCardsError::Validation { .. } => "validation",
///     }
/// }
/// ```
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum GiftCardsError {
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

    /// Input validation failure.
    #[error("validation error on {field}: {message}")]
    Validation {
        /// The field that failed validation.
        field: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },
}

impl GiftCardsError {
    /// Create a validation error for a specific field.
    pub fn validation(field: &'static str, message: impl Into<String>) -> Self {
        Self::Validation {
            field,
            message: message.into(),
        }
    }
}
