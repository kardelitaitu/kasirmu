//! Server origin resolution for the unified auth+sync deployment (ADR #55).
//!
//! One Northflank service serves both functions behind caddy — PocketBase for
//! /api/v1/license/* and /api/v1/web/*, the Rust cloud server for /api/v1/sync/*,
//! /api/v1/tokens and the REST surface (ADR #11). "The auth server URL" and "the
//! sync server URL" are therefore one fact, and this module is its only compiled
//! definition.
//!
//! Resolution precedence, highest first:
//!
//! 1. the OZ_LICENSE_SERVER_URL environment override (dev/test only — a shipped
//!    installer's user cannot set it)
//! 2. a pinned origin persisted after a successful boot
//! 3. MAIN_SERVER_ORIGIN
//! 4. FALLBACK_SERVER_ORIGIN — the same deployment under its second name
//!
//! Invariants:
//!
//! - **No I/O.** Callers pass the environment and pinned values in, which is what
//!   makes the precedence table testable without mutating process state.
//! - **An empty value is unconfigured**, never an empty base URL. This mirrors the
//!   invariant the sync bootstrap already applies to the sync URL.
//! - **Loopback is cfg(debug_assertions).** A release binary must contain no
//!   localhost origin at all, because any local process that binds the port could
//!   then impersonate the server and harvest the tenant api_key.

/// The canonical compiled origin for the unified deployment.
pub const MAIN_SERVER_ORIGIN: &str = "https://license.kasir.mu";

/// The second name for the same deployment, tried after MAIN_SERVER_ORIGIN.
///
/// This is an **alias, not a replica**: both names must resolve to the same
/// caddy host and the same data. A fallback answering from a different database
/// would silently fork a shop's data, which is why the reachability cascade is
/// only meaningful under that assumption (ADR #55).
pub const FALLBACK_SERVER_ORIGIN: &str = "https://license.ozpos.my.id";

/// Environment variable that overrides the compiled origin.
///
/// Intended for developers pointing a debug build at a local Docker backend. It
/// is read from the process environment, so no installed copy can use it to move
/// hosts.
pub const ORIGIN_ENV_OVERRIDE: &str = "OZ_LICENSE_SERVER_URL";

/// Loopback auth origin for the split dev stack (PocketBase container).
#[cfg(debug_assertions)]
pub const DEBUG_AUTH_ORIGIN: &str = "http://localhost:8080";

/// Loopback sync origin for the split dev stack (cloud-server container).
#[cfg(debug_assertions)]
pub const DEBUG_SYNC_ORIGIN: &str = "http://localhost:3099";

/// Which tier produced a resolution.
///
/// Carried alongside the URL so diagnostics can state *why* an origin won —
/// "sync is pointed at the fallback" is otherwise indistinguishable from "sync is
/// misconfigured".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginSource {
    /// The process environment override won.
    EnvOverride,
    /// A previously pinned origin won.
    Pinned,
    /// The canonical compiled origin won.
    Main,
    /// The second name for the same deployment won.
    Fallback,
    /// A loopback dev origin won (debug builds only).
    DebugLocal,
}

impl OriginSource {
    /// Stable lowercase label for logs, diagnostics and settings display.
    pub fn as_str(self) -> &'static str {
        match self {
            OriginSource::EnvOverride => "env-override",
            OriginSource::Pinned => "pinned",
            OriginSource::Main => "main",
            OriginSource::Fallback => "fallback",
            OriginSource::DebugLocal => "debug-local",
        }
    }
}

/// A resolved origin together with the tier that supplied it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedServerOrigin {
    /// Origin URL, trailing slashes trimmed.
    pub url: String,
    /// The tier that produced the URL.
    pub source: OriginSource,
}

/// Trim a candidate origin, ignoring blanks and rejecting anything that
/// is not a canonical base URL.
///
/// Returns None for a value that must not be used as a base URL: blank,
/// whitespace-only, a scheme that is not http/https, a hostless or
/// credential-bearing authority, a query/fragment suffix, or plain
/// http to a non-loopback host. That is ADR-86 D2/D3 at this door —
/// base URLs are validated canonically at every door that uses one,
/// and licence traffic to a non-loopback host requires https, loopback
/// being the named local-development exception — mirroring the sync
/// transport twin (`validated_base_url`), because both doors end with
/// a bearer credential sent to whatever the string names. A trailing
/// slash is trimmed so callers can append /api/... without producing a
/// double slash; an interior path is preserved because the env
/// override has always been allowed to carry one (reverse-proxy
/// mounts).
///
/// Hand-parsed rather than `reqwest::Url`: this module is pure and
/// must stay usable without the `sync-http` feature, and the grammar
/// needed here is only scheme, authority and the refusal shapes.
/// Whitespace, control characters and backslashes are refused
/// anywhere in the value: URL parsers strip tabs/newlines and treat
/// backslash as slash, so a value carrying them is not the URL a
/// reader checking it thinks it is.
pub fn normalize_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b <= b' ' || b == 0x7f || b == b'\\')
        || trimmed.contains(['?', '#'])
    {
        return None;
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    let is_https = scheme.eq_ignore_ascii_case("https");
    if !is_https && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    // The authority is everything up to the first path slash. Userinfo
    // (`user@host`, `user:pass@host`) is refused outright: it is the
    // confusion shape where the name a reader sees first is not the
    // host the credential is sent to.
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return None;
    }
    let host = host_of_authority(authority)?;
    if host.is_empty() {
        return None;
    }
    if !is_https && !is_loopback_host(host) {
        return None;
    }
    Some(trimmed.to_string())
}

/// The host part of an authority, validating the port when present.
///
/// Handles the bracketed IPv6 form (`[::1]:8080`); an unbracketed
/// value may carry at most one colon, introducing a numeric port in
/// range. Anything else is not an authority a URL parser would read
/// the same way, so it is refused rather than guessed at.
fn host_of_authority(authority: &str) -> Option<&str> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        // The bracketed form must actually be an IP literal.
        host.parse::<std::net::IpAddr>().ok()?;
        return match after {
            "" => Some(host),
            _ => valid_port(after.strip_prefix(':')?).then_some(host),
        };
    }
    match authority.split_once(':') {
        None => Some(authority),
        Some((host, port)) => valid_port(port).then_some(host),
    }
}

/// Whether `port` is a decimal TCP port in range.
fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n))
}

/// Whether `host` names this machine: `localhost` (or a subdomain of
/// it, which resolvers also map to loopback) or a loopback IP literal.
/// Shorthand spellings a URL parser would expand (`127.1`, hex forms)
/// are deliberately not recognised — refusing them for plain http is
/// the fail-closed direction.
fn is_loopback_host(host: &str) -> bool {
    let lowered = host.to_ascii_lowercase();
    lowered == "localhost"
        || lowered.ends_with(".localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Resolve the server origin from the two inputs that can precede the compiled
/// default.
///
/// env_override is the value of ORIGIN_ENV_OVERRIDE when set; pinned is the
/// origin persisted from a previous boot. Both are ignored when blank or
/// malformed, so a stray "OZ_LICENSE_SERVER_URL=" line cannot blank out the base
/// URL.
pub fn resolve_origin(
    env_override: Option<String>,
    pinned: Option<String>,
) -> ResolvedServerOrigin {
    if let Some(url) = env_override.as_deref().and_then(normalize_origin) {
        return ResolvedServerOrigin {
            url,
            source: OriginSource::EnvOverride,
        };
    }
    if let Some(url) = pinned.as_deref().and_then(normalize_origin) {
        return ResolvedServerOrigin {
            url,
            source: OriginSource::Pinned,
        };
    }
    ResolvedServerOrigin {
        url: MAIN_SERVER_ORIGIN.to_string(),
        source: OriginSource::Main,
    }
}

/// The ordered reachability ladder for a release build.
///
/// Both entries are names for the same deployment. A caller walks this list only
/// when the previous entry could not be *reached* — see [`advances_ladder`] — and
/// never because the deployment answered an HTTP status that is an outcome rather
/// than a transport fault, so that neither a credential rejection nor a throttle
/// can be retried against a second host.
pub fn release_ladder() -> [&'static str; 2] {
    [MAIN_SERVER_ORIGIN, FALLBACK_SERVER_ORIGIN]
}

/// Whether an HTTP status from one rung should send the caller to the next.
///
/// The ladder exists for reachability, not for answers. Both rungs are names for
/// the same deployment, so an answer that came from that deployment is final:
///
/// - **Advance** on 403 and 404 — the deployment is up but is not serving the
///   attest endpoint under this name — and on 421 and any 5xx, which are
///   per-connection or per-instance faults another name may not share.
/// - **Never advance** on 429, nor on 400/401/409 or any other 4xx. A throttle
///   (the license server runs a per-IP bucket) and a credential verdict were
///   produced by the deployment this client must talk to; replaying them against
///   the second name spends another rate-limit token from the same bucket and
///   breaks the documented contract. The status is preserved for the caller to
///   log instead.
pub fn advances_ladder(status: u16) -> bool {
    matches!(status, 403 | 404 | 421) || (500..600).contains(&status)
}

#[cfg(test)]
#[path = "server_origin_tests.rs"]
mod tests;
