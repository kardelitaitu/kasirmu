//! `BridgeError` — the error type returned by every headless bridge operation.
//!
//! This is the tauri-free mirror of `apps/desktop-tauri/src/error.rs::AppError`.
//! The bridge crate never names a UI shell type, so command bodies extracted
//! here compile and run without tauri; each shim converts a `BridgeError`
//! back into `AppError` variant-for-variant, which keeps the on-the-wire
//! `AppErrorDto` shape (and the `ui/src/types/domain.ts` mirror) unchanged.
//!
//! `Core` carries a typed `sub_kind` discriminator so the front end can
//! branch on the specific failure without parsing the message string.
//!
//! [`AppErrorDto`] is the ONE derived Specta type for the `AppError` wire
//! shape (foundation slice 2026-12-25). The pilot carried a private mirror
//! in each shell and they had already drifted by construction: desktop
//! names `topologyValidation`, tablet names `insufficientStorage`. The
//! shared type is the union both shells' generated bindings name; each
//! shell still emits only its own subset through its manual `Serialize`
//! impl, so the runtime wire is unchanged variant-for-variant. It lives
//! in the bridge because it names both `CoreErrorKind` and `HalErrorKind`
//! and the bridge is the tauri-free IPC layer depending on both.

/// Error type for every headless bridge operation; mapped to `AppError` at the shim.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BridgeError {
    /// Wraps any `kasirmu_core::CoreError` (mirrors `AppError::Core`).
    #[error("core error: {message}")]
    Core {
        /// Typed sub-discriminator mirroring the `CoreError` variant.
        sub_kind: kasirmu_core::CoreErrorKind,
        /// Human-readable message.
        message: String,
    },
    /// Wraps any `kasirmu_hal::HalError` (device not found, USB timeout, …)
    /// (mirrors `AppError::Hardware`).
    #[error("hardware error: {message}")]
    Hardware {
        /// Typed sub-discriminator mirroring the `HalError` variant.
        sub_kind: kasirmu_hal::HalErrorKind,
        /// Human-readable error message.
        message: String,
    },
    /// Invalid request/argument (mirrors `AppError::Invalid`).
    #[error("invalid request: {0}")]
    Invalid(String),
    /// Authorization denial (mirrors `AppError::PermissionDenied`).
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    /// Unknown/expired session token (mirrors `AppError::InvalidSession`).
    #[error("invalid or expired session")]
    InvalidSession,
    /// Structured validation failure raised by the topology compiler
    /// (mirrors `AppError::TopologyValidation`).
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
    /// Catch-all (mirrors `AppError::Internal`).
    #[error("internal error: {0}")]
    Internal(String),
}

impl From<foundation::ValidationError> for BridgeError {
    fn from(e: foundation::ValidationError) -> Self {
        Self::Invalid(e.message)
    }
}

impl From<foundation::data_paths::DataPathError> for BridgeError {
    fn from(e: foundation::data_paths::DataPathError) -> Self {
        // Arm-for-arm: traversal and mid-write faults stay Internal,
        // caller-named refusals stay Invalid — the wire shape the
        // helpers produced before they moved to foundation.
        match e {
            foundation::data_paths::DataPathError::Invalid(message) => Self::Invalid(message),
            foundation::data_paths::DataPathError::Internal(message) => Self::Internal(message),
        }
    }
}

impl From<foundation::sync_dto::SyncSettingsError> for BridgeError {
    fn from(e: foundation::sync_dto::SyncSettingsError) -> Self {
        // The one Invalid arm maps onto the same-named variant with
        // the message byte-for-byte — the wire shape the sync
        // settings helpers produced before they moved to foundation.
        match e {
            foundation::sync_dto::SyncSettingsError::Invalid(message) => Self::Invalid(message),
        }
    }
}

impl From<foundation::topology_envelope::TopologyEnvelopeError> for BridgeError {
    fn from(e: foundation::topology_envelope::TopologyEnvelopeError) -> Self {
        // Arm-for-arm: caller-named refusals stay Invalid, corrupt stored
        // payloads stay Internal, and the structured validation shape is
        // rebuilt field-for-field — the wire shape the topology helpers
        // produced before they moved to foundation.
        use foundation::topology_envelope::TopologyEnvelopeError as E;
        match e {
            E::Invalid(message) => Self::Invalid(message),
            E::Internal(message) => Self::Internal(message),
            E::Validation(v) => Self::TopologyValidation {
                code: v.code,
                node_id: v.node_id,
                wire_id: v.wire_id,
                port_id: v.port_id,
                message: v.message,
            },
        }
    }
}

impl From<foundation::audit_dto::AuditInputError> for BridgeError {
    fn from(e: foundation::audit_dto::AuditInputError) -> Self {
        // The one arm is the caller-named input refusal the audit
        // helpers produced before they moved to foundation.
        match e {
            foundation::audit_dto::AuditInputError::Invalid(message) => Self::Invalid(message),
        }
    }
}

impl From<kasirmu_license::LicenseError> for BridgeError {
    fn from(e: kasirmu_license::LicenseError) -> Self {
        // Via CoreError so sub_kind/message are exactly what the
        // device-link doors produced before the move to kasirmu-license.
        let core: kasirmu_core::CoreError = e.into();
        core.into()
    }
}

impl From<kasirmu_core::CoreError> for BridgeError {
    fn from(e: kasirmu_core::CoreError) -> Self {
        Self::Core {
            sub_kind: e.kind(),
            message: e.to_string(),
        }
    }
}

impl From<modules_staff::policy::StaffPolicyError> for BridgeError {
    fn from(e: modules_staff::policy::StaffPolicyError) -> Self {
        // Arm-for-arm: authorization refusals stay PermissionDenied,
        // caller-named refusals stay Invalid, and a store fault keeps
        // its Core discriminator and message — the wire shape the
        // staff policy bodies produced before they moved to
        // modules-staff.
        use modules_staff::policy::StaffPolicyError as E;
        match e {
            E::PermissionDenied(message) => Self::PermissionDenied(message),
            E::Invalid(message) => Self::Invalid(message),
            E::Core(core) => Self::from(core),
        }
    }
}

impl From<modules_currency::CurrencyError> for BridgeError {
    fn from(e: modules_currency::CurrencyError) -> Self {
        let core: kasirmu_core::CoreError = e.into();
        core.into()
    }
}

impl From<modules_sales::pos_helpers::PosHelperError> for BridgeError {
    fn from(e: modules_sales::pos_helpers::PosHelperError) -> Self {
        // Arm-for-arm: caller-named refusals stay Invalid, corrupt
        // stored payloads stay Internal, and core failures keep their
        // typed discriminator — the wire shape the POS helpers
        // produced before they moved to modules-sales.
        use modules_sales::pos_helpers::PosHelperError as E;
        match e {
            E::Invalid(message) => Self::Invalid(message),
            E::Internal(message) => Self::Internal(message),
            E::Core(core) => core.into(),
        }
    }
}

impl From<modules_topology::TopologyError> for BridgeError {
    fn from(e: modules_topology::TopologyError) -> Self {
        // Arm-for-arm: core failures keep their typed discriminator and
        // message, raw SQLite faults keep the Core/Db `sqlite: ` shape,
        // and Invalid/PermissionDenied/Internal/TopologyValidation are
        // rebuilt field-for-field — the wire shape the topology bodies
        // produced before they moved to modules-topology.
        use modules_topology::TopologyError as E;
        match e {
            E::Core(core) => core.into(),
            E::Db(db) => db.into(),
            E::Invalid(message) => Self::Invalid(message),
            E::PermissionDenied(message) => Self::PermissionDenied(message),
            E::TopologyValidation {
                code,
                node_id,
                wire_id,
                port_id,
                message,
            } => Self::TopologyValidation {
                code,
                node_id,
                wire_id,
                port_id,
                message,
            },
            E::Internal(message) => Self::Internal(message),
        }
    }
}

impl From<modules_kitchen::KitchenError> for BridgeError {
    fn from(e: modules_kitchen::KitchenError) -> Self {
        // Arm-for-arm: core failures keep their typed discriminator,
        // raw SQLite faults keep the Core/Db `sqlite: ` shape, the
        // routing order refusal stays Invalid with its exact text, and
        // Internal is rebuilt field-for-field — the wire shape the KDS
        // bodies produced before they moved to modules-kitchen.
        use modules_kitchen::KitchenError as E;
        match e {
            E::Core(core) => core.into(),
            E::Db(db) => db.into(),
            E::Internal(message) => Self::Internal(message),
            E::OrderNotFound(id) => Self::Invalid(format!("KDS order not found: {id}")),
            E::NotFound { .. } | E::Validation { .. } => Self::Invalid(e.to_string()),
            _ => Self::Internal(e.to_string()),
        }
    }
}

impl From<modules_purchasing::PurchasingError> for BridgeError {
    fn from(e: modules_purchasing::PurchasingError) -> Self {
        // Arm-for-arm: core failures keep their typed discriminator
        // and message, raw SQLite faults keep the Core/Db `sqlite: `
        // shape, and the validators' refusals stay Invalid with
        // their exact text — the wire shape the purchasing bodies
        // produced before they moved to modules-purchasing.
        use modules_purchasing::PurchasingError as E;
        match e {
            E::Core(core) => core.into(),
            E::Db(db) => db.into(),
            E::Invalid(message) => Self::Invalid(message),
            E::NotFound { .. } | E::Validation { .. } => Self::Invalid(e.to_string()),
            _ => Self::Internal(e.to_string()),
        }
    }
}

impl From<rusqlite::Error> for BridgeError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Core {
            sub_kind: kasirmu_core::CoreErrorKind::Db,
            message: format!("sqlite: {e}"),
        }
    }
}

impl From<platform_core::desktop_link::LoopbackError> for BridgeError {
    fn from(e: platform_core::desktop_link::LoopbackError) -> Self {
        match e {
            platform_core::desktop_link::LoopbackError::Invalid(m) => Self::Invalid(m),
            platform_core::desktop_link::LoopbackError::Internal(m) => Self::Internal(m),
        }
    }
}

impl From<kasirmu_media::MediaError> for BridgeError {
    fn from(e: kasirmu_media::MediaError) -> Self {
        match e {
            // The webp pipeline's refusals are the image doors'
            // Invalid arm, message verbatim (no Display prefix).
            kasirmu_media::MediaError::InvalidImage(m) => Self::Invalid(m),
            other => Self::Internal(other.to_string()),
        }
    }
}

impl From<platform_core::error::PlatformError> for BridgeError {
    fn from(e: platform_core::error::PlatformError) -> Self {
        Self::Internal(e.to_string())
    }
}

impl From<kasirmu_hal::HalError> for BridgeError {
    fn from(e: kasirmu_hal::HalError) -> Self {
        Self::Hardware {
            sub_kind: e.kind(),
            message: e.to_string(),
        }
    }
}

/// Shared Specta type for the `AppError` wire shape (see module doc).
/// Derived `Serialize` here must stay variant-for-variant identical to
/// each shell's manual `AppError: Serialize` impl; the sibling tests pin
/// the exact JSON of every variant, including the two shell-only kinds.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AppErrorDto {
    /// Wraps a core error with its typed sub-discriminator.
    Core {
        /// Typed sub-discriminator mirroring the `CoreError` variant.
        #[serde(rename = "subKind")]
        sub_kind: kasirmu_core::CoreErrorKind,
        /// Human-readable error message.
        message: String,
    },
    /// Wraps a hardware error with its typed sub-discriminator.
    Hardware {
        /// Typed sub-discriminator mirroring the `HalError` variant.
        #[serde(rename = "subKind")]
        sub_kind: kasirmu_hal::HalErrorKind,
        /// Human-readable error message.
        message: String,
    },
    /// Invalid request/argument.
    Invalid {
        /// Human-readable error message.
        message: String,
    },
    /// Authorization denial.
    PermissionDenied {
        /// Human-readable error message.
        message: String,
    },
    /// Unknown/expired session token.
    InvalidSession,
    /// Structured topology-compiler validation failure (desktop shell).
    TopologyValidation {
        /// Stable machine-readable validation code.
        code: String,
        /// Node associated with the failure, when applicable.
        #[serde(rename = "nodeId")]
        node_id: Option<String>,
        /// Wire associated with the failure, when applicable.
        #[serde(rename = "wireId")]
        wire_id: Option<String>,
        /// Port associated with the failure, when applicable.
        #[serde(rename = "portId")]
        port_id: Option<String>,
        /// Human-readable fallback message.
        message: String,
    },
    /// Too little free storage to stage an update download (tablet shell).
    InsufficientStorage {
        /// Free storage the download requires, in whole MiB.
        #[serde(rename = "requiredMb")]
        required_mb: u64,
        /// Free storage currently available, in whole MiB.
        #[serde(rename = "availableMb")]
        available_mb: u64,
    },
    /// Catch-all internal error.
    Internal {
        /// Human-readable error message.
        message: String,
    },
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
