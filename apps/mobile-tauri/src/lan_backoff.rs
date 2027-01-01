//! The LAN peer client's reconnect ladder.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the one stateful decision its daemon makes — how long to wait before the
//! next attempt — lived where no test could reach it. It now lives here, and
//! the daemon reads it.
//!
//! The rule (LAN-RECONNECT-BACKOFF-01): a failed attempt doubles the wait up
//! to a cap; a session that lasted long enough to be called healthy, or a
//! failed lookup of a peer that was never configured, resets it to the base.
//! Before this the ladder only ever grew: one desktop restart too many left a
//! tablet reconnecting on a 30-second cadence for the rest of its life, and a
//! server configured after boot went unnoticed for as long as 30 seconds.

use std::time::Duration;

/// The wait before the first retry, and the wait the ladder resets to.
pub(crate) const LAN_BACKOFF_BASE: Duration = Duration::from_secs(5);

/// The longest the ladder will wait between attempts.
pub(crate) const LAN_BACKOFF_MAX: Duration = Duration::from_secs(30);

/// How long a session must last to count as healthy rather than a flap.
pub(crate) const LAN_SESSION_HEALTHY: Duration = Duration::from_secs(30);

/// The wait before the next attempt, given the last wait, whether a peer was
/// configured at all, and how long the attempt (or session) lasted.
///
/// - Nothing configured: return the base. A missing setting is not a failure,
///   and treating it as one is how a server configured after boot used to go
///   unnoticed for 30 seconds.
/// - A session that reached [`LAN_SESSION_HEALTHY`]: return the base. The peer
///   proved itself reachable; the next drop starts from the bottom.
/// - Otherwise: double, floored at [`LAN_BACKOFF_BASE`] and capped
///   at [`LAN_BACKOFF_MAX`]. The floor keeps a zero (or otherwise
///   sub-base) wait from doubling to itself forever and spinning
///   the daemon in a no-sleep reconnect loop; the doubling is
///   saturating so an enormous wait caps instead of panicking on
///   `Duration` multiplication overflow and killing the daemon.
pub(crate) fn reconnect_delay(
    current: Duration,
    had_config: bool,
    session_lasted: Duration,
) -> Duration {
    if !had_config || session_lasted >= LAN_SESSION_HEALTHY {
        return LAN_BACKOFF_BASE;
    }
    let doubled = current.checked_mul(2).unwrap_or(LAN_BACKOFF_MAX);
    doubled.clamp(LAN_BACKOFF_BASE, LAN_BACKOFF_MAX)
}

#[cfg(test)]
#[path = "lan_backoff_tests.rs"]
mod tests;
