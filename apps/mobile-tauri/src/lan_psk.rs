//! The tablet LAN client's credential classification.
//!
//! Lives outside `setup_lan` for the same reason `lan_backoff` does: that module
//! is `#[cfg(not(test))]` (it is Tauri setup code), so anything defined inside it
//! cannot be pinned. The decision here — "is the stored pre-shared key absent, or
//! unreadable?" — is the whole of the fail-closed question and deserves a test.
/// What the stored LAN pre-shared key says about this install's ability to
/// authenticate on the store LAN.
///
/// The three states are NOT interchangeable. `get_lan_server_psk` distinguishes
/// them on purpose (`platform/core/src/settings/typed.rs:721`): `Ok(None)` means
/// the operator never set a key, while `Err` means the key EXISTS and could not
/// be decrypted — a credential integrity failure. `LanClientConfig.psk` turns
/// `None` into a CLEARTEXT connection
/// (`crates/kasirmu-lan/src/client.rs:26`), so collapsing the error into `None`
/// silently downgrades a keyed store LAN to an unauthenticated one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StoredPsk {
    /// No key saved: the LAN is unauthenticated by configuration.
    Unset,
    /// The key exists but cannot be read: an integrity failure, not an absence.
    Unreadable,
    /// A usable key.
    Value(String),
}

impl StoredPsk {
    /// The key to hand the client, or `None` when there is none to hand.
    pub(crate) fn value(self) -> Option<String> {
        match self {
            Self::Value(v) => Some(v),
            Self::Unset | Self::Unreadable => None,
        }
    }
}

/// Classify the typed getter's outcome for the client.
///
/// `Err` is NOT "unset". `get_lan_server_psk` answers `Ok(None)` for an absent
/// key and `Err` for a key that exists but will not decrypt — and the two lead
/// to opposite postures here: an absent key is a legitimately unauthenticated
/// LAN, an unreadable one must stop the client rather than dial in cleartext.
pub(crate) fn classify_stored_psk(
    read: Result<Option<String>, platform_core::PlatformError>,
) -> StoredPsk {
    match read {
        Ok(Some(v)) if !v.trim().is_empty() => StoredPsk::Value(v),
        Ok(_) => StoredPsk::Unset,
        Err(_) => StoredPsk::Unreadable,
    }
}

#[cfg(test)]
#[path = "lan_psk_tests.rs"]
mod tests;
