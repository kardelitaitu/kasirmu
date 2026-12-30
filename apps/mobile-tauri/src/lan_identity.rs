//! The tablet LAN client identity loader.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the one security decision its daemon makes before dialling — which Noise
//! static secret to present, and when to fall back to an ephemeral identity —
//! lived where no test could reach it. It now lives here, and the daemon
//! reads it (same extraction as `lan_backoff`). Identity normalisation
//! and the CRDT tenant gate the daemon also decides on live in
//! `foundation::identity`, shared with every other shell.

/// Sealed per-device Noise static secret for the LAN client identity.
const NOISE_STATIC_SETTING: &str = "lan_client.noise_static";

/// Load the persisted static secret, generating and sealing one on
/// first use. `None` (unreadable/unpersistable) falls back to an
/// ephemeral identity in the client — connectivity over pinnability,
/// logged loudly.
pub(crate) fn load_or_create_noise_static(db: &rusqlite::Connection) -> Option<String> {
    match kasirmu_core::Settings::get(db, NOISE_STATIC_SETTING) {
        // A blank row is unset (LAN-PSK-BLANK-01), not corrupt: it carries
        // no identity to recover, so it regenerates below instead of
        // demoting the tablet to ephemeral forever; a padded sealed row
        // still opens (trim before decrypting).
        Ok(Some(sealed)) if !sealed.trim().is_empty() => {
            match kasirmu_core::crypto::decrypt_lan_psk(sealed.trim()) {
                // Opening is not enough: the plaintext must be a 32-byte hex
                // secret. Wrong material sealed into the slot would otherwise
                // be presented verbatim and fail every handshake with
                // StaticKeyLength, bricking LAN sync instead of falling back
                // to the ephemeral identity below.
                Ok(secret) if is_static_secret_hex(secret.trim()) => {
                    Some(secret.trim().to_string())
                }
                _ => {
                    tracing::error!(
                        "sealed LAN noise static secret could not be opened; using an ephemeral LAN identity this session"
                    );
                    None
                }
            }
        }
        Ok(Some(_)) | Ok(None) => {
            let secret = kasirmu_lan::PskV2Config::fresh_static_secret_hex().ok()?;
            let sealed = kasirmu_core::crypto::encrypt_lan_psk(&secret).ok()?;
            kasirmu_core::Settings::set(db, NOISE_STATIC_SETTING, &sealed).ok()?;
            tracing::info!("generated LAN noise static identity (sealed)");
            Some(secret)
        }
        Err(e) => {
            tracing::error!(error = %e, "could not read LAN noise static secret; using an ephemeral LAN identity");
            None
        }
    }
}

/// A Noise static secret as persisted: 32 bytes, hex-encoded, and
/// not the all-zero key. The LAN crate refuses the all-zero static
/// key (`StaticKeyZero` — the shape a corrupt or failed write
/// produces), so accepting it here would present an identity that
/// fails every handshake instead of falling back to ephemeral; it
/// is also a known secret every such tablet would share.
fn is_static_secret_hex(secret: &str) -> bool {
    secret.len() == 64
        && secret.chars().all(|c| c.is_ascii_hexdigit())
        && secret.bytes().any(|b| b != b'0')
}

#[cfg(test)]
#[path = "lan_identity_tests.rs"]
mod tests;
