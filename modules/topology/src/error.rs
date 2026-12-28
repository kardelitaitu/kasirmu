//! Error type for the topology domain.
//!
//! Arm-for-arm the failure shapes the topology bodies produced as
//! `BridgeError` before they moved here: the bridge wrapper maps each
//! arm onto the same-named `BridgeError` variant, so the IPC wire shape
//! (kind, sub-kind, message, validation fields) never moves.

/// Errors that can originate in the topology persistence/semantics layer.
#[derive(Debug, thiserror::Error)]
pub enum TopologyError {
    /// A core failure, carried untouched so the bridge keeps its typed
    /// sub-discriminator and message byte-for-byte.
    #[error("core error: {0}")]
    Core(#[from] kasirmu_core::CoreError),

    /// A raw SQLite failure. The bridge maps this onto its Core/Db arm
    /// with the `sqlite: ` message prefix it has always produced.
    #[error("core error: sqlite: {0}")]
    Db(#[from] rusqlite::Error),

    /// Invalid request/argument (caller-named refusal).
    #[error("invalid request: {0}")]
    Invalid(String),

    /// Authorization denial (warehouse quota).
    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// Structured validation failure raised by the topology compiler.
    #[error("topology validation error: {message}")]
    TopologyValidation {
        /// Stable machine-readable validation code.
        code: String,
        /// Node associated with the failure, when applicable.
        node_id: Option<String>,
        /// Wire associated with the failure, when applicable.
        wire_id: Option<String>,
        /// Port associated with the failure, when applicable.
        port_id: Option<String>,
        /// Human-readable fallback message.
        message: String,
    },

    /// Catch-all internal fault (corrupt stored payload, serialisation).
    #[error("internal error: {0}")]
    Internal(String),
}

impl From<foundation::ValidationError> for TopologyError {
    fn from(e: foundation::ValidationError) -> Self {
        Self::Invalid(e.message)
    }
}

impl From<foundation::topology::TopologyValidationError> for TopologyError {
    fn from(e: foundation::topology::TopologyValidationError) -> Self {
        Self::TopologyValidation {
            code: e.code,
            node_id: e.node_id,
            wire_id: e.wire_id,
            port_id: e.port_id,
            message: e.message,
        }
    }
}

impl From<foundation::topology_envelope::TopologyEnvelopeError> for TopologyError {
    fn from(e: foundation::topology_envelope::TopologyEnvelopeError) -> Self {
        // Arm-for-arm: caller-named refusals stay Invalid, corrupt stored
        // payloads stay Internal, and the structured validation shape is
        // rebuilt field-for-field.
        use foundation::topology_envelope::TopologyEnvelopeError as E;
        match e {
            E::Invalid(message) => Self::Invalid(message),
            E::Internal(message) => Self::Internal(message),
            E::Validation(v) => Self::from(v),
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
