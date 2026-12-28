/*
last audited 26-09-26 by DSH (SEC-1 CLOSED)
crate: kasirmu-security | status: SAFE | lint: N/A (platform-gated, source-reviewed on Windows host)
findings: SEC-1 CLOSED. Not-found detection no longer searches the debug string; both sites compare the numeric code via `crate::keychain_status::status_means_item_not_found`, which is defined in a NON-platform-gated module precisely because this file cannot be compiled or tested off macOS. The old predicate contained two independent defects, both measured this pass: `e.code()` was already in hand and was being discarded, and `"-128"` is a prefix of every code in the `-128xx` range, so a genuine failure such as `-12800` was reported as an absent item — a storage error silently downgraded to `Ok(None)` in `get_secret`, and to `Ok(false)` ("already gone") in `delete_secret`. The old comment also recorded `errSecUnimplemented = -128`; `security-framework-sys` defines it as `-4`, and `-128` is not an errSec not-found code at all.
next: none for SEC-1 | perf: N/A

INCREMENT 2026-12-26 (keychain measurability seam — NOT a full re-audit):
the raw generic-password calls moved behind `GenericPasswordBackend`, injected
into `MacOsKeychain` as a boxed trait object. The production default is
`SecurityFrameworkBackend`, which issues exactly the same
`security_framework::passwords` calls with the same service name and the same
error strings as before; only tests substitute a fake. Reason: over SSH there
is no GUI session and the login keychain cannot prompt, so
`set_generic_password` fails with errSecInteractionNotAllowed ("User
interaction is not allowed") and the roundtrip/overwrite tests could not run
at all in that environment, leaving this module's mapping logic (not-found vs
genuine failure, UTF-8 refusal, error propagation) unmeasured. The real-keychain
tests are now `#[ignore]`d with that reason, mirroring the Linux backend's
D-Bus-bound tests, and the fake-backed tests pin the same assertions plus the
refusal paths. The three thin `SecurityFrameworkBackend` forwarding methods
remain environment-bound by construction.
*/
//! macOS Keychain implementation of [`Keyring`].
//!
//! Wraps the Security framework (`Security.framework`) to store
//! secrets in the user's default keychain.
//!
//! The raw generic-password operations sit behind
//! `GenericPasswordBackend` so the mapping logic in the [`Keyring`]
//! implementation — absence vs genuine failure, UTF-8 refusal, error
//! propagation — is testable with a fake backend. That matters because the
//! real keychain is environment-bound: in a session without a GUI (for
//! example over SSH) the login keychain cannot prompt to unlock, and writes
//! fail with `errSecInteractionNotAllowed`. Production always uses
//! `SecurityFrameworkBackend`; the injection point is test-only.

use crate::Keyring;
use crate::error::SecurityError;
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

use crate::keychain_status::status_means_item_not_found;

/// Keychain service name every entry is stored under.
const SERVICE: &str = "OZ-POS";

/// A raw generic-password failure: the numeric Security-framework status
/// code plus its rendered message.
///
/// The code is carried separately from the message because absence
/// detection compares the code exactly (SEC-1); the message is only for
/// the human-readable error surface.
#[derive(Debug, Clone)]
pub(crate) struct BackendError {
    code: i32,
    message: String,
}

impl BackendError {
    pub(crate) fn new(code: i32, message: String) -> Self {
        Self { code, message }
    }

    /// The numeric status code (an `errSec*` value for the real backend).
    pub(crate) fn code(&self) -> i32 {
        self.code
    }
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The raw generic-password operations [`MacOsKeychain`] is built on.
///
/// One method per Security-framework call, addressed by `(service,
/// account)` exactly as the framework API is. Implementations must report
/// a missing item as a [`BackendError`] whose code is
/// `errSecItemNotFound` — the [`Keyring`] layer, not the backend, decides
/// that this means absence.
pub(crate) trait GenericPasswordBackend: Send + Sync {
    /// Read the password bytes for `(service, account)`.
    fn get_generic_password(&self, service: &str, account: &str) -> Result<Vec<u8>, BackendError>;

    /// Create or replace the password for `(service, account)`.
    fn set_generic_password(
        &self,
        service: &str,
        account: &str,
        value: &[u8],
    ) -> Result<(), BackendError>;

    /// Delete the password for `(service, account)`.
    fn delete_generic_password(&self, service: &str, account: &str) -> Result<(), BackendError>;
}

/// Production backend: forwards to the Security framework unchanged.
struct SecurityFrameworkBackend;

impl GenericPasswordBackend for SecurityFrameworkBackend {
    fn get_generic_password(&self, service: &str, account: &str) -> Result<Vec<u8>, BackendError> {
        get_generic_password(service, account)
            .map_err(|e| BackendError::new(e.code(), e.to_string()))
    }

    fn set_generic_password(
        &self,
        service: &str,
        account: &str,
        value: &[u8],
    ) -> Result<(), BackendError> {
        set_generic_password(service, account, value)
            .map_err(|e| BackendError::new(e.code(), e.to_string()))
    }

    fn delete_generic_password(&self, service: &str, account: &str) -> Result<(), BackendError> {
        delete_generic_password(service, account)
            .map_err(|e| BackendError::new(e.code(), e.to_string()))
    }
}

/// macOS Keychain keyring.
///
/// Stores secrets in the user's default login keychain using the
/// Security framework's generic password API with service `OZ-POS`
/// and account name `{name}`.
pub struct MacOsKeychain {
    backend: Box<dyn GenericPasswordBackend>,
}

impl MacOsKeychain {
    /// Create a new macOS Keychain instance backed by the real
    /// Security framework.
    pub fn new() -> Result<Self, SecurityError> {
        Ok(Self {
            backend: Box::new(SecurityFrameworkBackend),
        })
    }

    /// Create an instance over an injected backend. Test-only: production
    /// code must go through [`MacOsKeychain::new`] so the real keychain
    /// is always the store of record.
    #[cfg(test)]
    pub(crate) fn with_backend(backend: Box<dyn GenericPasswordBackend>) -> Self {
        Self { backend }
    }
}

impl Keyring for MacOsKeychain {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        match self.backend.get_generic_password(SERVICE, name) {
            Ok(bytes) => {
                let s = String::from_utf8(bytes).map_err(|e| {
                    SecurityError::KeyUnavailable(format!("keychain password not valid UTF-8: {e}"))
                })?;
                Ok(crate::blank_secret_as_absent(Some(s)))
            }
            Err(e) if status_means_item_not_found(e.code()) => Ok(None),
            Err(e) => Err(SecurityError::KeyUnavailable(format!(
                "get_generic_password failed: {e}"
            ))),
        }
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        crate::refuse_blank_secret_value(name, value)?;
        self.backend
            .set_generic_password(SERVICE, name, value.as_bytes())
            .map_err(|e| SecurityError::KeyUnavailable(format!("set_generic_password failed: {e}")))
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        match self.backend.delete_generic_password(SERVICE, name) {
            Ok(()) => Ok(true),
            Err(e) if status_means_item_not_found(e.code()) => Ok(false),
            Err(e) => Err(SecurityError::KeyUnavailable(format!(
                "delete_generic_password failed: {e}"
            ))),
        }
    }

    /// The Keychain persists across restarts, so a generated key survives
    /// (C1 hazard H3). Opting in explicitly is the trait's fail-closed contract.
    fn is_durable(&self) -> bool {
        true
    }

    // `rotate_key` and `key_created_at` use the default implementations
    // from the `Keyring` trait.
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
