//! Unit tests for server_origin (super).

use super::*;

#[test]
fn env_override_wins_over_pinned_and_main() {
    let resolved = resolve_origin(
        Some("https://staging.example.com".to_string()),
        Some(FALLBACK_SERVER_ORIGIN.to_string()),
    );
    assert_eq!(resolved.url, "https://staging.example.com");
    assert_eq!(resolved.source, OriginSource::EnvOverride);
}

#[test]
fn pinned_wins_over_main() {
    let resolved = resolve_origin(None, Some(FALLBACK_SERVER_ORIGIN.to_string()));
    assert_eq!(resolved.url, FALLBACK_SERVER_ORIGIN);
    assert_eq!(resolved.source, OriginSource::Pinned);
}

#[test]
fn compiled_default_is_main() {
    let resolved = resolve_origin(None, None);
    assert_eq!(resolved.url, MAIN_SERVER_ORIGIN);
    assert_eq!(resolved.source, OriginSource::Main);
}

#[test]
fn blank_values_are_unconfigured_not_empty_base_urls() {
    // The documented invariant: "OZ_LICENSE_SERVER_URL=" (as shipped in
    // .env.example) must not blank out the base URL.
    let resolved = resolve_origin(Some(String::default()), Some("   ".to_string()));
    assert_eq!(resolved.url, MAIN_SERVER_ORIGIN);
    assert_eq!(resolved.source, OriginSource::Main);
}

#[test]
fn non_http_schemes_are_rejected() {
    assert_eq!(normalize_origin("ftp://example.com"), None);
    assert_eq!(normalize_origin("license.kasir.mu"), None);
    assert_eq!(normalize_origin("javascript:alert(1)"), None);
}

#[test]
fn trailing_slashes_are_trimmed_and_ports_preserved() {
    assert_eq!(
        normalize_origin("https://license.kasir.mu/").as_deref(),
        Some("https://license.kasir.mu")
    );
    assert_eq!(
        normalize_origin("http://localhost:8080///").as_deref(),
        Some("http://localhost:8080")
    );
    // The port range edges stay legitimate.
    assert_eq!(
        normalize_origin("https://license.kasir.mu:1").as_deref(),
        Some("https://license.kasir.mu:1")
    );
    assert_eq!(
        normalize_origin("https://license.kasir.mu:65535").as_deref(),
        Some("https://license.kasir.mu:65535")
    );
}

#[test]
fn malformed_override_falls_through_to_the_next_tier() {
    let resolved = resolve_origin(
        Some("not a url".to_string()),
        Some(FALLBACK_SERVER_ORIGIN.to_string()),
    );
    assert_eq!(resolved.url, FALLBACK_SERVER_ORIGIN);
    assert_eq!(resolved.source, OriginSource::Pinned);
}

/// The documented contract, made executable: the ladder moves on a reachability
/// fault, never on an answer. 429 and the credential verdicts must NOT advance —
/// the license server throttles per IP, so retrying a throttle against the second
/// name spends a second token from the same bucket for nothing.
#[test]
fn the_ladder_advances_only_on_a_reachability_fault() {
    for status in [403_u16, 404, 421, 500, 502, 503, 504, 599] {
        assert!(advances_ladder(status), "HTTP {status} must advance");
    }
    for status in [400_u16, 401, 409, 429, 499, 600] {
        assert!(!advances_ladder(status), "HTTP {status} must NOT advance");
    }
    // 429 is the measured tablet failure; keep it named even if the loop changes.
    assert!(
        !advances_ladder(429),
        "throttling is an answer, not a fault"
    );
}

#[test]
fn release_ladder_is_main_then_fallback() {
    assert_eq!(
        release_ladder(),
        [MAIN_SERVER_ORIGIN, FALLBACK_SERVER_ORIGIN]
    );
}

#[test]
fn ladder_entries_are_https_and_not_loopback() {
    let ladder = release_ladder();
    assert_ne!(ladder[0], ladder[1]);
    for origin in ladder {
        assert!(origin.starts_with("https://"), "must be https: {origin}");
        assert!(
            !origin.contains("localhost"),
            "must not be loopback: {origin}"
        );
        assert!(
            !origin.contains("127.0.0.1"),
            "must not be loopback: {origin}"
        );
    }
}

#[test]
fn resolve_origin_never_returns_a_loopback_origin() {
    // Release-safety invariant: the resolver has no localhost tier. Loopback is
    // reachable only through the debug constants, which do not exist in a release
    // build at all.
    for tier in [
        resolve_origin(None, None),
        resolve_origin(None, Some(FALLBACK_SERVER_ORIGIN.to_string())),
    ] {
        assert!(!tier.url.contains("localhost"));
    }
}

#[cfg(debug_assertions)]
#[test]
fn debug_origins_are_the_split_dev_stack_ports() {
    assert_eq!(DEBUG_AUTH_ORIGIN, "http://localhost:8080");
    assert_eq!(DEBUG_SYNC_ORIGIN, "http://localhost:3099");
}

#[test]
fn origin_source_labels_are_stable() {
    assert_eq!(OriginSource::EnvOverride.as_str(), "env-override");
    assert_eq!(OriginSource::Pinned.as_str(), "pinned");
    assert_eq!(OriginSource::Main.as_str(), "main");
    assert_eq!(OriginSource::Fallback.as_str(), "fallback");
    assert_eq!(OriginSource::DebugLocal.as_str(), "debug-local");
}

/// ADR-86 D2/D3 at the licence-origin door: base URLs are validated
/// canonically at every door that uses one, and licence traffic to a
/// non-loopback host requires https. The resolved origin is where the
/// tenant api_key and licence key are sent, so a credential-bearing,
/// query/fragment-bearing, hostless or plain-http non-loopback value
/// must be refused and resolution must fall through to the next tier
/// instead of naming the host the credential goes to.
#[test]
fn non_canonical_origins_are_refused_not_used_as_credential_destinations() {
    for raw in [
        // Userinfo confusion: the host is evil.example, not the name
        // a reader sees first.
        "https://license.kasir.mu@evil.example",
        "https://user:pass@evil.example",
        // Query/fragment: the appended /api/... path lands inside the
        // fragment/query, and the bearer still goes to this host.
        "https://evil.example#@license.kasir.mu",
        "https://evil.example?next=/api/v1/license/status",
        // Hostless authority.
        "https:///api/v1/license",
        "https://:8443",
        // Plain http to a non-loopback host is a cleartext credential
        // channel (ADR-86 D3: loopback is the only exception).
        "http://license.kasir.mu",
        "http://evil.example:8080",
        // Whitespace/control/backslash smuggling: URL parsers strip
        // tabs and treat backslash as slash, so the string a reader
        // checks is not the URL that is dialled.
        "https://license.kasir.mu\t@evil.example",
        "https://evil.example\\@license.kasir.mu",
        "https://evil .example",
        // Port 0 and an out-of-range port name no dialable endpoint;
        // accepting either would send the credential to a base URL
        // no URL parser reads the same way.
        "https://license.kasir.mu:0",
        "https://license.kasir.mu:65536",
        "http://[::1]:0",
    ] {
        assert_eq!(normalize_origin(raw), None, "must refuse: {raw:?}");
    }
    // A refused env override falls through to the pinned tier rather
    // than winning with a hostile destination.
    let resolved = resolve_origin(
        Some("http://evil.example".to_string()),
        Some(FALLBACK_SERVER_ORIGIN.to_string()),
    );
    assert_eq!(resolved.url, FALLBACK_SERVER_ORIGIN);
    assert_eq!(resolved.source, OriginSource::Pinned);
}

#[test]
fn loopback_http_and_https_path_prefixes_stay_legitimate() {
    // The ADR-86 D3 loopback exception, in its spellings.
    for raw in [
        "http://localhost:8080",
        "http://127.0.0.1:3099",
        "http://[::1]:8080",
    ] {
        assert_eq!(normalize_origin(raw).as_deref(), Some(raw), "{raw}");
    }
    // A path prefix stays legitimate (reverse-proxy mounts), as in
    // the sync transport twin validator.
    assert_eq!(
        normalize_origin("https://license.kasir.mu/proxy/").as_deref(),
        Some("https://license.kasir.mu/proxy")
    );
}
