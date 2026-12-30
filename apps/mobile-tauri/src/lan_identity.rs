//! The tablet LAN client identity loader.
//!
//! The one security decision the LAN daemon makes before dialling —
//! which Noise static secret to present, and when to fall back to an
//! ephemeral identity — lives here, where tests can reach it, and the
//! daemon in `setup_lan.rs` reads it (same extraction as `lan_backoff`
//! and `lan_dial`). Identity normalisation and the CRDT tenant gate
//! the daemon also decides on live in `foundation::identity`, shared
//! with every other shell.
//!
//! An unavailable identity (corrupt sealed row, unreadable settings,
//! unpersistable mint) falls back to ephemeral and is loud — but once
//! per unavailable streak, not once per pass. The daemon re-reads its
//! configuration every 15 s in-session and on every reconnect pass,
//! invoking this loader each time, so an unconditional error line
//! repeated for the life of the process: the alert-muting spam the
//! PSK and server-address log-once flags in `lan_dial` exist to
//! prevent, on the one loader that had no such discipline. The
//! decision therefore returns whether to log, mirroring `lan_dial`;
//! a successful load ends the streak and re-arms the log.

/// Sealed per-device Noise static secret for the LAN client identity.
const NOISE_STATIC_SETTING: &str = "lan_client.noise_static";

/// What one identity load decided, and how the log-once state moves.
pub(crate) struct NoiseStaticLoad {
    /// The persisted static secret, or `None` to fall back to an
    /// ephemeral identity in the client.
    pub(crate) secret: Option<String>,
    /// Log the unavailable identity on this pass. True only on the
    /// first failed load of an unavailable streak.
    pub(crate) log_unavailable: bool,
    /// The log-once flag to carry into the next pass.
    pub(crate) unavailable_logged: bool,
    /// Why the identity is unavailable, for the one loud log line.
    pub(crate) unavailable_reason: Option<String>,
}

impl NoiseStaticLoad {
    fn loaded(secret: String) -> Self {
        Self {
            secret: Some(secret),
            log_unavailable: false,
            unavailable_logged: false,
            unavailable_reason: None,
        }
    }

    fn unavailable(reason: String, unavailable_logged: bool) -> Self {
        Self {
            secret: None,
            log_unavailable: !unavailable_logged,
            unavailable_logged: true,
            unavailable_reason: Some(reason),
        }
    }
}

/// Load the persisted static secret, generating and sealing one on
/// first use. Unavailable (unreadable/corrupt/unpersistable) falls
/// back to an ephemeral identity in the client — connectivity over
/// pinnability, logged loudly once per streak by the caller.
pub(crate) fn load_or_create_noise_static(
    db: &rusqlite::Connection,
    unavailable_logged: bool,
) -> NoiseStaticLoad {
    let loaded = match kasirmu_core::Settings::get(db, NOISE_STATIC_SETTING) {
        // A blank row is unset (LAN-PSK-BLANK-01), not corrupt: it carries
        // no identity to protect or recover, so it regenerates below instead of
        // demoting the tablet to ephemeral forever; a padded sealed row
        // still opens (trim before decrypting).
        Ok(Some(sealed)) if !sealed.trim().is_empty() => decode_sealed(&sealed),
        Ok(Some(_)) | Ok(None) => create_noise_static(db),
        Err(e) => Err(format!("could not read LAN noise static secret: {e}")),
    };
    match loaded {
        Ok(secret) => NoiseStaticLoad::loaded(secret),
        Err(reason) => NoiseStaticLoad::unavailable(reason, unavailable_logged),
    }
}

/// Open a sealed row, refusing material that is not a usable secret.
fn decode_sealed(sealed: &str) -> Result<String, String> {
    match kasirmu_core::crypto::decrypt_lan_psk(sealed.trim()) {
        // Opening is not enough: the plaintext must be a 32-byte hex
        // secret. Wrong material sealed into the slot would otherwise
        // be presented verbatim and fail every handshake with
        // StaticKeyLength, bricking LAN sync instead of falling back
        // to the ephemeral identity.
        Ok(secret) if is_static_secret_hex(secret.trim()) => Ok(secret.trim().to_string()),
        _ => Err("sealed LAN noise static secret could not be opened".to_string()),
    }
}

/// Mint the identity on first use, atomically against other callers.
///
/// The read in `load_or_create_noise_static` and the write here are
/// not one step: two first-use callers on separate connections (a
/// second daemon pass, a second process) could both read "absent",
/// each mint a secret, and the later `Settings::set` would overwrite
/// the earlier one — leaving the loser presenting a pinnable-looking
/// key this session that silently changes on the next pass, the
/// failure the persist-failure arm refuses. `BEGIN IMMEDIATE` takes
/// the SQLite write lock (the production connection's busy_timeout
/// bounds the wait), the row is re-read under it, and a caller that
/// lost the race adopts the winner's identity instead of minting
/// its own. A corrupt winner is adopted as corrupt (ephemeral), not
/// overwritten: it may be recoverable material, unlike a blank row.
///
/// Failing to take the lock — including a caller already inside a
/// transaction, where `BEGIN` is refused — is unavailable
/// (ephemeral this pass) rather than minting unserialised.
fn create_noise_static(db: &rusqlite::Connection) -> Result<String, String> {
    if let Err(e) = db.execute_batch("BEGIN IMMEDIATE") {
        return Err(format!(
            "could not lock LAN noise static secret for first use: {e}"
        ));
    }
    // (secret, minted_here): the log line must not claim generation
    // for an adopted winner, and neither may be presented until the
    // commit lands — an unpersisted identity is refused, as before.
    let outcome = match kasirmu_core::Settings::get(db, NOISE_STATIC_SETTING) {
        Ok(Some(sealed)) if !sealed.trim().is_empty() => {
            decode_sealed(&sealed).map(|secret| (secret, false))
        }
        Ok(Some(_)) | Ok(None) => {
            let minted = (|| {
                let secret = kasirmu_lan::PskV2Config::fresh_static_secret_hex().ok()?;
                let sealed = kasirmu_core::crypto::encrypt_lan_psk(&secret).ok()?;
                kasirmu_core::Settings::set(db, NOISE_STATIC_SETTING, &sealed).ok()?;
                Some(secret)
            })();
            minted
                .map(|secret| (secret, true))
                .ok_or_else(|| "could not mint and seal a LAN noise static secret".to_string())
        }
        Err(e) => Err(format!(
            "could not re-read LAN noise static secret under lock: {e}"
        )),
    };
    match outcome {
        Ok((secret, minted)) => match db.execute_batch("COMMIT") {
            Ok(()) => {
                if minted {
                    tracing::info!("generated LAN noise static identity (sealed)");
                }
                Ok(secret)
            }
            Err(e) => {
                let _ = db.execute_batch("ROLLBACK");
                Err(format!("could not persist LAN noise static secret: {e}"))
            }
        },
        Err(reason) => {
            let _ = db.execute_batch("ROLLBACK");
            Err(reason)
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
