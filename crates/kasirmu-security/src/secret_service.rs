//! Secret Service orchestration for the Linux keyring, minus D-Bus.
//!
//! The Linux backend talks to `org.freedesktop.secrets` over the session
//! bus. That transport is environment-bound — headless CI has no session
//! bus and no Secret Service daemon, so the real roundtrip tests are
//! `#[ignore]`d — but the *decisions* layered on top of it are not:
//! absence vs failure, the delete-then-create overwrite ordering (SEC-9),
//! and the UTF-8 refusal are pure logic over a small set of raw
//! operations.
//!
//! Those decisions therefore live here, in a module that is deliberately
//! **not** behind `#[cfg(target_os = "linux")]`, behind the
//! [`SecretServiceBackend`] seam — the same pattern `keychain_status`
//! established for the macOS predicate (SEC-1) and the macOS/Android
//! backends use for their raw stores. Every CI host exercises this logic
//! against a fake; `linux.rs` keeps only the thin D-Bus adapter that
//! implements the seam against the real service. Before this split the
//! whole Linux backend was one platform-gated file whose tests could not
//! run in CI, so its logic was both unmeasured and unexercised there.

use std::collections::HashMap;

use crate::error::SecurityError;

/// The raw Secret Service operations the keyring logic is built on.
///
/// One method per D-Bus call, addressed by object path exactly as the
/// service API is. Implementations report failures as
/// [`SecurityError::KeyUnavailable`] with the failing call named; absence
/// is *not* an error here — an empty [`search_items`](Self::search_items)
/// result is how the service reports "no such item", and the caller
/// decides what that means.
pub(crate) trait SecretServiceBackend: Send + Sync {
    /// Paths of items whose attributes match `attrs`, partitioned as
    /// `(unlocked, locked)` exactly as the service reports them. A locked
    /// match is present-but-unreadable, never absence.
    fn search_items(
        &self,
        attrs: &HashMap<String, String>,
    ) -> Result<(Vec<String>, Vec<String>), SecurityError>;

    /// Open a plain session; returns the session object path.
    fn open_session(&self) -> Result<String, SecurityError>;

    /// Object path of the default collection.
    fn default_collection(&self) -> Result<String, SecurityError>;

    /// Raw secret bytes of `item`, read over `session`.
    fn get_secret_item(&self, item: &str, session: &str) -> Result<Vec<u8>, SecurityError>;

    /// Delete `item` from its collection.
    fn delete_item(&self, item: &str) -> Result<(), SecurityError>;

    /// Create an item labelled `name` holding `value` in `collection`,
    /// sealed over `session`, replacing any item with matching
    /// attributes at the service's discretion. Callers delete first —
    /// see [`set_secret`].
    fn create_item(
        &self,
        collection: &str,
        session: &str,
        name: &str,
        value: &str,
    ) -> Result<(), SecurityError>;
}

/// The search attributes every kasir.mu item carries: the application tag
/// plus the entry name, so a name resolves to at most the items this app
/// created under it.
pub(crate) fn attributes(name: &str) -> HashMap<String, String> {
    HashMap::from([
        ("application".to_string(), "oz-pos".to_string()),
        ("oz-pos-name".to_string(), name.to_string()),
    ])
}

/// Search for `name`, refusing when any matching item is locked.
///
/// The service partitions matches into unlocked and locked; discarding
/// the locked half (as the D-Bus adapter once did) reads a present
/// secret as absent — the exact failure `keychain_status` exists to
/// prevent on macOS. An absent install key mints and stores a fresh
/// one over rows the locked key decrypts, a write past a locked item
/// leaves a shadow duplicate a later read may return either of, and a
/// delete past it reports "already gone" while the secret remains.
/// Locked-plus-unlocked duplicates are likewise ambiguous, so every
/// door refuses until the operator unlocks the collection; nothing is
/// mutated on the way to refusing.
fn search_unlocked(
    backend: &dyn SecretServiceBackend,
    name: &str,
) -> Result<Vec<String>, SecurityError> {
    let (unlocked, locked) = backend.search_items(&attributes(name))?;
    if !locked.is_empty() {
        return Err(SecurityError::KeyUnavailable(format!(
            "{} item(s) for '{name}' are in a locked Secret Service collection; \
             refusing to treat a locked secret as absent — unlock the keyring and retry",
            locked.len()
        )));
    }
    Ok(unlocked)
}

/// Read `name`: absent is `Ok(None)`, a present-but-unreadable item is an
/// error, and non-UTF-8 secret bytes are refused rather than lossily
/// decoded — a mangled secret read back as a different string would
/// silently fail every later comparison.
///
/// Duplicate unlocked items are read in full and compared: search order
/// is the service's, not a version order, so returning the first match
/// is a coin flip between a live secret and a stale shadow (for the
/// install key, between the key that decrypts existing rows and one
/// that does not). Differing duplicates therefore refuse, naming
/// neither value and mutating nothing — `set_secret`/`delete_secret`
/// still heal by removing every match. Identical duplicates are
/// unambiguous in value and read normally.
pub(crate) fn get_secret(
    backend: &dyn SecretServiceBackend,
    name: &str,
) -> Result<Option<String>, SecurityError> {
    let items = search_unlocked(backend, name)?;
    if items.is_empty() {
        return Ok(None);
    }
    let session = backend.open_session()?;
    let mut secret: Option<String> = None;
    for item in &items {
        let bytes = backend.get_secret_item(item, &session)?;
        let value = String::from_utf8(bytes).map_err(|e| {
            SecurityError::KeyUnavailable(format!("secret is not valid UTF-8: {e}"))
        })?;
        match &secret {
            None => secret = Some(value),
            Some(first) if *first == value => {}
            Some(_) => {
                return Err(SecurityError::KeyUnavailable(format!(
                    "{} duplicate items for '{name}' hold differing values; \
                     refusing to return whichever the service listed first — \
                     rewrite or delete the entry to collapse it to one item",
                    items.len()
                )));
            }
        }
    }
    Ok(crate::blank_secret_as_absent(secret))
}

/// Write `value` under `name`, replacing any existing item.
///
/// Overwrite is delete-then-create because the Secret Service has no
/// transaction, so it can never be made atomic. The delete is NOT
/// best-effort (SEC-9): the previous item must be gone before the
/// replacement is created, because one name resolving to two live items
/// makes a later read return either value. A failed delete therefore
/// aborts the write — before any session or collection work — instead of
/// being swallowed.
pub(crate) fn set_secret(
    backend: &dyn SecretServiceBackend,
    name: &str,
    value: &str,
) -> Result<(), SecurityError> {
    // Before the delete-then-create overwrite: a refused blank write
    // must not delete the existing item on its way to failing.
    crate::refuse_blank_secret_value(name, value)?;
    for item in search_unlocked(backend, name)? {
        backend.delete_item(&item)?;
    }
    let session = backend.open_session()?;
    let collection = backend.default_collection()?;
    backend.create_item(&collection, &session, name, value)
}

/// Delete every item under `name`; `true` when at least one existed.
/// Absence is `Ok(false)`, never an error.
pub(crate) fn delete_secret(
    backend: &dyn SecretServiceBackend,
    name: &str,
) -> Result<bool, SecurityError> {
    let items = search_unlocked(backend, name)?;
    if items.is_empty() {
        return Ok(false);
    }
    for item in &items {
        backend.delete_item(item)?;
    }
    Ok(true)
}

#[cfg(test)]
#[path = "secret_service_tests.rs"]
mod tests;
