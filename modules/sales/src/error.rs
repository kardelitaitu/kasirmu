/*
last audited 25-07-26 by RSA-Agent (modules-sales slice B: error verified)
crate: modules-sales | status: SAFE | lint: CLEAN
findings: clean thiserror sales error taxonomy with validation helper
next: none | perf: N/A
*/
//! Error type for the sales domain.

use kasirmu_core::db::namespaced::NamespaceError;
use thiserror::Error;

/// Errors that can originate in the sales domain.
#[derive(Debug, Error)]
pub enum SalesError {
    /// A database operation failed.
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    /// A namespace check rejected the statement (Phase 3 P3.2).
    #[error("namespace error: {0}")]
    Namespace(#[from] NamespaceError),

    /// A serialization error.
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    /// An invalid sale status transition.
    #[error("invalid transition: {0}")]
    InvalidTransition(#[from] foundation::InvalidTransition),

    /// A lookup by id returned no row.
    #[error("not found: {entity} {id}")]
    NotFound {
        /// The kind of entity that was being looked up.
        entity: &'static str,
        /// The id that was looked up.
        id: String,
    },

    /// A compare-and-set write matched zero rows: the row moved between the
    /// read that chose the predicate and the write that carried it.
    ///
    /// The sales twin (`crates/kasirmu-core/src/db/sales_crud.rs`) resolves the
    /// same race with `CoreError::Conflict`, so a module caller can tell "gone"
    /// (`NotFound`) from "changed under me" without string matching.
    #[error("conflict: {entity} {field} changed before the write landed")]
    Conflict {
        /// The kind of entity whose row moved.
        entity: &'static str,
        /// The field that changed.
        field: &'static str,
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

impl SalesError {
    /// Create a validation error for a specific field.
    pub fn validation(field: &'static str, message: impl Into<String>) -> Self {
        Self::Validation {
            field,
            message: message.into(),
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
