//! Webhook destination address classification (ADR-89 D5).
//!
//! The one SSRF address classifier, extracted from the cloud surface
//! (`apps/cloud-server/src/outbound_webhooks.rs`) so the desktop local
//! API's outbound webhooks and the cloud sender judge addresses by the
//! same table — two classifiers that drift are one classifier too many.
//! What the extraction adds is the split of the non-public space into
//! the two classes ADR-89 D5 needs:
//!
//! - [`IpClass::PrivateOrLoopback`] — RFC 1918, ULA and loopback. A
//!   destination may resolve here only when the endpoint was explicitly
//!   created in the private class.
//! - [`IpClass::AlwaysBlocked`] — link-local (including the cloud
//!   metadata address), multicast, CGNAT shared space, documentation
//!   and benchmark ranges, reserved space, the unspecified address,
//!   `0.0.0.0/8`, and every IPv6 address outside the `2000::/3`
//!   global-unicast allocation (discard-only, dummy, SRv6 SID and
//!   deprecated site-local space included). No destination class
//!   admits these. Globally reachable anycast blocks (AS112, AMT)
//!   stay Public: they are routed public destinations, not private
//!   space in disguise.
//!
//! Classification is on the parsed [`IpAddr`], never on a host string:
//! callers parse first (the URL parser normalises numeric forms such as
//! `http://2130706433/` to `127.0.0.1`), and a prefix test on text is
//! spoofable. IPv4-mapped IPv6 (`::ffff:a.b.c.d`) is judged as the
//! embedded IPv4, and the 6to4 / NAT64 transition prefixes are judged
//! by the IPv4 target they embed. Local-use NAT64 (`64:ff9b:1::/48`,
//! RFC 8215), the deprecated IPv4-compatible `::/96` range and Teredo
//! (`2001:0000::/32`) are blocked whole, exactly as the cloud
//! classifier blocks them: their embedding is translator-defined or
//! obfuscated, so no address in them can be vetted by its tail.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Reachability class of one webhook destination address (ADR-89 D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IpClass {
    /// Global unicast space: reachable by every destination class.
    Public,
    /// RFC 1918 / ULA private space and loopback: reachable only by an
    /// endpoint explicitly created in the private destination class.
    PrivateOrLoopback,
    /// Space no destination class may reach, with no opt-in that admits
    /// it: link-local, multicast, CGNAT, documentation, benchmark,
    /// reserved, unspecified and transition space that cannot be vetted.
    AlwaysBlocked,
}

/// Classify one parsed address for webhook destination policy.
///
/// IPv4-mapped IPv6 and the 6to4 / NAT64 transition prefixes are judged
/// by the IPv4 address they embed, so a private or metadata target
/// cannot hide behind a public-looking IPv6 spelling.
#[must_use]
pub fn classify_ip(ip: IpAddr) -> IpClass {
    match ip {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => classify_v4(v4),
            None => classify_v6(v6),
        },
    }
}

/// True when `ip` is global unicast.
#[must_use]
pub fn is_public_unicast(ip: IpAddr) -> bool {
    classify_ip(ip) == IpClass::Public
}

/// Private-or-loopback IPv4 ranges as `(network, prefix length)`:
/// RFC 1918 and loopback.
const PRIVATE_V4_RANGES: &[(u32, u8)] = &[
    (0x0a00_0000, 8),  // 10.0.0.0/8
    (0x7f00_0000, 8),  // 127.0.0.0/8 loopback
    (0xac10_0000, 12), // 172.16.0.0/12
    (0xc0a8_0000, 16), // 192.168.0.0/16
];

/// Always-blocked IPv4 ranges as `(network, prefix length)`: this-host,
/// CGNAT, link-local, documentation, benchmark, multicast and reserved
/// space. The last entry is 224.0.0.0/3, covering both the 224.0.0.0/4
/// multicast block and 240.0.0.0/4 reserved (incl. broadcast).
const ALWAYS_BLOCKED_V4_RANGES: &[(u32, u8)] = &[
    (0x0000_0000, 8),  // 0.0.0.0/8 "this network"
    (0x6440_0000, 10), // 100.64.0.0/10 CGNAT
    (0xa9fe_0000, 16), // 169.254.0.0/16 link-local (cloud metadata)
    (0xc000_0000, 24), // 192.0.0.0/24 IETF protocol assignments
    (0xc000_0200, 24), // 192.0.2.0/24 TEST-NET-1
    (0xc058_6302, 32), // 192.88.99.2/32 6a44 relay anycast
    (0xc612_0000, 15), // 198.18.0.0/15 benchmark
    (0xc633_6400, 24), // 198.51.100.0/24 TEST-NET-2
    (0xcb00_7100, 24), // 203.0.113.0/24 TEST-NET-3
    (0xe000_0000, 3),  // 224.0.0.0/3 multicast + reserved
];

fn in_ranges(ip: Ipv4Addr, ranges: &[(u32, u8)]) -> bool {
    let addr = u32::from(ip);
    ranges.iter().any(|&(network, prefix)| {
        let mask = u32::MAX << (32 - u32::from(prefix));
        addr & mask == network
    })
}

fn classify_v4(ip: Ipv4Addr) -> IpClass {
    if in_ranges(ip, PRIVATE_V4_RANGES) {
        IpClass::PrivateOrLoopback
    } else if in_ranges(ip, ALWAYS_BLOCKED_V4_RANGES) {
        IpClass::AlwaysBlocked
    } else {
        IpClass::Public
    }
}

fn classify_v6(ip: Ipv6Addr) -> IpClass {
    if ip.is_loopback() {
        return IpClass::PrivateOrLoopback;
    }
    if ip.is_unspecified() {
        return IpClass::AlwaysBlocked;
    }
    let s = ip.segments();
    if (s[0] & 0xfe00) == 0xfc00 {
        // fc00::/7 unique local.
        return IpClass::PrivateOrLoopback;
    }
    if v6_always_blocked_prefix(&s) {
        return IpClass::AlwaysBlocked;
    }
    if let Some(v4) = v6_embedded_v4(&s) {
        return classify_v4(v4);
    }
    if (s[0] & 0xe000) != 0x2000 {
        // Outside 2000::/3 there is no global-unicast destination:
        // discard-only 100::/64, dummy 100:0:0:1::/64, SRv6 SIDs
        // 5f00::/16, deprecated site-local fec0::/10 and the rest of
        // the unallocated/reserved space are never webhook targets.
        // The NAT64 embedding above is judged before this check, so a
        // public embedded target stays reachable.
        return IpClass::AlwaysBlocked;
    }
    IpClass::Public
}

/// Always-blocked IPv6 ranges as `(network, prefix length)`, mirroring
/// [`ALWAYS_BLOCKED_V4_RANGES`]: link-local, multicast, documentation,
/// benchmarking, local-use NAT64, IPv4-compatible and Teredo.
const ALWAYS_BLOCKED_V6_RANGES: &[(u128, u8)] = &[
    (0xfe80_u128 << 112, 10),          // fe80::/10 link-local
    (0xff00_u128 << 112, 8),           // ff00::/8 multicast
    (0x2001_0db8_u128 << 96, 32),      // 2001:db8::/32 documentation
    (0x3fff_u128 << 112, 20),          // 3fff::/20 documentation (RFC 9637)
    (0x2001_0002_0000_u128 << 80, 48), // 2001:2::/48 benchmarking
    // 64:ff9b:1::/48 local-use NAT64 (RFC 8215): embedding format
    // depends on the translator, so no address in it can be vetted.
    (0x0064_ff9b_0001_u128 << 80, 48),
    // ::/96 deprecated IPv4-compatible range, blocked whole exactly
    // as the cloud classifier blocks it. ::1 (loopback) and ::
    // (unspecified) are classified before this check.
    (0, 96),
    // Teredo 2001:0000::/32 tunnelling prefix: the embedded IPv4 is
    // XOR-obfuscated, so it cannot be judged by its tail.
    (0x2001_u128 << 112, 32),
];

/// True when `s` falls in a prefix that is never a webhook
/// destination in any class (see [`ALWAYS_BLOCKED_V6_RANGES`]).
fn v6_always_blocked_prefix(s: &[u16; 8]) -> bool {
    let addr = u128::from(Ipv6Addr::from(*s));
    ALWAYS_BLOCKED_V6_RANGES.iter().any(|&(network, prefix)| {
        let mask = u128::MAX << (128 - u32::from(prefix));
        addr & mask == network
    })
}

/// Transition prefixes carrying an embedded IPv4 target: 6to4
/// (2002::/16, target in bits 16..48) and NAT64 (64:ff9b::/96, target
/// in the last 32 bits).
fn v6_embedded_v4(s: &[u16; 8]) -> Option<Ipv4Addr> {
    if s[0] == 0x2002 {
        // Big-endian segment bytes ARE the embedded octets, in order:
        // extracting them as bytes is exact, where a `u16 as u8` cast
        // would silently truncate the high octet away.
        let [first, second] = s[1].to_be_bytes();
        let [third, fourth] = s[2].to_be_bytes();
        return Some(Ipv4Addr::new(first, second, third, fourth));
    }
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
        let [first, second] = s[6].to_be_bytes();
        let [third, fourth] = s[7].to_be_bytes();
        return Some(Ipv4Addr::new(first, second, third, fourth));
    }
    None
}

#[cfg(test)]
#[path = "webhook_destination_tests.rs"]
mod tests;
