//! The LAN peer client's dial decision.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the one security decision its daemon makes before dialling — whether a
//! stored-but-unreadable LAN pre-shared key refuses the pass instead of
//! downgrading to a cleartext connection — lived where no test could reach
//! it. It now lives here, and the daemon reads it (same extraction as
//! `lan_backoff` and `lan_identity`).
//!
//! The rule (MOBILE-LAN-PSK-CLEARTEXT-01): `LanPskState::Unreadable` with a
//! configured server refuses the pass. Dialling with `psk: None` would carry
//! KDS, table and CRDT traffic in cleartext off a credential that exists but
//! cannot be read; `Unset` is the only state that may dial unauthenticated,
//! because an absent key is a legitimately unauthenticated store LAN. The
//! refusal is logged once per unreadable streak, not once per pass: the
//! daemon retries on the base cadence while the key stays unreadable, and a
//! repeated error line for the life of the process is how a real alert gets
//! muted.
//!
//! No configured server is not a refusal, whatever the key state: nothing
//! was going to dial, so there is nothing to refuse and nothing to log.
//! Judging the key first spent the log-once flag on a pass with no peer, so
//! when a server was configured later in the same unreadable streak the
//! refusal that actually kept the tablet off the LAN was silent.

use platform_core::settings::LanPskState;

/// What one daemon pass should do, and how the log-once state moves.
pub(crate) struct LanDialDecision {
    /// The client to start, or `None` to sit this pass out (no server
    /// configured, or the unreadable-key refusal).
    pub(crate) config: Option<kasirmu_lan::LanClientConfig>,
    /// Log the unreadable-key refusal on this pass. True only on the first
    /// refused pass of an unreadable streak.
    pub(crate) log_unreadable_psk: bool,
    /// The log-once flag to carry into the next pass.
    pub(crate) unreadable_psk_logged: bool,
}

/// Decide one dial pass from the already-normalised inputs: `server_addr`
/// and `device_id` arrive trimmed with blank read as absent
/// (`foundation::identity::trimmed_identity`, via the daemon), and a `Set`
/// key arrives verbatim — surrounding space in a key is significant and must
/// match the server's bytes, so it is never trimmed here either.
pub(crate) fn decide_lan_dial(
    server_addr: Option<String>,
    psk: LanPskState,
    device_id: Option<String>,
    noise_static_secret_hex: Option<String>,
    unreadable_psk_logged: bool,
) -> LanDialDecision {
    let Some(server_addr) = server_addr else {
        // Nothing configured: not a failure and not a refusal. A readable
        // key ends any unreadable streak, so a later unreadable key logs
        // again; an unreadable key leaves the flag as it was, so configuring
        // a server mid-streak still gets its one loud refusal.
        return LanDialDecision {
            config: None,
            log_unreadable_psk: false,
            unreadable_psk_logged: unreadable_psk_logged && matches!(psk, LanPskState::Unreadable),
        };
    };
    match psk {
        LanPskState::Unreadable => LanDialDecision {
            config: None,
            log_unreadable_psk: !unreadable_psk_logged,
            unreadable_psk_logged: true,
        },
        psk => LanDialDecision {
            config: Some(kasirmu_lan::LanClientConfig {
                server_addr,
                psk: match psk {
                    LanPskState::Set(v) => Some(v),
                    _ => None,
                },
                noise_static_secret_hex,
                device_id,
                station_ids: vec![],
                want_queue: true,
                want_tables: true,
            }),
            log_unreadable_psk: false,
            unreadable_psk_logged: false,
        },
    }
}

#[cfg(test)]
#[path = "lan_dial_tests.rs"]
mod tests;
