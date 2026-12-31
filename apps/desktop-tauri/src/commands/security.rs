//! Security commands — key rotation, key age, and related PCI-DSS
//! compliance operations.
//!
//! These commands expose the [`kasirmu_security::Keyring`] trait to the
//! front-end so users can rotate encryption keys and monitor key age
//! from the Settings page.
//!
//! Wave B / B3: the bodies live in the headless `kasirmu_bridge::security`
//! module — including the `std::thread::spawn` keyring isolation, which must
//! never be nested inside an async runtime. The two session-free commands
//! stay context-free (they take no `State` at all, exactly as before); the
//! scoped variants borrow a `BridgeCtx` for the F-017 `security:manage`
//! gate and map `BridgeError` back to `AppError` variant-for-variant. The
//! `AppError`-typed pipeline helpers are retained for the sibling test
//! module, which drives the thread-isolated path with an in-memory
//! keyring through the same generic the bridge owns. They are
//! cfg(test)-only: no production caller reaches them, so they stay out
//! of the production shell count instead of shipping as dead code.

#[cfg(test)]
use kasirmu_security::Keyring;
use kasirmu_security::RotationInfo;
use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::security::{ENCRYPTION_KEY_NAME, KeyRotationStatus};

// ── Commands ───────────────────────────────────────────────────────────

/// Get the key rotation status (security:manage).
#[tauri::command]
#[specta::specta]
pub async fn get_key_rotation_info_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<KeyRotationStatus, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::security::get_key_rotation_info_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Rotate (re-generate) the encryption key — the ONLY rotation path this shell
/// registers.
///
/// The ungated twin `rotate_encryption_key` was deleted from this file rather
/// than scoped: it took no session and checked no permission, so any renderer
/// code could regenerate the 256-bit at-rest key and archive the previous one at
/// will — a key-loss denial of service against the local database, with no
/// caller to protect. [`kasirmu_bridge::security::rotate_encryption_key_scoped`]
/// resolves the session and enforces `security:manage` scope-aware before it
/// delegates.
#[tauri::command]
#[specta::specta]
pub async fn rotate_encryption_key_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<RotationInfo, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::security::rotate_encryption_key_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

// Test-only AppError adapters over the moved bridge pipeline: the
// sibling security_tests.rs is their only caller, so they live in a
// cfg(test) module instead of the production shell count.
#[cfg(test)]
mod test_adapters {
    use super::*;

    /// Run a keyring operation outside the Tokio runtime context.
    ///
    /// Thin adapter over `kasirmu_bridge::security::with_keyring`: the name, generic
    /// shape and `Result<_, AppError>` semantics are unchanged so the sibling
    /// test module keeps exercising the thread-isolated pipeline; the thread
    /// isolation itself now lives in the bridge.
    pub(super) async fn with_keyring<T, C, F>(create: C, operation: F) -> Result<T, AppError>
    where
        T: Send + 'static,
        C: FnOnce() -> Result<Box<dyn Keyring>, AppError> + Send + 'static,
        F: FnOnce(&dyn Keyring) -> Result<T, AppError> + Send + 'static,
    {
        kasirmu_bridge::security::with_keyring(create, operation).await
    }

    /// Build the key-rotation status from a caller-supplied keyring factory.
    ///
    /// Thin adapter over the bridge pipeline: unchanged name and shape for the
    /// sibling test module; the status logic itself lives in
    /// `kasirmu_bridge::security::key_rotation_status`.
    pub(super) async fn key_rotation_info_with<C>(create: C) -> Result<KeyRotationStatus, AppError>
    where
        C: FnOnce() -> Result<Box<dyn Keyring>, AppError> + Send + 'static,
    {
        with_keyring(create, |keyring| {
            kasirmu_bridge::security::key_rotation_status(keyring).map_err(AppError::from)
        })
        .await
    }

    /// Read the key-rotation status off an open keyring.
    ///
    /// Thin adapter over `kasirmu_bridge::security::key_rotation_status`: unchanged
    /// name, parameter list and `Result<_, AppError>` type for the sibling test
    /// module.
    pub(super) fn key_rotation_status(
        keyring: &dyn Keyring,
    ) -> Result<KeyRotationStatus, AppError> {
        kasirmu_bridge::security::key_rotation_status(keyring).map_err(AppError::from)
    }
}

#[cfg(test)]
use test_adapters::{key_rotation_info_with, key_rotation_status, with_keyring};

#[cfg(test)]
#[path = "security_tests.rs"]
mod tests;
