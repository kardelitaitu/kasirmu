//! Tests for the LAN client's reconnect ladder (`lan_backoff.rs`).
//!
//! Both of LAN-RECONNECT-BACKOFF-01's defects were invisible from the daemon
//! loop: a counter that only ever grew, fed by a branch ("nothing configured")
//! that is not a failure at all.

use super::*;

/// One failed attempt doubles the wait — the original behaviour, kept.
#[test]
fn a_failed_attempt_doubles_the_wait() {
    assert_eq!(
        reconnect_delay(LAN_BACKOFF_BASE, true, Duration::ZERO),
        Duration::from_secs(10)
    );
}

/// …and the doubling stops at the cap instead of growing without bound.
#[test]
fn a_failed_attempt_caps_at_the_maximum() {
    assert_eq!(
        reconnect_delay(LAN_BACKOFF_MAX, true, Duration::ZERO),
        LAN_BACKOFF_MAX
    );
}

/// A session that lasted long enough to be called healthy resets the ladder, so
/// a run of desktop restarts cannot leave a tablet reconnecting on a 30-second
/// cadence for the rest of the process's life.
#[test]
fn a_healthy_session_resets_the_ladder() {
    assert_eq!(
        reconnect_delay(
            LAN_BACKOFF_MAX,
            true,
            LAN_SESSION_HEALTHY + Duration::from_secs(15)
        ),
        LAN_BACKOFF_BASE
    );
}

/// A short session does not reset it — otherwise a peer that accepts and
/// immediately drops would be hammered at the base cadence forever.
#[test]
fn a_short_session_keeps_climbing() {
    assert_eq!(
        reconnect_delay(
            Duration::from_secs(10),
            true,
            LAN_SESSION_HEALTHY - Duration::from_secs(1)
        ),
        Duration::from_secs(20)
    );
}

/// No configured peer is not a failure: the daemon must keep polling at a
/// steady short cadence, or a server configured after boot goes unnoticed for
/// as long as the ladder has climbed.
#[test]
fn no_configured_peer_stays_at_the_base_wait() {
    assert_eq!(
        reconnect_delay(LAN_BACKOFF_MAX, false, Duration::from_secs(600)),
        LAN_BACKOFF_BASE
    );
}

/// The documented ladder, walked end to end: 5s, 10s, 20s, 30s, 30s.
#[test]
fn the_ladder_walks_five_ten_twenty_thirty() {
    let mut delay = LAN_BACKOFF_BASE;
    let mut seen = vec![delay];
    for _ in 0..4 {
        delay = reconnect_delay(delay, true, Duration::ZERO);
        seen.push(delay);
    }
    assert_eq!(
        seen,
        vec![
            Duration::from_secs(5),
            Duration::from_secs(10),
            Duration::from_secs(20),
            Duration::from_secs(30),
            Duration::from_secs(30),
        ]
    );
}
