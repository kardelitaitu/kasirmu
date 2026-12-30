use super::*;
use std::net::IpAddr;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

fn assert_class(addresses: &[&str], want: IpClass) {
    for s in addresses {
        assert_eq!(classify_ip(ip(s)), want, "{s} must classify as {want:?}");
        // Parity with the cloud classifier this module splits: an address
        // is public unicast exactly when it lands in the Public class.
        assert_eq!(
            is_public_unicast(ip(s)),
            want == IpClass::Public,
            "{s} public-unicast verdict must match its class"
        );
    }
}

#[test]
fn private_and_loopback_space_is_its_own_class() {
    // RFC 1918, ULA and loopback: reachable only by an endpoint that
    // explicitly opted into the private destination class (ADR-89 D5).
    assert_class(
        &[
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "127.0.0.1",
            "127.255.255.254",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            // IPv4-mapped IPv6 is judged as the embedded IPv4.
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:192.168.0.1",
            "::ffff:172.16.0.1",
        ],
        IpClass::PrivateOrLoopback,
    );
}

#[test]
fn always_blocked_space_never_becomes_reachable() {
    // Link-local (incl. cloud metadata), multicast, CGNAT, documentation,
    // benchmark, reserved, unspecified and this-network space: blocked in
    // both destination classes, with no opt-in that admits them.
    assert_class(
        &[
            "0.0.0.0",
            "0.1.2.3",
            "100.64.0.1",
            "100.127.255.254",
            "169.254.169.254",
            "169.254.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.19.255.254",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "fe80::1",
            "febf::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:169.254.169.254",
            "::ffff:100.64.0.1",
            "::ffff:0.0.0.0",
        ],
        IpClass::AlwaysBlocked,
    );
}

#[test]
fn public_unicast_and_range_boundaries_are_public() {
    // The cloud classifier's accepted corpus, boundaries included:
    // neighbours of every non-public range stay public.
    assert_class(
        &[
            "8.8.8.8",
            "1.1.1.1",
            "93.184.216.34",
            "11.0.0.1",
            // 172.15/16 and 172.32/16 sit on either side of 172.16.0.0/12.
            "172.15.0.1",
            "172.32.0.1",
            // 100.63/16 and 100.128/16 sit on either side of 100.64.0.0/10.
            "100.63.255.255",
            "100.128.0.1",
            // Neighbours of the /24 and /15 documentation/benchmark blocks
            // and of the 224.0.0.0/3 multicast+reserved block stay public.
            "192.0.1.1",
            "192.0.3.1",
            "198.20.0.1",
            "223.255.255.254",
            "169.253.0.1",
            "126.0.0.1",
            "128.0.0.1",
            "2001:4860:4860::8888",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
        ],
        IpClass::Public,
    );
}

#[test]
fn transition_prefixes_are_judged_by_the_ipv4_they_embed() {
    // 6to4 (2002::/16) and NAT64 (64:ff9b::/96) embed the IPv4 target;
    // the embedded address decides the class, private included.
    assert_class(
        &[
            "2002:7f00:0001::1", // 6to4 -> 127.0.0.1
            "2002:0a00:0005::1", // 6to4 -> 10.0.0.5
            "64:ff9b::a00:5",    // NAT64 -> 10.0.0.5
            "64:ff9b::7f00:1",   // NAT64 -> 127.0.0.1
        ],
        IpClass::PrivateOrLoopback,
    );
    assert_class(
        &[
            "2002:a9fe:a9fe::1",  // 6to4 -> 169.254.169.254
            "64:ff9b::a9fe:a9fe", // NAT64 -> 169.254.169.254
            // Local-use NAT64 (64:ff9b:1::/48, RFC 8215) is blocked whole:
            // its embedding is translator-defined, so even a public-looking
            // tail cannot be vetted.
            "64:ff9b:1::a9fe:a9fe",
            "64:ff9b:1::7f00:1",
            "64:ff9b:1::808:808",
            // Deprecated IPv4-compatible ::/96 is blocked whole, exactly as
            // the cloud classifier blocks it, public-looking tail included.
            "::7f00:1",
            "::a9fe:a9fe",
            "::808:808",
            // Teredo (2001:0000::/32) embeds an XOR-obfuscated IPv4; it is
            // never a legitimate webhook server address.
            "2001::7f00:1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
        ],
        IpClass::AlwaysBlocked,
    );
    assert_class(&["2002:808:808::1", "64:ff9b::808:808"], IpClass::Public);
}

#[test]
fn range_edges_and_non_global_special_space_are_pinned() {
    // Far edge of each range whose near edge alone cannot pin the prefix
    // length: a one-bit narrower table entry must not let these escape.
    assert_class(&["192.168.128.1", "fc80::1"], IpClass::PrivateOrLoopback);
    assert_class(
        &[
            "0.128.0.1",
            "192.0.0.129",
            "192.0.2.129",
            "198.51.100.129",
            "203.0.113.129",
            "ff01::1",
            // IANA special-purpose space that is not globally reachable
            // and was previously judged Public: discard-only, dummy,
            // benchmarking, the second documentation block, SRv6 SIDs,
            // deprecated site-local, and the 6a44 relay anycast.
            "100::1",
            "100:0:0:1::1",
            "2001:2::1",
            "3fff::1",
            "3fff:fff::1",
            "5f00::1",
            "fec0::1",
            "192.88.99.2",
            // Outside the 2000::/3 global-unicast allocation there is no
            // public IPv6 destination at all.
            "1fff::1",
            "4000::1",
            "8000::1",
            // Near-miss spellings of the transition prefixes are not the
            // transition prefix: no embedded IPv4 may be read from them.
            "64:ff9b:0:1::7f00:1",
            "64:ff9b::1:7f00:1",
            "::1:0:0",
        ],
        IpClass::AlwaysBlocked,
    );
    // Neighbours just outside a range stay public, including the
    // globally reachable anycast blocks (AS112 / AMT) that a blanket
    // special-purpose block would wrongly refuse.
    assert_class(
        &[
            "192.169.0.1",
            "169.255.0.1",
            "198.51.101.1",
            "192.31.196.1",
            "192.52.193.1",
            "192.175.48.1",
            "192.88.99.3",
            "2001:1::1",
            "2001:3::1",
            "2001:4:112::1",
            "3fff:1000::1",
            "2606::1",
            "2606:db8::1",
        ],
        IpClass::Public,
    );
}
