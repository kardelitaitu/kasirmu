//! Sealed LAN identity provisioning for the desktop shell: the
//! operator-passphrase and loopback noise-psk-v2 identities, minted
//! atomically on first use and refused fail-closed when the sealed
//! material cannot be opened or persisted.
//!
//! Split out of `setup_lan.rs` when the atomic first-use mint pushed
//! that file over the 1000-line production budget; the identity
//! loaders are one cohesive concern with no other shell wiring.

/// Setting that holds the sealed noise-psk-v2 material for this terminal:
/// the per-store salt plus this device's static secret, as ONE sealed value
/// so a half-written pair cannot exist.
pub(super) const NOISE_V2_SETTING: &str = "lan_server.noise_v2";

/// Load the persisted noise-psk-v2 material, generating it on first start.
///
/// The salt is generated exactly once per store and reused forever after
/// (regenerating it would silently break every paired peer). The static
/// secret is this device's own key, sealed through the portable-key family —
/// it is never written in plaintext.
///
/// Returns None instead of a half-working identity: if the material cannot be
/// generated, sealed, persisted or opened, this terminal refuses LAN
/// peers (fail closed) and the operator sees an error line. A v2
/// identity that is not persisted is worse than no v2 at all, because it would
/// look healthy until the next restart.
pub(super) fn load_or_create_psk_v2(
    db: &rusqlite::Connection,
    passphrase: &str,
) -> Option<kasirmu_lan::PskV2Config> {
    let config = load_or_create_psk_v2_material(db, passphrase, NOISE_V2_SETTING)?;
    apply_pinned_peers(db, config)
}

/// Sealed random passphrase protecting the loopback listener when no
/// operator PSK is configured. Separate from `lan_server.psk` so
/// auto-provisioning can never silently enable an external bind or
/// masquerade as an operator-set credential.
pub(super) const LOOPBACK_PSK_SETTING: &str = "lan_server.loopback_psk";
/// Sealed v2 material for the loopback passphrase (own slot: setting an
/// operator PSK later must not reuse a salt paired under a different
/// passphrase).
pub(super) const LOOPBACK_NOISE_V2_SETTING: &str = "lan_server.loopback_noise_v2";

/// Auto-provision loopback v2 material: load the sealed random passphrase,
/// or mint and persist one, then adopt the peer pin list as the operator
/// identity does. Any failure returns None and the forwarder fails closed.
pub(super) fn load_or_create_loopback_psk_v2(
    db: &rusqlite::Connection,
) -> Option<kasirmu_lan::PskV2Config> {
    let passphrase = load_or_create_loopback_passphrase(db)?;
    let config = load_or_create_psk_v2_material(db, &passphrase, LOOPBACK_NOISE_V2_SETTING)?;
    apply_pinned_peers(db, config)
}

/// Open a sealed loopback passphrase, refusing blank material.
pub(super) fn decode_loopback_passphrase(sealed: &str) -> Option<String> {
    match kasirmu_core::crypto::decrypt_lan_psk(sealed.trim()) {
        Ok(passphrase) if !passphrase.trim().is_empty() => Some(passphrase),
        _ => {
            tracing::error!(
                "sealed loopback LAN passphrase could not be opened; refusing LAN peers"
            );
            None
        }
    }
}

pub(super) fn load_or_create_loopback_passphrase(db: &rusqlite::Connection) -> Option<String> {
    match kasirmu_core::Settings::get(db, LOOPBACK_PSK_SETTING) {
        // Blank sealed row = unset (regenerates below); padded row trims open.
        Ok(Some(sealed)) if !sealed.trim().is_empty() => decode_loopback_passphrase(&sealed),
        Ok(Some(_)) | Ok(None) => create_sealed_setting(
            db,
            LOOPBACK_PSK_SETTING,
            decode_loopback_passphrase,
            || {
                // 32 random bytes as hex: a passphrase no human types, so
                // entropy is the whole credential.
                let passphrase = kasirmu_lan::PskV2Config::fresh_static_secret_hex().ok()?;
                let sealed = kasirmu_core::crypto::encrypt_lan_psk(&passphrase).ok()?;
                Some((passphrase, sealed))
            },
        )
        .map(|(passphrase, minted)| {
            if minted {
                tracing::info!(
                    "auto-provisioned loopback LAN passphrase (sealed); plain loopback sessions are refused"
                );
            }
            passphrase
        }),
        Err(e) => {
            tracing::error!(error = %e, "could not read loopback LAN passphrase; refusing LAN peers");
            None
        }
    }
}

/// Mint a sealed identity setting on first use, atomically against
/// other callers, returning the value and whether this caller minted
/// it (so logs never claim generation for an adopted winner).
///
/// The caller's first read and the write here are not one step: two
/// first-use callers on separate connections (a second process
/// starting against the same store DB) could both read "absent",
/// each mint an identity, and the later `Settings::set` would
/// overwrite the earlier one -- leaving the loser presenting a
/// pinnable-looking salt/device key this session that silently
/// changes on the next start, the failure the persist-failure arms
/// refuse. `BEGIN IMMEDIATE` takes the SQLite write lock (the
/// production connection's busy_timeout bounds the wait), the row is
/// re-read under it, and a caller that lost the race adopts the
/// winner's identity instead of minting its own. A corrupt winner is
/// adopted as corrupt (refused by `decode`), not overwritten: it
/// may be recoverable material, unlike a blank row.
///
/// Failing to take the lock -- including a caller already inside a
/// transaction, where `BEGIN` is refused -- returns `None` (refuse
/// LAN peers) rather than minting unserialised. Nothing is
/// presented until the commit lands: an unpersisted identity is
/// refused, as before.
pub(super) fn create_sealed_setting<T>(
    db: &rusqlite::Connection,
    setting: &str,
    decode: impl Fn(&str) -> Option<T>,
    mint: impl FnOnce() -> Option<(T, String)>,
) -> Option<(T, bool)> {
    if let Err(e) = db.execute_batch("BEGIN IMMEDIATE") {
        tracing::error!(error = %e, setting, "could not lock sealed LAN identity for first use; refusing LAN peers");
        return None;
    }
    let outcome = match kasirmu_core::Settings::get(db, setting) {
        Ok(Some(sealed)) if !sealed.trim().is_empty() => decode(&sealed).map(|value| (value, false)),
        Ok(Some(_)) | Ok(None) => mint().and_then(|(value, sealed)| {
            match kasirmu_core::Settings::set(db, setting, &sealed) {
                Ok(()) => Some((value, true)),
                Err(e) => {
                    tracing::error!(error = %e, setting, "could not persist sealed LAN identity; refusing LAN peers until re-provisioned");
                    None
                }
            }
        }),
        Err(e) => {
            tracing::error!(error = %e, setting, "could not re-read sealed LAN identity under lock; refusing LAN peers");
            None
        }
    };
    match outcome {
        Some(value) => match db.execute_batch("COMMIT") {
            Ok(()) => Some(value),
            Err(e) => {
                tracing::error!(error = %e, setting, "could not persist sealed LAN identity; refusing LAN peers until re-provisioned");
                let _ = db.execute_batch("ROLLBACK");
                None
            }
        },
        None => {
            let _ = db.execute_batch("ROLLBACK");
            None
        }
    }
}

/// Adopt the operator's peer pin list
/// (`kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING`) onto the loaded identity.
///
/// A missing or blank value is the documented enrolment mode, logged loudly at
/// startup so it is never on by accident. A MALFORMED or unreadable value
/// refuses the identity entirely (`None`): the operator set a pin list
/// intending closed enrolment, so ignoring it would silently reopen
/// enrolment to any passphrase holder — fail-open on a security control.
/// The bridge enrolment doors refuse a malformed list the same way.
pub(super) fn apply_pinned_peers(
    db: &rusqlite::Connection,
    config: kasirmu_lan::PskV2Config,
) -> Option<kasirmu_lan::PskV2Config> {
    let setting = kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING;
    let raw = match kasirmu_core::Settings::get(db, setting) {
        Ok(raw) => raw,
        Err(e) => {
            tracing::error!(error = %e, setting, "could not read the LAN peer pin list; refusing LAN peers");
            return None;
        }
    };
    match kasirmu_lan::PskV2Config::parse_pinned_peers(raw.as_deref()) {
        Ok(keys) if keys.is_empty() => {
            tracing::warn!(
                setting,
                "LAN noise-psk-v2 pin list is EMPTY: enrolment is open, so any holder of the \
                 passphrase AND the store salt can connect. Each first-seen device key is \
                 recorded as pending (lan_server.noise_v2.pending_peers); approve the keys \
                 you trust to close enrolment"
            );
            Some(config)
        }
        Ok(keys) => {
            tracing::info!(
                setting,
                pinned = keys.len(),
                salt = %config.salt_hex(),
                "LAN noise-psk-v2 peer pinning enabled: only these device keys are accepted"
            );
            Some(config.with_pinned_peers(keys))
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                setting,
                "the LAN peer pin list is malformed; refusing LAN peers until it is fixed \
                 (JSON array of 32-byte hex keys)"
            );
            None
        }
    }
}

/// Material loader behind [`load_or_create_psk_v2`] (no pin list).
pub(super) fn load_or_create_psk_v2_material(
    db: &rusqlite::Connection,
    passphrase: &str,
    setting: &str,
) -> Option<kasirmu_lan::PskV2Config> {
    match kasirmu_core::Settings::get(db, setting) {
        // Blank sealed row = unset (generates below); padded row trims open.
        Ok(Some(sealed)) if !sealed.trim().is_empty() => {
            decode_psk_v2_material(passphrase, &sealed)
        }
        Ok(Some(_)) | Ok(None) => create_sealed_setting(
            db,
            setting,
            |sealed| decode_psk_v2_material(passphrase, sealed).map(|config| (config, None)),
            || mint_psk_v2_material(passphrase),
        )
        .map(|((config, public_hex), minted)| {
            if minted {
                tracing::info!(
                    salt = %config.salt_hex(),
                    static_public = %public_hex.as_deref().unwrap_or_default(),
                    "generated LAN noise-psk-v2 material (new per-store salt, new device key)"
                );
            }
            config
        }),
        Err(e) => {
            tracing::error!(
                error = %e,
                "could not read LAN noise-psk-v2 material; refusing LAN peers until re-provisioned"
            );
            None
        }
    }
}

/// Open sealed v2 material, refusing material that cannot be opened:
/// regenerating over it would mint a new salt/device key and break
/// every paired peer while looking healthy.
pub(super) fn decode_psk_v2_material(
    passphrase: &str,
    sealed: &str,
) -> Option<kasirmu_lan::PskV2Config> {
    match kasirmu_lan::PskV2Config::unseal(passphrase, sealed.trim()) {
        Ok(config) => {
            tracing::info!(
                salt = %config.salt_hex(),
                "LAN noise-psk-v2 material loaded (per-store salt reused)"
            );
            Some(config)
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                "sealed LAN noise-psk-v2 material could not be opened; this terminal will refuse LAN peers (fail closed, no plain/v1 fallback) until it is re-provisioned"
            );
            None
        }
    }
}

/// Generate and seal fresh v2 material for [`create_sealed_setting`]:
/// the config, its static public key for the generation log, and
/// the sealed row. Unpersisted v2 material is a broken identity (a
/// restart would mint a new salt and every paired peer would fail),
/// so any failure here refuses instead of serving it.
pub(super) fn mint_psk_v2_material(
    passphrase: &str,
) -> Option<((kasirmu_lan::PskV2Config, Option<String>), String)> {
    let (config, public_hex) = match kasirmu_lan::PskV2Config::generate(passphrase) {
        Ok(generated) => generated,
        Err(e) => {
            tracing::error!(
                error = %e,
                "could not generate LAN noise-psk-v2 material; refusing LAN peers until re-provisioned"
            );
            return None;
        }
    };
    match config.seal() {
        Ok(sealed) => Some(((config, Some(public_hex)), sealed)),
        Err(e) => {
            tracing::error!(
                error = %e,
                "could not seal LAN noise-psk-v2 material; refusing LAN peers until re-provisioned"
            );
            None
        }
    }
}
