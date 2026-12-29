//! Android Keystore implementation of [`Keyring`].
//!
//! The wrapping key never leaves the Android Keystore: the Kotlin
//! `mu.kasir.mobile.AtRestKeyStore` object generates a non-exportable
//! AES-256-GCM key in `AndroidKeyStore` (alias `kasirmu.at-rest-wrap.v1`),
//! seals each secret under it with the entry name as AAD, and persists only
//! the wrapped blob (`iv:ciphertext`, Base64) in app-private
//! SharedPreferences with a synchronous `commit()`. This module is the Rust
//! half: it reaches that object over JNI and presents it as a durable
//! [`Keyring`], which is what lets `install_key::resolve_install_key`
//! generate the per-install at-rest key on Android instead of refusing on
//! the in-memory fallback and leaving every credential family on the
//! public-constant derivation.
//!
//! # How the JavaVM arrives here
//!
//! The single `JNI_OnLoad` symbol lives in `kasirmu-hal` (Bluetooth
//! transport); it forwards the captured VM to `set_java_vm` here (the
//! Android-only `pub fn` below, cfg'd out on host targets). If that
//! never ran, every operation errors — it never falls back to a
//! non-durable store, because a silent fallback is the defect this backend
//! exists to close.
//!
//! # Testability
//!
//! The raw store sits behind [`AndroidSecretBackend`] (the macOS backend's
//! pattern), so the mapping logic — absence vs failure, durability — is
//! testable on a host with a fake. Production always uses the JNI backend.

use crate::Keyring;
use crate::error::SecurityError;

/// The raw wrapped-secret operations [`AndroidKeyring`] is built on.
///
/// Implementations must report a missing entry as `Ok(None)` and a genuine
/// failure (Keystore unavailable, key invalidated, context not initialised)
/// as an error — collapsing a failure into absence would let
/// `resolve_install_key` generate a fresh key over rows the old key wrote.
pub trait AndroidSecretBackend: Send + Sync {
    /// Read and unwrap the secret stored under `name`.
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError>;
    /// Wrap and durably persist `value` under `name`.
    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError>;
    /// Delete the entry under `name`; `true` when one existed.
    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError>;
}

/// Android Keystore-backed keyring. Durable: wrapped blobs survive restart
/// and the wrapping key is non-exportable.
pub struct AndroidKeyring {
    backend: Box<dyn AndroidSecretBackend>,
}

impl AndroidKeyring {
    /// Create the production keyring over the JNI/Kotlin store.
    ///
    /// # Errors
    /// [`SecurityError::KeyUnavailable`] on non-Android targets, where this
    /// backend cannot exist; Android construction itself is infallible and
    /// per-operation failures surface from the trait methods.
    pub fn new() -> Result<Self, SecurityError> {
        #[cfg(target_os = "android")]
        {
            Ok(Self {
                backend: Box::new(jni_backend::JniSecretBackend),
            })
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(SecurityError::KeyUnavailable(
                "Android Keystore backend is only available on Android".into(),
            ))
        }
    }

    /// Create an instance over an injected backend (tests).
    #[cfg(test)]
    pub(crate) fn with_backend(backend: Box<dyn AndroidSecretBackend>) -> Self {
        Self { backend }
    }
}

impl Keyring for AndroidKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        Ok(crate::blank_secret_as_absent(
            self.backend.get_secret(name)?,
        ))
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        crate::refuse_blank_secret_value(name, value)?;
        self.backend.set_secret(name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        self.backend.delete_secret(name)
    }

    /// Wrapped blobs persist in app-private storage and the wrapping key
    /// persists in the Keystore, so a generated install key survives
    /// restart — the H3 condition `resolve_install_key` checks.
    fn is_durable(&self) -> bool {
        true
    }
}

/// Capture the JVM handed to `JNI_OnLoad` (owned by `kasirmu-hal`, which
/// forwards it here). Set-once: the first VM wins, mirroring the HAL slot,
/// so in-flight callers never attach on a replaced pointer.
#[cfg(target_os = "android")]
pub fn set_java_vm(vm: jni::JavaVM) {
    jni_backend::set_java_vm(vm);
}

#[cfg(target_os = "android")]
mod jni_backend {
    // JNI is unsafe by nature (raw VM pointer, attach guards); the allow is
    // confined to this android-only module, mirroring kasirmu-hal.
    #![allow(unsafe_code)]

    use super::AndroidSecretBackend;
    use crate::error::SecurityError;
    use jni::objects::{JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::sync::Mutex;

    static VM: Mutex<Option<JavaVM>> = Mutex::new(None);

    pub(super) fn set_java_vm(vm: JavaVM) {
        match VM.lock() {
            Ok(mut slot) => {
                if slot.is_none() {
                    *slot = Some(vm);
                }
            }
            Err(poisoned) => {
                let mut slot = poisoned.into_inner();
                if slot.is_none() {
                    *slot = Some(vm);
                }
            }
        }
    }

    fn with_env<T>(
        f: impl FnOnce(&mut JNIEnv) -> jni::errors::Result<T>,
    ) -> Result<T, SecurityError> {
        let vm_ptr = {
            let guard = match VM.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard
                .as_ref()
                .map(JavaVM::get_java_vm_pointer)
                .ok_or_else(|| {
                    SecurityError::KeyUnavailable(
                        "JNI VM not captured (JNI_OnLoad did not run)".into(),
                    )
                })?
        };
        // SAFETY: pointer copied from the set-once stored JavaVM; ART owns
        // the pointee for the process lifetime and from_raw only re-wraps.
        let vm = unsafe { JavaVM::from_raw(vm_ptr) }
            .map_err(|e| SecurityError::KeyUnavailable(format!("jni vm: {e}")))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| SecurityError::KeyUnavailable(format!("jni attach: {e}")))?;
        f(&mut env).map_err(|e| {
            if env.exception_check().unwrap_or(false) {
                let mut text = String::default();
                if let Ok(throwable) = env.exception_occurred() {
                    if let Ok(value) =
                        env.call_method(&throwable, "getMessage", "()Ljava/lang/String;", &[])
                    {
                        if let Ok(obj) = value.l() {
                            let jstr: JString = obj.into();
                            if let Ok(s) = env.get_string(&jstr) {
                                text = s.to_string_lossy().into_owned();
                            }
                        }
                    }
                }
                let _ = env.exception_clear();
                SecurityError::KeyUnavailable(if text.is_empty() {
                    "android keystore exception (no message)".into()
                } else {
                    text
                })
            } else {
                SecurityError::KeyUnavailable(format!("jni: {e}"))
            }
        })
    }

    const STORE_CLASS: &str = "mu/kasir/mobile/AtRestKeyStore";

    pub(super) struct JniSecretBackend;

    impl AndroidSecretBackend for JniSecretBackend {
        fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
            with_env(|env| {
                let jname = env.new_string(name)?;
                let result = env
                    .call_static_method(
                        STORE_CLASS,
                        "getSecret",
                        "(Ljava/lang/String;)Ljava/lang/String;",
                        &[JValue::Object(&JObject::from(jname))],
                    )?
                    .l()?;
                if result.is_null() {
                    return Ok(None);
                }
                let jstr: JString = result.into();
                Ok(Some(env.get_string(&jstr)?.to_string_lossy().into_owned()))
            })
        }

        fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
            let ok = with_env(|env| {
                let jname = env.new_string(name)?;
                let jvalue = env.new_string(value)?;
                env.call_static_method(
                    STORE_CLASS,
                    "setSecret",
                    "(Ljava/lang/String;Ljava/lang/String;)Z",
                    &[
                        JValue::Object(&JObject::from(jname)),
                        JValue::Object(&JObject::from(jvalue)),
                    ],
                )?
                .z()
            })?;
            if ok {
                Ok(())
            } else {
                Err(SecurityError::KeyUnavailable(
                    "android keystore store refused the write (not initialised or commit failed)"
                        .into(),
                ))
            }
        }

        fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
            with_env(|env| {
                let jname = env.new_string(name)?;
                env.call_static_method(
                    STORE_CLASS,
                    "deleteSecret",
                    "(Ljava/lang/String;)Z",
                    &[JValue::Object(&JObject::from(jname))],
                )?
                .z()
            })
        }
    }
}

#[cfg(test)]
#[path = "android_tests.rs"]
mod tests;
