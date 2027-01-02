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

use foundation::identity::trimmed_identity;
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
///
/// The Noise identity arrives as a loader, not a value, and is invoked
/// only on a pass that actually dials. Loading it is not a pure read: an
/// absent row generates, seals and persists a fresh static secret, and a
/// corrupt row error-logs. The daemon used to load it before this
/// decision on every pass, so an unpaired tablet minted a sealed
/// identity it never presented — and one with a corrupt sealed row
/// error-logged on every 5-second pass for the life of the process,
/// the exact alert-muting spam the log-once flags above exist to
/// prevent. A refused (unreadable-key) pass likewise presents nothing,
/// so it must not load either.
pub(crate) fn decide_lan_dial(
    server_addr: Option<String>,
    psk: LanPskState,
    device_id: Option<String>,
    load_noise_identity: impl FnOnce() -> Option<String>,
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
                noise_static_secret_hex: load_noise_identity(),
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

/// What reading `lan_client.server_addr` decided, and how the
/// log-once state moves.
pub(crate) struct ServerAddrRead {
    /// The trimmed address to dial, or `None` to sit this pass out:
    /// genuinely unconfigured, blank, unreadable, or malformed.
    pub(crate) server_addr: Option<String>,
    /// Log the unreadable read on this pass. True only on the first
    /// failed read of a streak.
    pub(crate) log_unreadable: bool,
    /// The unreadable log-once flag to carry into the next pass.
    pub(crate) unreadable_logged: bool,
    /// Log the malformed stored address on this pass. True only on
    /// the first malformed read of a streak.
    pub(crate) log_malformed: bool,
    /// The malformed log-once flag to carry into the next pass.
    pub(crate) malformed_logged: bool,
}

/// Classify one `lan_client.server_addr` read.
///
/// Flattening the read with `.ok().flatten()` made a database error
/// indistinguishable from "no server configured": the pass sat out
/// (and a live session ended on recheck) with nothing logged, so a
/// broken settings table looked exactly like a cleared pairing.
/// Both still sit the pass out -- dialling or staying connected on
/// a configuration that cannot be read is not fail-open's opposite
/// worth having -- but the error is now loud once per streak, and
/// a successful read (configured or not) ends the streak.
///
/// A read that succeeds can still name no dialable peer: a missing
/// or zero port, a URL pasted where a `host:port` belongs, interior
/// whitespace, bracket misuse. That value used to count as
/// configured, so the client retried it forever at debug level,
/// the Noise identity was minted for a peer that can never answer,
/// and the uplink handle pointed at the dead client -- LAN sync
/// silently dead behind a pairing that looked set. A malformed
/// address sits the pass out (and ends a live session on recheck)
/// and is loud once per streak, on its own flag: it is a different
/// incident from an unreadable settings table, and neither may
/// spend the other's one log line.
pub(crate) fn server_addr_from_read<E>(
    read: Result<Option<String>, E>,
    unreadable_logged: bool,
    malformed_logged: bool,
) -> ServerAddrRead {
    match read {
        Ok(value) => match trimmed_identity(value) {
            Some(addr) if !dialable_server_addr(&addr) => ServerAddrRead {
                server_addr: None,
                log_unreadable: false,
                unreadable_logged: false,
                log_malformed: !malformed_logged,
                malformed_logged: true,
            },
            server_addr => ServerAddrRead {
                server_addr,
                log_unreadable: false,
                unreadable_logged: false,
                log_malformed: false,
                malformed_logged: false,
            },
        },
        Err(_) => ServerAddrRead {
            server_addr: None,
            log_unreadable: !unreadable_logged,
            unreadable_logged: true,
            log_malformed: false,
            malformed_logged,
        },
    }
}

/// Whether a trimmed stored address can ever dial: a `host:port`
/// (IPv4, hostname, or bracketed IPv6) with a real port and nothing
/// else. Only never-dialable grammar is refused -- a hostname that
/// merely does not resolve today may resolve tomorrow, so it
/// dials; a value with no port, a zero/overflow port, a scheme or
/// path, userinfo, interior whitespace/control, a hostname with an
/// empty DNS label (a leading or doubled dot -- no resolver answers
/// a name with a zero-length label; a single trailing dot is a
/// legitimate fully-qualified name and dials), an all-numeric host
/// that is not a canonical IPv4 quad, or unbracketed IPv6 (which
/// `TcpStream::connect` splits at the last colon and resolves as a
/// hostname) can never connect, however long the client retries it.
/// The all-numeric rule covers two failures with one grammar: an
/// octet-overflow typo (`192.168.1.999`) names no host at all -- an
/// all-numeric top label is not a DNS name -- while the shorthand
/// (`192.168.1`, `192.168.257`), single-integer (`3232235777`) and
/// leading-zero (`010.0.0.1`) forms are read inet_aton-style by
/// `getaddrinfo`, dialling a different host than the stored digits
/// name (and not even the same different host on every resolver:
/// `010.0.0.1` is decimal to one, octal to another). On an unset-key
/// LAN that is cleartext KDS/table/CRDT traffic to an unintended
/// peer; on a keyed LAN it is a handshake that can never succeed
/// against the desktop the operator meant. A trailing dot does not
/// rescue a numeric host either: `192.168.1.50.` is neither the
/// quad nor a name any resolver answers. A canonical quad (or
/// bracketed IPv6) that names no single host is refused on the
/// same grounds: unspecified and the `0.0.0.0/8` source-only range
/// (a connect to either lands on this tablet, not the desktop --
/// cleartext to whatever local service answers, on an unset-key
/// LAN), the limited broadcast, multicast, and the reserved
/// `240.0.0.0/4` block -- IANA-reserved and never assigned to a
/// host, so no desktop can ever hold one -- and the IPv4
/// documentation ranges `192.0.2.0/24`, `198.51.100.0/24` and
/// `203.0.113.0/24` (RFC 5737, reserved for examples, never
/// assigned or routed -- a pasted example address is a pairing
/// that can never answer), including the IPv4-mapped spellings
/// of each. IPv6 link-local `fe80::/10`
/// is refused for a different reason: it names a peer only with
/// a zone/scope id naming the interface, the stored grammar has
/// no scope slot, and the dial path connects the string as-is,
/// so no spelling of it can route to the desktop (zone-bearing
/// forms fail the `Ipv6Addr` parse, and nothing in discovery or
/// pairing produces one). The special IPv6 ranges are refused
/// with the non-hosts above: documentation `2001:db8::/32`
/// (RFC 3849, never assigned or routed), discard-only
/// `100::/64` (RFC 6666, traffic dropped by design), and
/// deprecated site-local `fec0::/10` (RFC 3879, withdrawn from
/// assignment) -- no desktop can hold one, so a stored host
/// there is a pairing that can never answer. The benchmarking
/// ranges `198.18.0.0/15` (RFC 2544) and `2001:2::/48`
/// (RFC 5180) join them: reserved for isolated performance-test
/// labs, never assigned to a production host, so no desktop
/// legitimately holds one on a store LAN. So does ORCHIDv2
/// `2001:20::/28` (RFC 7343), cryptographic overlay identifiers
/// that are explicitly not routed and never interface
/// addresses -- a dial to one has no host at the other end.
/// The NAT64 translation prefixes, well-known `64:ff9b::/96`
/// (RFC 6052) and local-use `64:ff9b:1::/48` (RFC 8215), are
/// refused for the mirror-image reason: they embed an IPv4
/// address for a translator to reach, the desktop never holds
/// the synthetic address itself, and nothing in discovery or
/// pairing produces one -- the real peer is the embedded IPv4
/// host, stored directly, while the synthetic form dials at
/// best a translator the store LAN may not run and can embed
/// the never-a-peer forms above behind a routable-looking
/// prefix. Unique-local
/// `fc00::/7` and global IPv6 still dial: they are where a real
/// LAN peer legitimately lives, and so do the assigned, routable
/// tunnel prefixes Teredo `2001:0000::/32` and 6to4
/// `2002::/16` -- unlike the documentation ranges they can
/// route to a real host, so they are not never-a-peer ranges.
/// Loopback still dials (a
/// same-device server is a real peer), a `.255` host still
/// dials (directed broadcast cannot be told from a host without
/// the subnet), and so do link-local `169.254.0.0/16` (a desktop
/// whose DHCP failed self-assigns an APIPA address and is a real
/// peer on the same link) and CGNAT `100.64.0.0/10` (where
/// overlay networks address real peers): neither is a
/// never-a-peer range, and refusing APIPA would kill LAN sync in
/// exactly the degraded-network case this product must survive.
fn dialable_server_addr(addr: &str) -> bool {
    if addr.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some(rest) = addr.strip_prefix('[') {
        return dialable_bracketed_addr(rest);
    }
    match addr.split_once(':') {
        Some((host, port)) => dialable_host_port(host, port),
        None => false,
    }
}

// An IPv4 address that names no single host: the 0.0.0.0/8
// source-only range (0.0.0.0 itself included), the limited
// broadcast, multicast, the reserved 240.0.0.0/4 block
// (first octet >= 240; `Ipv4Addr::is_reserved` is unstable),
// a documentation range (TEST-NET-1/2/3), or the
// benchmarking range 198.18.0.0/15. Extracted from
// `dialable_server_addr` for RS-R1000 complexity.
fn never_a_peer_v4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 0
        || ip.is_broadcast()
        || ip.is_multicast()
        || octets[0] >= 240
        || ip.is_documentation()
        || (octets[0] == 198 && octets[1] & 0xfe == 18)
}

// The IPv6 spellings of the same rule, plus the special
// ranges refused above: documentation 2001:db8::/32,
// discard-only 100::/64, deprecated site-local fec0::/10,
// benchmarking 2001:2::/48, ORCHIDv2 2001:20::/28, and the
// NAT64 prefixes 64:ff9b::/96 and 64:ff9b:1::/48.
fn never_a_peer_v6(ip: std::net::Ipv6Addr) -> bool {
    let segments = ip.segments();
    ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unicast_link_local()
        || (segments[0] == 0x2001 && segments[1] == 0x0db8)
        || segments[..4] == [0x0100, 0, 0, 0]
        || segments[0] & 0xffc0 == 0xfec0
        || segments[..3] == [0x2001, 0x0002, 0]
        || (segments[0] == 0x2001 && segments[1] & 0xfff0 == 0x0020)
        || (segments[..2] == [0x0064, 0xff9b]
            && (segments[2] == 1 || segments[2..6] == [0, 0, 0, 0]))
        || ip.to_ipv4_mapped().is_some_and(never_a_peer_v4)
}

fn dialable_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|port| port != 0)
}

/// The bracketed IPv6 form `[host]:port` of [`dialable_server_addr`],
/// extracted for RS-R1000 complexity.
fn dialable_bracketed_addr(rest: &str) -> bool {
    match rest.split_once(']') {
        Some((host, suffix)) => {
            host.parse::<std::net::Ipv6Addr>()
                .is_ok_and(|ip| !never_a_peer_v6(ip))
                && suffix.strip_prefix(':').is_some_and(dialable_port)
        }
        None => false,
    }
}

/// The `host:port` form of [`dialable_server_addr`], extracted for
/// RS-R1000 complexity. One trailing dot is the FQDN root label;
/// every label before it must be non-empty. An all-numeric host
/// dials only as a canonical IPv4 quad: four decimal octets, no
/// leading zero unless the octet is zero itself, and no trailing
/// dot. Every other all-numeric form is refused.
fn dialable_host_port(host: &str, port: &str) -> bool {
    let labels = host.strip_suffix('.').unwrap_or(host);
    let labels: Vec<&str> = labels.split('.').collect();
    let numeric_host = labels
        .iter()
        .all(|label| label.bytes().all(|b| b.is_ascii_digit()));
    let canonical_quad = labels.len() == 4
        && !host.ends_with('.')
        && labels.iter().all(|octet| {
            (octet.len() == 1 || !octet.starts_with('0')) && octet.parse::<u8>().is_ok()
        });
    !labels.iter().any(|label| label.is_empty())
        && (!numeric_host
            || (canonical_quad
                && host
                    .parse::<std::net::Ipv4Addr>()
                    .is_ok_and(|ip| !never_a_peer_v4(ip))))
        && !host.contains(['/', '\\', '@', '#', '?', '[', ']'])
        && dialable_port(port)
}

#[cfg(test)]
#[path = "lan_dial_tests.rs"]
mod tests;
