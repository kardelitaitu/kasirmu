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
            LicenseError::InvalidSubscriptionSignature("bad sig".into()).to_string(),
            "invalid subscription signature: bad sig"
        );
    }
}
