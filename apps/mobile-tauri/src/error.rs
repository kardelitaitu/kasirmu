//! `AppError` — the single error type returned by every Tauri command.
//!
//! Marked `#[serde(tag = "kind", rename_all = "camelCase")]` so the
//! TypeScript side sees a `kind` discriminator field, and `non_exhaustive`
//! so new variants can be added without breaking semver.
//!
//! On the front-end, `ui/src/types/domain.ts` mirrors this shape.
//!
//! `Core` and `Hardware` variants carry a typed `sub_kind` discriminator
//! so the front-end can branch on the specific error variant without
//! parsing the message string.

use kasirmu_core::CoreErrorKind;
use kasirmu_hal::HalErrorKind;
use serde::Serialize;
use thiserror::Error;

/// Discriminated error returned by every `#[tauri::command]`.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AppError {
    /// Wraps any `kasirmu_core::CoreError` (DB, money, currency mismatch, …).
    #[error("core error: {message}")]
    Core {
        /// Typed sub-discriminator mirroring the `CoreError` variant.
        sub_kind: CoreErrorKind,
        /// Human-readable error message.
        message: String,
    },

    /// Wraps any `kasirmu_hal::HalError` (device not found, USB timeout, …).
    #[error("hardware error: {message}")]
    Hardware {
        /// Typed sub-discriminator mirroring the `HalError` variant.
        sub_kind: HalErrorKind,
        /// Human-readable error message.
        message: String,
    },

    /// A Tauri-level error (state missing, invalid argument, …).
    #[error("invalid request: {0}")]
    Invalid(String),

    /// The caller's role does not have the required permission.
    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// Session token is invalid, expired, or not found.
    /// ADR #4 / ADR #7.
    #[error("invalid or expired session")]
    InvalidSession,

    /// Too little free storage to safely stage an update download.
    ///
    /// Raised by the Android in-app updater's storage pre-flight, which needs
    /// room for the APK plus a verified copy and headroom before it opens the
    /// `.part` file. Carrying the numbers to the renderer lets the card name
    /// how much space to free instead of failing mid-write with an opaque IO
    /// error after truncating a resumable partial.
    #[error("insufficient storage: {available_mb} MB available, {required_mb} MB required")]
    InsufficientStorage {
        /// Free storage the download requires, rounded up to whole MiB.
        required_mb: u64,
        /// Free storage currently available on the download volume.
        available_mb: u64,
    },

    /// Catch-all for unexpected internal errors. Logged with full context.
    #[error("internal error: {0}")]
    Internal(String),
}

/// Specta type for `AppError`: the ONE shared derived DTO in the bridge
/// (foundation slice 2026-12-25). The pilot's per-shell mirrors drifted by
/// construction (desktop `topologyValidation` vs tablet
/// `insufficientStorage`); the shared union names both in each shell's
/// generated bindings while the manual `Serialize` impl below remains the
/// runtime truth and still emits only this shell's subset.
impl specta::Type for AppError {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        kasirmu_bridge::error::AppErrorDto::definition(types)
    }
}

impl From<modules_currency::CurrencyError> for AppError {
    fn from(e: modules_currency::CurrencyError) -> Self {
        let core: kasirmu_core::CoreError = e.into();
        core.into()
    }
}

impl From<kasirmu_license::LicenseError> for AppError {
    fn from(e: kasirmu_license::LicenseError) -> Self {
        // Via CoreError so sub_kind/message are exactly what the
        // device-link doors produced before the move to kasirmu-license.
        let core: kasirmu_core::CoreError = e.into();
        core.into()
    }
}

impl From<kasirmu_core::CoreError> for AppError {
    fn from(e: kasirmu_core::CoreError) -> Self {
        Self::Core {
            sub_kind: e.kind(),
            message: e.to_string(),
        }
    }
}

impl From<kasirmu_hal::HalError> for AppError {
    fn from(e: kasirmu_hal::HalError) -> Self {
        Self::Hardware {
            sub_kind: e.kind(),
            message: e.to_string(),
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        #[derive(Serialize)]
        #[serde(tag = "kind", rename_all = "camelCase")]
        enum AppErrorDto<'a> {
            Core {
                #[serde(rename = "subKind")]
                sub_kind: &'a CoreErrorKind,
                message: &'a str,
            },
            Hardware {
                #[serde(rename = "subKind")]
                sub_kind: &'a HalErrorKind,
                message: &'a str,
            },
            Invalid {
                message: &'a str,
            },
            PermissionDenied {
                message: &'a str,
            },
            InvalidSession,
            InsufficientStorage {
                #[serde(rename = "requiredMb")]
                required_mb: u64,
                #[serde(rename = "availableMb")]
                available_mb: u64,
            },
            Internal {
                message: &'a str,
            },
        }

        let dto = match self {
            AppError::Core { sub_kind, message } => AppErrorDto::Core { sub_kind, message },
            AppError::Hardware { sub_kind, message } => AppErrorDto::Hardware { sub_kind, message },
            AppError::Invalid(message) => AppErrorDto::Invalid { message },
            AppError::PermissionDenied(message) => AppErrorDto::PermissionDenied { message },
            AppError::InvalidSession => AppErrorDto::InvalidSession,
            AppError::InsufficientStorage {
                required_mb,
                available_mb,
            } => AppErrorDto::InsufficientStorage {
                required_mb: *required_mb,
                available_mb: *available_mb,
            },
            AppError::Internal(message) => AppErrorDto::Internal { message },
        };
        dto.serialize(serializer)
    }
}

impl From<tauri::Error> for AppError {
    fn from(e: tauri::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        Self::Internal(format!("{e:#}"))
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Core {
            sub_kind: CoreErrorKind::Db,
            message: format!("sqlite: {e}"),
        }
    }
}

impl From<kasirmu_security::SecurityError> for AppError {
    fn from(e: kasirmu_security::SecurityError) -> Self {
        // Parity with the desktop door. Note the disposition this
        // enshrines: SecurityError::PermissionDenied also lands here as
        // Internal, losing its permission class. Whether it should cross
        // as PermissionDenied instead is an open ruling for both shells;
        // the sibling test pins the current shape so changing it is a
        // deliberate act.
        Self::Internal(e.to_string())
    }
}

impl From<platform_core::error::PlatformError> for AppError {
    fn from(e: platform_core::error::PlatformError) -> Self {
        // Route through CoreError (as CurrencyError does above) so a
        // platform Validation refusal keeps its validation subKind
        // instead of being relabelled an internal fault, and other
        // platform failures keep the platform subKind. Mirrors the
        // desktop door (04a66b63d); the tablet previously had no
        // conversion at all.
        let core: kasirmu_core::CoreError = e.into();
        core.into()
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
