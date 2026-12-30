/*
last audited 25-07-26 by RSA-Agent
crate: kasirmu-security | status: SAFE | lint: N/A (platform-gated, source-reviewed on Windows host)
findings: SEC-2 embeds a private tokio Runtime and block_on per op — panics if invoked from an async context; SEC-9 FIXED 2026-10-04 the Delete inside set_secret is no longer swallowed (`let _ =` removed, the error now aborts the write) — a failed supersede would have left the old value live under the same name; atomicity itself is unachievable for a Secret Service that has no transaction; "plain" OpenSession sends secrets unencrypted over D-Bus
next: reentrancy strategy for Runtime; numeric error matching; SEC-9 documents that atomic set is impossible without a Secret Service transaction | perf: per-instance runtime + D-Bus connection is heavy for short-lived use

INCREMENT 2026-12-26 (secret-service measurability seam — NOT a full re-audit):
the orchestration (absence vs failure, SEC-9 delete-then-create ordering,
UTF-8 refusal) moved to the non-platform-gated `secret_service` module
behind `SecretServiceBackend`, mirroring the macOS backend's
GenericPasswordBackend split of the same day. This file is now only the
D-Bus adapter: one `call` helper carrying the error-message discipline,
one backend method per service call, and `LibSecretKeyring` delegating to
the shared logic. Reason: the real-service tests are #[ignore]d (no
session bus in CI), so as one platform-gated file this backend's logic
was unexercised and unmeasured on the Linux CI that grades coverage —
486/736 lines for the crate, the shortfall almost entirely this file —
while the macOS measurement that set the floor never compiled it.
Wire behaviour is unchanged: same destination, paths, interfaces,
method names, argument tuples, and error strings as before the split.
*/
//! Linux Secret Service (libsecret / DBus) implementation of [`Keyring`].
//!
//! Talks to the `org.freedesktop.secrets` DBus service to store and
//! retrieve secrets. The decision logic lives in
//! `crate::secret_service`; this module is the transport adapter.

use std::collections::HashMap;

use tokio::runtime::Runtime;
use zbus::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::Keyring;
use crate::error::SecurityError;
use crate::secret_service::{self, SecretServiceBackend};

const SECRET_SERVICE: &str = "org.freedesktop.secrets";
const SECRET_PATH: &str = "/org/freedesktop/secrets";
const SECRET_IFACE: &str = "org.freedesktop.Secret.Service";
const COLLECTION_IFACE: &str = "org.freedesktop.Secret.Collection";
const ITEM_IFACE: &str = "org.freedesktop.Secret.Item";

/// Linux Secret Service keyring.
///
/// Stores secrets in the FreeDesktop Secret Service using the
/// `org.freedesktop.secrets` DBus API.
pub struct LibSecretKeyring {
    backend: Box<dyn SecretServiceBackend>,
}

impl LibSecretKeyring {
    /// Create a new libsecret keyring instance.
    pub fn new() -> Result<Self, SecurityError> {
        Ok(Self {
            backend: Box::new(DbusBackend::new()?),
        })
    }

    /// Create an instance over an injected backend. Test-only: production
    /// code must go through [`LibSecretKeyring::new`] so the real Secret
    /// Service is always the store of record.
    #[cfg(test)]
    pub(crate) fn with_backend(backend: Box<dyn SecretServiceBackend>) -> Self {
        Self { backend }
    }
}

impl Keyring for LibSecretKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        secret_service::get_secret(self.backend.as_ref(), name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        secret_service::set_secret(self.backend.as_ref(), name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        secret_service::delete_secret(self.backend.as_ref(), name)
    }

    /// The Secret Service persists across restarts, so a generated key survives
    /// (C1 hazard H3). Opting in explicitly is the trait's fail-closed contract.
    fn is_durable(&self) -> bool {
        true
    }
}

/// Production backend: the session-bus connection plus the private
/// runtime each call blocks on (SEC-2: panics from an async context).
struct DbusBackend {
    rt: Runtime,
    conn: Connection,
}

impl DbusBackend {
    fn new() -> Result<Self, SecurityError> {
        let rt = Runtime::new().map_err(|e| {
            SecurityError::KeyUnavailable(format!("failed to create tokio runtime: {e}"))
        })?;
        let conn = rt.block_on(Connection::session()).map_err(|e| {
            SecurityError::KeyUnavailable(format!("failed to connect to session D-Bus: {e}"))
        })?;
        Ok(Self { rt, conn })
    }

    /// Backend over an already-built connection. Test-only: lets the
    /// wire adapter run against a peer-to-peer fake Secret Service
    /// instead of the session bus.
    #[cfg(test)]
    pub(crate) fn with_connection(rt: Runtime, conn: Connection) -> Self {
        Self { rt, conn }
    }

    /// One Secret Service method call, with the error discipline every
    /// call site used to repeat: a transport failure and a body that
    /// does not deserialize are both `KeyUnavailable` naming the method.
    fn call<B, R>(
        &self,
        path: &str,
        iface: &str,
        method: &str,
        body: &B,
    ) -> Result<R, SecurityError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'s> zbus::zvariant::DynamicDeserialize<'s>,
    {
        let msg = self
            .rt
            .block_on(
                self.conn
                    .call_method(Some(SECRET_SERVICE), path, Some(iface), method, body),
            )
            .map_err(|e| SecurityError::KeyUnavailable(format!("{method} failed: {e}")))?;
        msg.body().deserialize().map_err(|e| {
            SecurityError::KeyUnavailable(format!("{method} body deserialize failed: {e}"))
        })
    }

    /// [`call`](Self::call) for methods whose reply body carries nothing
    /// the caller reads (`Delete`): the reply is still awaited, so a
    /// service-side failure surfaces instead of being assumed away.
    fn call_unit<B>(
        &self,
        path: &str,
        iface: &str,
        method: &str,
        body: &B,
    ) -> Result<(), SecurityError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.rt
            .block_on(
                self.conn
                    .call_method(Some(SECRET_SERVICE), path, Some(iface), method, body),
            )
            .map(|_| ())
            .map_err(|e| SecurityError::KeyUnavailable(format!("{method} failed: {e}")))
    }
}

impl SecretServiceBackend for DbusBackend {
    fn search_items(
        &self,
        attrs: &HashMap<String, String>,
    ) -> Result<(Vec<String>, Vec<String>), SecurityError> {
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            self.call(SECRET_PATH, SECRET_IFACE, "SearchItems", &(attrs,))?;
        Ok((
            unlocked.iter().map(ToString::to_string).collect(),
            locked.iter().map(ToString::to_string).collect(),
        ))
    }

    fn open_session(&self) -> Result<String, SecurityError> {
        let (_output, session): (OwnedValue, OwnedObjectPath) = self.call(
            SECRET_PATH,
            SECRET_IFACE,
            "OpenSession",
            &("plain", Value::new("")),
        )?;
        Ok(session.to_string())
    }

    fn default_collection(&self) -> Result<String, SecurityError> {
        let path: OwnedObjectPath =
            self.call(SECRET_PATH, SECRET_IFACE, "ReadAlias", &("default",))?;
        Ok(path.to_string())
    }

    fn get_secret_item(&self, item: &str, session: &str) -> Result<Vec<u8>, SecurityError> {
        let session = OwnedObjectPath::try_from(session).map_err(|e| {
            SecurityError::KeyUnavailable(format!("invalid session path {session:?}: {e}"))
        })?;
        let (_session, bytes, _mime): (OwnedObjectPath, Vec<u8>, String) =
            self.call(item, ITEM_IFACE, "GetSecret", &(&session,))?;
        Ok(bytes)
    }

    fn delete_item(&self, item: &str) -> Result<(), SecurityError> {
        self.call_unit(item, ITEM_IFACE, "Delete", &())
    }

    fn create_item(
        &self,
        collection: &str,
        session: &str,
        name: &str,
        value: &str,
    ) -> Result<(), SecurityError> {
        let session = OwnedObjectPath::try_from(session).map_err(|e| {
            SecurityError::KeyUnavailable(format!("invalid session path {session:?}: {e}"))
        })?;
        let properties = HashMap::from([
            (
                "org.freedesktop.Secret.Item.Label".to_string(),
                Value::new(name.to_string()),
            ),
            (
                "org.freedesktop.Secret.Item.Attributes".to_string(),
                Value::new(secret_service::attributes(name)),
            ),
        ]);
        let secret = (session, value.as_bytes().to_vec(), "text/plain".to_string());
        let (_item, _created): (OwnedObjectPath, bool) = self.call(
            collection,
            COLLECTION_IFACE,
            "CreateItem",
            &(properties, secret, true),
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
