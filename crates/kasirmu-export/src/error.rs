//! Export error type.
//!
//! Display forms are wire-identical to the `CoreError` variants this code
//! raised while it lived in kasirmu-core (`internal error: …`,
//! `validation error on {field}: {message}`); kasirmu-core converts back
//! via `From<ExportError> for CoreError`, so every message a caller renders
//! is unchanged by the extraction.

use thiserror::Error;

/// Errors that can originate in analytics export / report email / cloud
/// warehouse delivery.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ExportError {
    /// An unexpected internal error (serialization, crypto, I/O, HTTP, etc.).
    #[error("internal error: {0}")]
    Internal(String),

    /// A value failed input validation.
    #[error("validation error on {field}: {message}")]
    Validation {
        /// The field that failed validation.
        field: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_forms_match_core_error_wire() {
        assert_eq!(
            ExportError::Internal("boom".into()).to_string(),
            "internal error: boom"
        );
        assert_eq!(
            ExportError::Validation {
                field: "dataset",
                message: "unknown".into(),
            }
            .to_string(),
            "validation error on dataset: unknown"
        );
    }
}
