//! Licence error type.
//!
//! Display forms are wire-identical to the `CoreError` variants this code
//! raised while it lived in kasirmu-core (`internal error: …`,
//! `invalid subscription signature: …`); kasirmu-core converts back via
//! `From<LicenseError> for CoreError`, so every message a caller renders
//! is unchanged by the extraction.

use thiserror::Error;

/// Errors that can originate in licence verification / activation.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum LicenseError {
    /// An unexpected internal error (serialization, crypto, I/O, HTTP, etc.).
    #[error("internal error: {0}")]
    Internal(String),

    /// A value failed input validation (a user-actionable licence-server
    /// refusal at a device-link door). Display is wire-identical to
    /// `CoreError::Validation`, which kasirmu-core converts it back to.
    #[error("validation error on {field}: {message}")]
    Validation {
        /// The field that failed validation.
        field: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },

    /// The subscription signature is invalid or tampered (ADR #5).
    #[error("invalid subscription signature: {0}")]
    InvalidSubscriptionSignature(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_forms_match_core_error_wire() {
        assert_eq!(
            LicenseError::Internal("boom".into()).to_string(),
            "internal error: boom"
        );
        assert_eq!(
            LicenseError::Validation {
                field: "link_code",
                message: "refused".into()
            }
            .to_string(),
            "validation error on link_code: refused"
        );
        assert_eq!(
            LicenseError::InvalidSubscriptionSignature("bad sig".into()).to_string(),
            "invalid subscription signature: bad sig"
        );
    }
}
