/*
findings: 0 unsafe blocks, 0 production unwrap/expect. Keyring trait + InMemoryKeyring + platform dispatch verified; SEC-4 rotate_key atomic (park -> archive -> promote); SEC-6 partially addressed (raw entropy zeroized, hex key in Zeroizing; SecretString for get/set deferred — OS credential stores copy internally). SSL/TLS helpers, mask, error taxonomy verified. 100 tests pass (+7 doctests).
next: SEC-6 residual — SecretString for the Keyring get/set surface | perf: N/A

INCREMENT 2026-09-29 (C1 slice S2b-2, keychain half — NOT a full re-audit):
added Keyring::is_durable (fail-closed default `false`; `true` in the three platform
backends; explicit `false` in InMemoryKeyring) and install_key::{INSTALL_KEY_ENTRY,
resolve_install_key, InstallKeyResolution, InstallKeySource}. resolve_install_key is
generate-once and REFUSES to generate on a non-durable store (C1 hazard H3, the D1
answer of 2026-09-29); a malformed stored entry is an error and is NEVER regenerated.
InstallKeyResolution::Debug is hand-written to redact the secret rather than derived —
the C89 defect class, where a derived Debug printed credentials.
Test count corrected from a stale 88 to the measured 100 (+7 doctests); the 88 was
already 6 low before this change.
*/

//! TLS configuration, PAN masking, and OS credential-store helpers.
//!
//! `kasirmu-security` owns TLS configuration ([`tls`]), sensitive-data masking
//! including the masked-PAN display the cashier flow renders ([`mask`]),
//! platform keychain storage behind the [`Keyring`] trait (with
//! [`Keyring::rotate_key`] staging the SEC-4 rotation), and resolution of the
//! per-install at-rest key ([`install_key`]). It is **not** the crate
//! that encrypts stored values: at-rest encryption of settings and profile
//! credentials is the `encrypt_*` / `decrypt_*` surface in the `kasirmu-crypto`
//! crate, applied by the typed accessors in
//! `platform/core/src/settings/typed.rs`.
//!
//! Those are two different mechanisms and must not be read as one story about
//! "secrets": a keychain entry is an OS credential store addressed by name,
//! while the settings columns are encoded by `kasirmu-crypto` under a derived key.
//!
//! **They are not wired to each other through `oz-pos/encryption-key`** — the
//! entry this crate rotates is read back to report rotation status AND rotated on
//! demand (the keyring command bodies in `crates/kasirmu-bridge/src/security.rs`),
//! and it is NOT the key that any settings or PII ciphertext is derived from.
//! (SEC-B: this paragraph said "read back only to report rotation status", which
//! understated the surface — that file also drives `rotate_key`.)
//!
//! # A second entry, and why the sentence above is now narrower than it was
//!
//! C1 slice S2b added a **different** entry, `oz-pos/at-rest-key.v1`
//! ([`install_key::INSTALL_KEY_ENTRY`]), resolved by
//! [`install_key::resolve_install_key`]. That one **is** intended to become the key
//! the six at-rest families derive from, once slice S2b-2 hands it to
//! `kasirmu_crypto::set_install_key` at boot. So the honest statement is now
//! per-entry rather than crate-wide: `oz-pos/encryption-key` is not the at-rest
//! key, and `oz-pos/at-rest-key.v1` is. They must stay separate — reusing the
//! rotated entry would orphan the settings ciphertext the moment an operator
//! rotated it, because its rotation archives the old value without re-wrapping any
//! stored row.
//!
//! # Keyring
//!
//! The [`Keyring`] trait provides an OS-credential-store abstraction:
//!
//! - **Windows**: Credential Manager (`wincred`)
//! - **Linux**: Secret Service (libsecret / DBus)
//! - **macOS**: Keychain (Security framework)
//! - **Fallback**: In-memory store (development only)
//!
//! Only the first three survive a restart, and [`Keyring::is_durable`] is how a
//! caller asks. It defaults to `false` so a backend must opt in, because the cost
//! of a wrong `true` is a generated key that is gone at the next boot (C1 hazard
//! H3) — see [`install_key::resolve_install_key`], the caller that depends on it.

#![deny(unsafe_code)]

pub mod android;
pub mod error;
pub mod install_key;
// Deliberately NOT platform-gated: the macOS backend that consumes this is
// compiled only on macOS, so a predicate living beside it would be untested on
// every other host — which is how SEC-1 shipped. See the module docs.
pub mod keychain_status;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod machine_id;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod macos;
pub mod mask;
/// Pre-pull backup naming/retention/disposal (moved from kasirmu-bridge
/// 2026-12-27; the bridge re-exports this as `sync::backup`).
pub mod pre_pull_backup;
// Deliberately NOT platform-gated: the Linux backend that consumes this is
// compiled only on Linux, so orchestration living beside it would be
// untested on every other host and unmeasured where the service is absent.
// See the module docs.
// Only the Linux adapter consumes it in production; on other hosts the
// module is exercised by its tests alone, hence the scoped allow.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod secret_service;
#[cfg(test)]
pub mod test_helpers;
pub mod tls;
#[cfg(target_os = "windows")]
pub mod windows;

use rand::TryRng;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub use error::SecurityError;

// ── RotationInfo ─────────────────────────────────────────────────────

/// Information about a completed key rotation.
///
/// Returned by [`Keyring::rotate_key`] so callers can display the
/// new key's creation date, update their local cache, or log the
/// rotation event.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct RotationInfo {
    /// The name of the key that was rotated (e.g. `"oz-pos/encryption-key"`).
    pub key_name: String,
    /// ISO 8601 timestamp of when the new key was created.
    pub created_at: String,
    /// Number of bytes in the generated key.
    pub key_bytes: u32,
}

// ── Keyring trait ────────────────────────────────────────────────────

/// The one blank-setter predicate every backend in this crate calls
/// before touching its store (see [`Keyring::set_secret`]). It cannot
/// live as a trait default wrapper: `set_secret` is a required method
/// with implementations outside this crate, so each backend guards
/// identically through this helper instead. The entry name is named
/// in the refusal; the value never is.
pub(crate) fn refuse_blank_secret_value(name: &str, value: &str) -> Result<(), SecurityError> {
    if value.trim().is_empty() {
        return Err(SecurityError::KeyUnavailable(format!(
            "refusing to store a blank secret for '{name}': blank is unconfigured, \
             use delete_secret to clear an entry"
        )));
    }
    Ok(())
}

/// The read-side twin every backend in this crate applies in
/// `get_secret`: a legacy blank entry (stored before the setter
/// refused blank, or planted by another writer) reads as absent,
/// never `Some(blank)`. Presence-keyed readers take `Some(s)` at
/// face value — device-binding HMAC sign/verify would otherwise run
/// on empty, publicly-known, forgeable key material, and a blank
/// install-key entry would read as malformed and never regenerate.
/// Absent is the repair shape: signing mints a fresh secret,
/// verification refuses, the install key regenerates. A padded real
/// secret passes through verbatim.
pub(crate) fn blank_secret_as_absent(secret: Option<String>) -> Option<String> {
    secret.filter(|value| !value.trim().is_empty())
}

/// OS-level credential store abstraction.
///
/// Implementations store secrets in the platform's native keyring:
/// Windows Credential Manager, Linux Secret Service, or macOS Keychain.
///
/// # Example
///
/// ```no_run
/// # use kasirmu_security::Keyring;
/// # fn example() -> Result<(), Box<dyn std::error::Error>> {
/// let keyring = kasirmu_security::default_keyring()?;
/// keyring.set_secret("api-key", "sk_live_abc123")?;
/// let secret = keyring.get_secret("api-key")?;
/// keyring.delete_secret("api-key")?;
/// # Ok(())
/// # }
/// ```
pub trait Keyring {
    /// Retrieve a secret by name. Returns `None` if the secret doesn't
    /// exist — and also for a present-but-blank legacy entry: blank is
    /// unconfigured (see [`set_secret`](Self::set_secret)), so it must
    /// never reach a presence-keyed reader as `Some(blank)`. Every
    /// backend in this crate enforces this via
    /// `blank_secret_as_absent`; external implementations must read
    /// blank as absent identically.
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError>;

    /// Store a secret, overwriting any existing value with the same
    /// name.
    ///
    /// # Blank values are refused
    ///
    /// An empty or whitespace-only `value` is an error and stores
    /// nothing — in particular it never clobbers an existing secret.
    /// Blank is unconfigured: a present-but-blank entry reads back as
    /// `Some("")`, which presence-keyed readers treat as a configured
    /// credential (device-binding HMAC signing would run on empty,
    /// publicly-known key material; a blank install-key entry would
    /// read as malformed and never regenerate). Clearing an entry is
    /// [`delete_secret`](Self::delete_secret)'s job, never a blank
    /// write. A padded real secret is stored verbatim. Every backend
    /// in this crate enforces this via `refuse_blank_secret_value`;
    /// external implementations must refuse identically.
    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError>;

    /// Delete a secret by name. Returns `true` if the secret existed
    /// and was removed.
    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError>;

    /// Whether this store survives a process restart.
    ///
    /// # Fail-closed default (C1 hazard H3)
    ///
    /// The default is **`false`**: an implementation must opt IN to being trusted
    /// with a generated secret. A default of `true` would let any future
    /// non-durable backend claim durability by omission, and the price of that
    /// mistake is every row written under a key that is gone at the next boot.
    ///
    /// The three platform backends override this to `true`; [`InMemoryKeyring`]
    /// keeps the default and states so explicitly.
    /// [`install_key::resolve_install_key`] is the caller that depends on it.
    fn is_durable(&self) -> bool {
        false
    }

    /// Retrieve the ISO 8601 creation timestamp for a key.
    ///
    /// Returns `None` if the key doesn't exist or no timestamp has
    /// been recorded yet (key was created before rotation tracking
    /// was added).
    fn key_created_at(&self, name: &str) -> Result<Option<String>, SecurityError> {
        self.get_secret(&format!("{name}-created-at"))
    }

    /// Generate a new random 256-bit key, store it under `name`, and
    /// archive the previous key (if any) as `{name}-prev`.
    ///
    /// Uses `get_secret` and `set_secret` for key storage, so
    /// implementors do NOT need to override this unless they need
    /// atomic lock-and-rotate (e.g. [`InMemoryKeyring`]).
    ///
    /// # SEC-4: staged rotation ordering
    ///
    /// OS credential stores have no transaction primitive, so the write
    /// order is staged so that the *only* destructive operation is the
    /// final pointer swap:
    ///
    /// 1. park the fresh key (and timestamp) in `{name}-staging` slots
    /// 2. archive the current key to `{name}-prev`
    /// 3. promote staging → current, then write the timestamp
    /// 4. best-effort cleanup of the staging slots
    ///
    /// A failure before step 3 leaves the current key and the previous
    /// archive untouched — a later rotation simply overwrites any
    /// leftover staging slots. Previously the archive step ran first, so
    /// a failure between archive and swap clobbered `{name}-prev` while
    /// the current key was still the old one.
    fn rotate_key(&self, name: &str) -> Result<RotationInfo, SecurityError> {
        let mut key_bytes = [0u8; 32];
        rand::rngs::SysRng
            .try_fill_bytes(&mut key_bytes)
            .map_err(|e| SecurityError::KeyGenerationFailed(format!("rng error: {e}")))?;

        // SEC-6: scrub the raw entropy buffer as soon as it is encoded,
        // and keep the encoded form in a zeroizing allocation so it does
        // not linger past the rotation.
        let hex_key = Zeroizing::new(hex::encode(key_bytes));
        key_bytes.zeroize();
        let now = chrono::Utc::now().to_rfc3339();

        let staging = format!("{name}-staging");
        let prev = format!("{name}-prev");
        let created_at = format!("{name}-created-at");

        // 1. Park the fresh key in staging — nothing user-visible changed.
        self.set_secret(&staging, &hex_key)?;
        self.set_secret(&format!("{staging}-created-at"), &now)?;

        // 2. Archive the current key (if any). Failures here leave the
        //    current key and the previous archive untouched. A blank
        //    current value is a legacy unconfigured entry: there is
        //    nothing worth archiving, and archiving it would trip the
        //    blank-setter refusal — rotation is the repair path for
        //    such an entry, so it must not refuse on it.
        if let Some(existing) = self
            .get_secret(name)?
            .filter(|existing| !existing.trim().is_empty())
        {
            self.set_secret(&prev, &existing)?;
        }

        // 3. Promote staging → current. The only destructive write.
        self.set_secret(name, &hex_key)?;
        self.set_secret(&created_at, &now)?;

        // 4. Best-effort cleanup of the staging slots.
        let _ = self.delete_secret(&staging);
        let _ = self.delete_secret(&format!("{staging}-created-at"));

        Ok(RotationInfo {
            key_name: name.to_owned(),
            created_at: now,
            key_bytes: 32,
        })
    }
}

// ── Default keyring ─────────────────────────────────────────────────

/// Create the platform-native keyring.
///
/// - Windows → `WindowsCredentialManager`
/// - Linux → `LibSecretKeyring`
/// - macOS/iOS → `MacOsKeychain` (generic-password Keychain API)
/// - Android → `AndroidKeyring` (Keystore-wrapped, app-private blobs)
/// - Other → `InMemoryKeyring` (dev fallback)
pub fn default_keyring() -> Result<Box<dyn Keyring>, SecurityError> {
    #[cfg(target_os = "windows")]
    {
        Ok(Box::new(windows::WindowsCredentialManager::new()?))
    }
    #[cfg(target_os = "linux")]
    {
        Ok(Box::new(linux::LibSecretKeyring::new()?))
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        Ok(Box::new(macos::MacOsKeychain::new()?))
    }
    #[cfg(target_os = "android")]
    {
        Ok(Box::new(android::AndroidKeyring::new()?))
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    )))]
    {
        Ok(Box::<InMemoryKeyring>::default())
    }
}

// ── In-memory keyring (dev fallback) ─────────────────────────────────

/// In-memory-only credential store.
///
/// **This is NOT secure.** Use [`default_keyring`] in production.
/// The in-memory store is intended for development and testing where
/// the platform keyring is unavailable (e.g. CI, WASM, embedded).
#[derive(Default)]
pub struct InMemoryKeyring {
    secrets: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

/// Hand-written, not derived: the map holds live secret material, and a
/// derived `Debug` printed every stored value into any log line, panic
/// message or `dbg!` that formatted the keyring — the same defect class
/// `InstallKeyResolution` documents. The lock is not taken, so formatting
/// can neither block on a holder nor fail on a poisoned mutex.
impl std::fmt::Debug for InMemoryKeyring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InMemoryKeyring")
            .field("secrets", &"<redacted>")
            .finish()
    }
}

impl InMemoryKeyring {
    /// Create a new empty in-memory keyring.
    pub fn new() -> Self {
        Self {
            secrets: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl Keyring for InMemoryKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        let map = self
            .secrets
            .lock()
            .map_err(|e| SecurityError::KeyUnavailable(format!("lock poisoned: {e}")))?;
        Ok(blank_secret_as_absent(map.get(name).cloned()))
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        refuse_blank_secret_value(name, value)?;
        let mut map = self
            .secrets
            .lock()
            .map_err(|e| SecurityError::KeyUnavailable(format!("lock poisoned: {e}")))?;
        map.insert(name.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        let mut map = self
            .secrets
            .lock()
            .map_err(|e| SecurityError::KeyUnavailable(format!("lock poisoned: {e}")))?;
        Ok(map.remove(name).is_some())
    }

    /// SEC-B note: this override does NOT use the staged ordering the trait
    /// documents as the SEC-4 contract — it archives `{name}-prev` and then
    /// overwrites `name` directly, with no staging slot. That is safe here
    /// because the whole map sits behind one `Mutex` and no interleaving is
    /// possible, but it is a deliberate divergence rather than an example of
    /// the contract, and the trait doc should not be read as this method's spec.
    fn rotate_key(&self, name: &str) -> Result<RotationInfo, SecurityError> {
        let mut key_bytes = [0u8; 32];
        rand::rngs::SysRng
            .try_fill_bytes(&mut key_bytes)
            .map_err(|e| SecurityError::KeyGenerationFailed(format!("rng error: {e}")))?;

        // SEC-6: scrub the raw entropy buffer after encoding.
        let hex_key = Zeroizing::new(hex::encode(key_bytes));
        key_bytes.zeroize();
        let now = chrono::Utc::now().to_rfc3339();

        let mut map = self
            .secrets
            .lock()
            .map_err(|e| SecurityError::KeyUnavailable(format!("lock poisoned: {e}")))?;

        // Archive existing key as prev (clone to release borrow before
        // mutating). A blank current value is a legacy unconfigured
        // entry: archiving it would clobber a real `-prev` archive
        // with a value that reads back as absent — the trait default
        // filters it for the same reason.
        if let Some(existing) = map
            .get(name)
            .filter(|existing| !existing.trim().is_empty())
            .cloned()
        {
            map.insert(format!("{name}-prev"), existing);
        }

        map.insert(name.to_owned(), hex_key.to_string());
        map.insert(format!("{name}-created-at"), now.clone());

        Ok(RotationInfo {
            key_name: name.to_owned(),
            created_at: now,
            key_bytes: 32,
        })
    }

    fn key_created_at(&self, name: &str) -> Result<Option<String>, SecurityError> {
        let map = self
            .secrets
            .lock()
            .map_err(|e| SecurityError::KeyUnavailable(format!("lock poisoned: {e}")))?;
        // Blank-as-absent, matching the trait default's route through
        // `get_secret`: a legacy blank companion is unconfigured.
        Ok(blank_secret_as_absent(
            map.get(&format!("{name}-created-at")).cloned(),
        ))
    }

    /// Explicitly NOT durable, and stated rather than left to the trait default.
    ///
    /// This map is rebuilt empty on every process start, so a key generated into
    /// it is gone at the next boot — C1 hazard H3. Saying so here means a reader of
    /// this backend sees the consequence next to the code that causes it, rather
    /// than having to know that the trait's default happens to be `false`.
    fn is_durable(&self) -> bool {
        false
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
