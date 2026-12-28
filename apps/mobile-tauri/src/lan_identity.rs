//! The tablet LAN client identity loader.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the one security decision its daemon makes before dialling — which Noise
//! static secret to present, and when to fall back to an ephemeral identity —
//! lived where no test could reach it. It now lives here, and the daemon
//! reads it (same extraction as `lan_backoff`). The CRDT tenant gate —
//! whether a replicated batch belongs to this store at all — is the other
//! such decision and lives here for the same reason.

/// Sealed per-device Noise static secret for the LAN client identity.
const NOISE_STATIC_SETTING: &str = "lan_client.noise_static";

/// Load the persisted static secret, generating and sealing one on
/// first use. `None` (unreadable/unpersistable) falls back to an
/// ephemeral identity in the client — connectivity over pinnability,
/// logged loudly.
pub(crate) fn load_or_create_noise_static(db: &rusqlite::Connection) -> Option<String> {
    match kasirmu_core::Settings::get(db, NOISE_STATIC_SETTING) {
        Ok(Some(sealed)) => match kasirmu_core::crypto::decrypt_lan_psk(&sealed) {
            // Opening is not enough: the plaintext must be a 32-byte hex
            // secret. Wrong material sealed into the slot would otherwise
            // be presented verbatim and fail every handshake with
            // StaticKeyLength, bricking LAN sync instead of falling back
            // to the ephemeral identity below.
            Ok(secret) if is_static_secret_hex(secret.trim()) => Some(secret.trim().to_string()),
            _ => {
                tracing::error!(
                    "sealed LAN noise static secret could not be opened; using an ephemeral LAN identity this session"
                );
                None
            }
        },
        Ok(None) => {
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

/// A Noise static secret as persisted: 32 bytes, hex-encoded.
fn is_static_secret_hex(secret: &str) -> bool {
    secret.len() == 64 && secret.chars().all(|c| c.is_ascii_hexdigit())
}

/// Normalize a stored/wire LAN value (server address, tenant id) before
/// it is dialled or compared: surrounding whitespace is operator paste
/// noise, and a blank value is an absent one.
pub(crate) fn trimmed_lan_value(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Whether a replicated CRDT batch belongs to this store, judged on
/// EVERY item in the batch.
///
/// `apply_crdt_delta_batch` inserts the whole batch into this store's
/// outbox, so judging only the first item (the previous gate) let a
/// batch whose first item was this store's — or blank — carry another
/// tenant's sale/stock mutations into this store and on to the cloud,
/// defeating LAN-DELTA-APPLIED-TO-EVERY-STORE-01. A blank item tenant
/// is unstamped (queued before tenant stamping) and keeps the legacy
/// apply; any stamped item naming a different tenant than a stamped
/// store refuses the batch, and a batch mixing two stamped tenants
/// refuses even for an unstamped store — it cannot belong to one
/// store. Surrounding whitespace is paste noise on both sides.
pub(crate) fn crdt_batch_belongs_to_store<'a>(
    store_tenant: Option<&str>,
    item_tenants: impl IntoIterator<Item = &'a str>,
) -> bool {
    let store = store_tenant.map(str::trim).filter(|t| !t.is_empty());
    let mut batch_tenant: Option<&str> = None;
    for item in item_tenants {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        match batch_tenant {
            None => batch_tenant = Some(item),
            Some(seen) if seen != item => return false,
            _ => {}
        }
    }
    match (store, batch_tenant) {
        (Some(store), Some(batch)) => store == batch,
        _ => true,
    }
}

#[cfg(test)]
#[path = "lan_identity_tests.rs"]
mod tests;
