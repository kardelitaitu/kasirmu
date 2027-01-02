//! Tests for the LAN client's dial decision (`lan_dial.rs`).
//!
//! The decision these pin is fail-closed: a key that exists but cannot be
//! read must refuse the pass, never fall back to the cleartext dial an
//! absent key legitimately gets — and the refusal must stay loud exactly
//! once per unreadable streak, including when the server is configured
//! after the key already went unreadable.

use super::*;

fn decide(
    server_addr: Option<&str>,
    psk: LanPskState,
    unreadable_psk_logged: bool,
) -> LanDialDecision {
    decide_lan_dial(
        server_addr.map(str::to_string),
        psk,
        Some("tablet-1".to_string()),
        || Some("ab".repeat(32)),
        unreadable_psk_logged,
    )
}

/// A readable key dials with the key verbatim — surrounding space is
/// significant and must match the server's bytes — and carries the tablet's
/// identity and snapshot requests the daemon has always sent.
#[test]
fn a_set_key_dials_verbatim_with_identity_and_snapshots() {
    let decision = decide(
        Some("192.168.1.50:9180"),
        LanPskState::Set(" key with spaces ".to_string()),
        true,
    );
    let config = decision.config.expect("a set key dials");
    assert_eq!(config.server_addr, "192.168.1.50:9180");
    assert_eq!(config.psk.as_deref(), Some(" key with spaces "));
    assert_eq!(config.device_id.as_deref(), Some("tablet-1"));
    assert_eq!(
        config.noise_static_secret_hex.as_deref(),
        Some("ab".repeat(32).as_str())
    );
    assert!(config.station_ids.is_empty());
    assert!(config.want_queue);
    assert!(config.want_tables);
    assert!(!decision.log_unreadable_psk);
    // A readable key ends the streak: the next unreadable key logs again.
    assert!(!decision.unreadable_psk_logged);
}

/// An absent key is a legitimately unauthenticated store LAN: it dials with
/// no key rather than refusing, which is exactly what separates `Unset`
/// from `Unreadable`.
#[test]
fn an_unset_key_dials_unauthenticated() {
    let decision = decide(Some("192.168.1.50:9180"), LanPskState::Unset, false);
    let config = decision.config.expect("an unset key still dials");
    assert_eq!(config.psk, None);
    assert!(!decision.log_unreadable_psk);
    assert!(!decision.unreadable_psk_logged);
}

/// The fail-closed core: a key that exists but cannot be read refuses the
/// pass instead of downgrading to the cleartext dial above, and the first
/// refused pass of the streak is loud.
#[test]
fn an_unreadable_key_refuses_the_pass_and_logs_once() {
    let decision = decide(Some("192.168.1.50:9180"), LanPskState::Unreadable, false);
    assert!(decision.config.is_none(), "never dial cleartext off a key");
    assert!(decision.log_unreadable_psk);
    assert!(decision.unreadable_psk_logged);
}

/// Later passes of the same streak keep refusing but stay quiet: the daemon
/// retries on the base cadence, and an error line per pass for the life of
/// the process is how a real alert gets muted.
#[test]
fn an_unreadable_streak_keeps_refusing_quietly() {
    let decision = decide(Some("192.168.1.50:9180"), LanPskState::Unreadable, true);
    assert!(decision.config.is_none());
    assert!(!decision.log_unreadable_psk);
    assert!(decision.unreadable_psk_logged);
}

/// No configured server is not a refusal, whatever the key state — and it
/// must not spend the log-once flag. Judging the key first logged (and
/// muted) the refusal on a pass with no peer, so configuring a server later
/// in the same unreadable streak was refused silently.
#[test]
fn no_server_with_an_unreadable_key_spends_no_log() {
    let decision = decide(None, LanPskState::Unreadable, false);
    assert!(decision.config.is_none());
    assert!(!decision.log_unreadable_psk);
    assert!(
        !decision.unreadable_psk_logged,
        "the first real refusal must still be loud"
    );

    // The streak the flag was saved for: server appears, key still bad.
    let next = decide(
        Some("192.168.1.50:9180"),
        LanPskState::Unreadable,
        decision.unreadable_psk_logged,
    );
    assert!(next.config.is_none());
    assert!(next.log_unreadable_psk);
}

/// Removing the server mid-streak does not re-arm the log: it is the same
/// unreadable key, already reported, and re-adding the server is not a new
/// incident.
#[test]
fn no_server_mid_streak_keeps_the_flag() {
    let decision = decide(None, LanPskState::Unreadable, true);
    assert!(decision.config.is_none());
    assert!(!decision.log_unreadable_psk);
    assert!(decision.unreadable_psk_logged);
}

/// No server with a readable (or absent) key ends the streak, so a key that
/// goes unreadable afterwards is a new incident and logs again.
#[test]
fn no_server_with_a_readable_key_ends_the_streak() {
    for psk in [LanPskState::Unset, LanPskState::Set("k".to_string())] {
        let decision = decide(None, psk, true);
        assert!(decision.config.is_none());
        assert!(!decision.log_unreadable_psk);
        assert!(!decision.unreadable_psk_logged);
    }
}

/// A failed `lan_client.server_addr` read is not "no server
/// configured": both sit the pass out, but only the error logs --
/// once per streak, since the daemon retries on the base cadence
/// and a broken settings table must not mute itself by repetition.
#[test]
fn an_unreadable_server_addr_logs_once_per_streak() {
    let read: Result<Option<String>, String> = Err("settings table unreadable".to_string());
    let first = server_addr_from_read(read, false, false);
    assert_eq!(first.server_addr, None, "never dial off an unreadable read");
    assert!(first.log_unreadable);
    assert!(first.unreadable_logged);

    let read: Result<Option<String>, String> = Err("settings table unreadable".to_string());
    let again = server_addr_from_read(read, first.unreadable_logged, first.malformed_logged);
    assert_eq!(again.server_addr, None);
    assert!(!again.log_unreadable, "same streak stays quiet");
    assert!(again.unreadable_logged);
}

/// Genuinely unconfigured (absent or blank) stays silent, a padded
/// address trims before dialling, and any successful read ends the
/// unreadable streak so the next failure logs again.
#[test]
fn a_read_server_addr_is_silent_and_ends_the_streak() {
    let absent: Result<Option<String>, String> = Ok(None);
    let read = server_addr_from_read(absent, true, true);
    assert_eq!(read.server_addr, None);
    assert!(!read.log_unreadable);
    assert!(!read.unreadable_logged, "a successful read ends the streak");

    let blank: Result<Option<String>, String> = Ok(Some("  ".to_string()));
    assert_eq!(server_addr_from_read(blank, false, false).server_addr, None);

    let padded: Result<Option<String>, String> = Ok(Some(" 192.168.1.50:9180 ".to_string()));
    let read = server_addr_from_read(padded, true, true);
    assert_eq!(read.server_addr.as_deref(), Some("192.168.1.50:9180"));
    assert!(!read.log_unreadable);
    assert!(!read.unreadable_logged);
}

/// The Noise identity loader runs only on a pass that dials. Loading
/// is not a pure read — an absent row generates, seals and persists a
/// fresh static secret, and a corrupt row error-logs — so the daemon
/// pre-loading it every pass minted a sealed identity on unpaired
/// tablets and, with a corrupt sealed row, error-logged every
/// 5-second pass for the life of the process.
#[test]
fn the_noise_identity_loads_only_on_a_dialling_pass() {
    use std::cell::Cell;
    let loads = Cell::new(0);
    let loader = || {
        loads.set(loads.get() + 1);
        Some("ab".repeat(32))
    };

    // No server configured: nothing is presented, nothing loads.
    let decision = decide_lan_dial(None, LanPskState::Unset, None, loader, false);
    assert!(decision.config.is_none());
    assert_eq!(loads.get(), 0, "an unpaired pass must not load identity");

    // Unreadable key: the pass is refused, so it presents nothing
    // and must not load (or mint, or error-log) either.
    let decision = decide_lan_dial(
        Some("192.168.1.50:9180".to_string()),
        LanPskState::Unreadable,
        None,
        loader,
        false,
    );
    assert!(decision.config.is_none());
    assert_eq!(loads.get(), 0, "a refused pass must not load identity");

    // A dialling pass loads exactly once and carries the identity.
    let decision = decide_lan_dial(
        Some("192.168.1.50:9180".to_string()),
        LanPskState::Unset,
        None,
        loader,
        false,
    );
    let config = decision.config.expect("an unset key dials");
    assert_eq!(loads.get(), 1, "a dialling pass loads identity once");
    assert_eq!(
        config.noise_static_secret_hex.as_deref(),
        Some("ab".repeat(32).as_str())
    );
}

/// A stored address that can never dial is not a configuration: the
/// client retries it forever at debug level, the pass counts as
/// configured (identity minted, uplink handle installed), and LAN
/// sync is silently dead. Missing/zero/overflow port, a URL pasted
/// where a host:port belongs, interior whitespace, and bracket
/// misuse, and a hostname with an empty DNS label (leading or
/// doubled dots) must sit the pass out like an unreadable read.
/// A single trailing dot is a legitimate fully-qualified name and
/// keeps dialling (pinned in the dialable list below).
#[test]
fn a_malformed_server_addr_sits_the_pass_out() {
    for malformed in [
        "192.168.1.50",
        "192.168.1.50:",
        ":9180",
        "192.168.1.50:0",
        "192.168.1.50:65536",
        "192.168.1.50:99999999999999999999",
        "http://192.168.1.50:9180",
        "192.168.1.50:9180/path",
        "192.168.1.50 :9180",
        "192.168.1.50: 9180",
        "user@desktop.local:9180",
        "[::1]",
        "[::1]9180",
        "[::1",
        "[not-an-ip]:9180",
        "::1",
        ".desktop.local:9180",
        "desktop..local:9180",
        "desktop.local..:9180",
        "...:9180",
        // All-numeric hosts that are not a canonical IPv4 quad: an
        // octet-overflow typo can never dial, and the shorthand /
        // single-integer / leading-zero forms are parsed by
        // getaddrinfo inet_aton-style, dialling a different host
        // than the stored digits name (010.0.0.1 is 10.0.0.1 to one
        // resolver and 8.0.0.1 to another).
        "192.168.1.999:9180",
        "999.1.1.1:9180",
        "192.168.1:9180",
        "192.168.257:9180",
        "3232235777:9180",
        "010.0.0.1:9180",
        "192.168.01.1:9180",
        "1.2.3.4.5:9180",
        "192.168.1.50.:9180",
        // Canonical quads / bracketed IPv6 that name no single host:
        // unspecified and the 0.0.0.0/8 source-only range (a connect
        // to either lands on this tablet, not the desktop), the
        // limited broadcast, and multicast -- none can ever be the
        // LAN peer, yet each counted as configured and was dialled
        // forever. The IPv4-mapped spellings name the same
        // non-hosts through the bracketed door.
        "0.0.0.0:9180",
        "0.1.2.3:9180",
        "255.255.255.255:9180",
        "224.0.0.1:9180",
        "239.255.255.250:9180",
        "[::]:9180",
        "[ff02::1]:9180",
        "[::ffff:0.0.0.0]:9180",
        "[::ffff:255.255.255.255]:9180",
        "[::ffff:224.0.0.1]:9180",
        // The reserved 240.0.0.0/4 block (limited broadcast above is
        // its top address): IANA-reserved, never assigned to a host,
        // so no desktop can ever hold one -- a stored reserved host
        // counted as configured and was dialled forever, identity
        // minted, exactly like the non-hosts above. The mapped
        // spelling names the same non-host through the bracket door.
        "240.0.0.1:9180",
        "250.1.2.3:9180",
        "255.255.255.254:9180",
        "[::ffff:240.0.0.1]:9180",
        // IPv6 link-local fe80::/10 names a peer only together with
        // a zone/scope id naming the interface -- the same address
        // can exist on every link. The stored host:port grammar has
        // no scope slot and the dial path connects the string as-is
        // (scope 0), so a bare link-local host can never route to
        // the desktop, yet it counted as configured and was dialled
        // forever. Unlike APIPA IPv4, which needs no scope and
        // stays dialable below, there is no spelling of this peer
        // the tablet could actually reach: zone-bearing forms are
        // refused too, since nothing in discovery or pairing ever
        // produces one and the dial path could not honour it.
        "[fe80::1]:9180",
        "[febf::1]:9180",
        "[fe80::1%en0]:9180",
        "[fe80::1%25en0]:9180",
        // Special IPv6 ranges that can never name the desktop:
        // 2001:db8::/32 is reserved for documentation (RFC 3849) and
        // is never assigned to a host or routed; 100::/64 is the
        // discard-only prefix (RFC 6666), where traffic is silently
        // dropped by design; fec0::/10 is deprecated site-local
        // (RFC 3879), withdrawn from assignment. A stored host in
        // any of them counted as configured and was dialled forever.
        "[2001:db8::1]:9180",
        "[2001:db8:ffff::1]:9180",
        "[100::1]:9180",
        "[100::dead:beef]:9180",
        "[fec0::1]:9180",
        "[feff::1]:9180",
        // The IPv4 documentation ranges (RFC 5737): TEST-NET-1
        // 192.0.2.0/24, TEST-NET-2 198.51.100.0/24, TEST-NET-3
        // 203.0.113.0/24 -- reserved for examples, never assigned
        // to a host or routed, exactly like the IPv6 documentation
        // prefix refused above. A stored host there (a pasted
        // example address) counted as configured and was dialled
        // forever. The mapped spelling names the same non-host
        // through the bracketed door.
        "192.0.2.1:9180",
        "192.0.2.254:9180",
        "198.51.100.1:9180",
        "203.0.113.1:9180",
        "[::ffff:192.0.2.1]:9180",
        "[::ffff:203.0.113.1]:9180",
        // Benchmarking ranges: 198.18.0.0/15 (RFC 2544) and
        // 2001:2::/48 (RFC 5180) are reserved for isolated
        // performance-testing labs, never assigned to a production
        // host -- no desktop legitimately holds one on a store LAN,
        // so a stored host there is a pairing that can never
        // answer, exactly like the documentation ranges above.
        // The mapped spelling names the same non-host.
        "198.18.0.1:9180",
        "198.19.255.254:9180",
        "[::ffff:198.18.0.1]:9180",
        "[2001:2::1]:9180",
        "[2001:2:0:ffff::1]:9180",
        // ORCHIDv2 2001:20::/28 (RFC 7343): cryptographic host
        // identifiers for overlay naming, explicitly not routed
        // and never assigned as interface addresses -- there is
        // no host at the other end of a dial to one.
        "[2001:20::1]:9180",
        "[2001:2f:ffff::1]:9180",
        // NAT64 translation prefixes: the well-known 64:ff9b::/96
        // (RFC 6052) and local-use 64:ff9b:1::/48 (RFC 8215) embed
        // an IPv4 address for a translator to reach; the desktop
        // never holds the synthetic address itself, and nothing in
        // discovery or pairing produces one -- the real peer is the
        // embedded IPv4 host, stored directly. Dialling the
        // synthetic form reaches at best a translator the store
        // LAN may not even run, and embeds the never-a-peer forms
        // above (documentation here) behind a routable-looking
        // prefix.
        "[64:ff9b::c0a8:132]:9180",
        "[64:ff9b::c000:201]:9180",
        "[64:ff9b:1::c0a8:132]:9180",
    ] {
        let read: Result<Option<String>, String> = Ok(Some(malformed.to_string()));
        assert_eq!(
            server_addr_from_read(read, false, false).server_addr,
            None,
            "{malformed:?} can never dial and must not count as configured"
        );
    }
}

/// The forms an operator can legitimately store keep dialling:
/// IPv4, hostname, and bracketed IPv6, each with a real port.
#[test]
fn a_dialable_server_addr_is_kept_verbatim() {
    for dialable in [
        "192.168.1.50:9180",
        "desktop.local:9180",
        "localhost:9180",
        "desktop.local.:9180",
        "[::1]:9180",
        "[fd00::5]:9180",
        // The rest of ULA fc00::/7 stays dialable too -- it is the
        // private-LAN range a desktop may legitimately hold -- as
        // do the global addresses just outside the documentation
        // and discard-only prefixes refused above: the refusal is
        // exactly those prefixes, not their neighbourhoods.
        "[fc00::5]:9180",
        "[fdff::5]:9180",
        "[2001:db9::1]:9180",
        "[100:0:0:1::1]:9180",
        // Global unicast needs no scope either: only link-local
        // is refused above, not IPv6 as a family.
        "[2606:4700:4700::1111]:9180",
        // Boundaries of the never-a-peer refusal stay dialable:
        // loopback (a same-device server), the unicast address
        // just below multicast, an IPv4-mapped unicast quad, and
        // a .255 host -- directed broadcast cannot be told from a
        // host without the subnet, so it is not refused.
        "127.0.0.1:9180",
        "223.255.255.255:9180",
        "[::ffff:192.168.1.50]:9180",
        "192.168.1.255:9180",
        // Link-local and CGNAT stay dialable, deliberately: a
        // desktop whose DHCP failed self-assigns an APIPA
        // 169.254.0.0/16 address and is a real peer on the same
        // link -- refusing it would kill LAN sync in exactly the
        // degraded-network case an offline-first POS must survive
        // -- and 100.64.0.0/10 is where overlay networks (Tailscale)
        // address real peers. Neither is a never-a-peer range.
        "169.254.10.20:9180",
        "100.64.1.50:9180",
        // The addresses just outside each documentation /24 stay
        // dialable: the refusal is exactly TEST-NET-1/2/3, not
        // their neighbourhoods.
        "192.0.1.1:9180",
        "192.0.3.1:9180",
        "198.51.99.1:9180",
        "198.51.101.1:9180",
        "203.0.112.1:9180",
        "203.0.114.1:9180",
        // Teredo 2001:0000::/32 and 6to4 2002::/16 stay dialable,
        // deliberately: unlike the documentation ranges they are
        // assigned, routable tunnel prefixes, and global IPv6
        // already dials above -- refusing the tunnel spellings
        // of a reachable peer while allowing its global spelling
        // would not be a never-a-peer rule.
        "[2001::1]:9180",
        "[2002:c0a8:132::1]:9180",
        // Exact-boundary neighbours of the benchmarking, ORCHIDv2
        // and NAT64 refusals above stay dialable: each refusal is
        // exactly its reserved prefix, not its neighbourhood.
        "198.17.255.255:9180",
        "198.20.0.1:9180",
        "[2001:1:ffff::1]:9180",
        "[2001:2:1::1]:9180",
        "[2001:1f::1]:9180",
        "[2001:30::1]:9180",
        "[64:ff9c::c0a8:132]:9180",
        "[64:ff9b:2::c0a8:132]:9180",
        "[64:ff9b:0:0:0:1:c0a8:132]:9180",
    ] {
        let read: Result<Option<String>, String> = Ok(Some(dialable.to_string()));
        assert_eq!(
            server_addr_from_read(read, false, false)
                .server_addr
                .as_deref(),
            Some(dialable),
            "{dialable:?} is a dialable host:port"
        );
    }
}

/// A malformed address is loud once per streak, on its own flag:
/// an unreadable read neither spends nor is muted by the malformed
/// log, and a dialable (or cleared) address ends the streak so the
/// next malformed value logs again.
#[test]
fn a_malformed_server_addr_logs_once_per_streak() {
    let malformed: Result<Option<String>, String> = Ok(Some("192.168.1.50".to_string()));
    let first = server_addr_from_read(malformed, false, false);
    assert_eq!(first.server_addr, None);
    assert!(first.log_malformed);
    assert!(first.malformed_logged);
    assert!(!first.log_unreadable);

    let malformed: Result<Option<String>, String> = Ok(Some("192.168.1.50".to_string()));
    let again = server_addr_from_read(malformed, first.unreadable_logged, first.malformed_logged);
    assert!(!again.log_malformed, "same streak stays quiet");
    assert!(again.malformed_logged);

    // An unreadable read during the malformed streak is its own
    // incident: it logs, and the malformed flag survives it.
    let unreadable: Result<Option<String>, String> = Err("settings table unreadable".to_string());
    let during = server_addr_from_read(unreadable, again.unreadable_logged, again.malformed_logged);
    assert!(during.log_unreadable);
    assert!(!during.log_malformed);
    assert!(during.malformed_logged);

    // A dialable address ends both streaks.
    let fixed: Result<Option<String>, String> = Ok(Some("192.168.1.50:9180".to_string()));
    let fixed = server_addr_from_read(fixed, during.unreadable_logged, during.malformed_logged);
    assert_eq!(fixed.server_addr.as_deref(), Some("192.168.1.50:9180"));
    assert!(!fixed.malformed_logged);
    assert!(!fixed.unreadable_logged);
}
