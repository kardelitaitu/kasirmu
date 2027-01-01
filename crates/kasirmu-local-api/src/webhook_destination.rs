//! Webhook destination registration validation (ADR-89 D5).
//!
//! Registration performs the shape and class checks that are decidable
//! without DNS, so typos and policy violations fail at endpoint
//! creation: scheme per class, userinfo and fragment refusal, literal
//! address classification, the plain-`http` host shape, and loopback
//! destinations on the desktop's own listener ports. Registration
//! success is not a promise — a hostname is not resolved here, DNS can
//! change, and the per-send resolve/classify/pin check is the
//! authority. What registration returns is the normalised destination
//! (parsed URL, host, effective port) so the stored row is the exact
//! spelling that was vetted, never the operator's raw text.
//!
//! Two destination classes, recorded per endpoint:
//!
//! - [`DestinationClass::PublicHttps`] (the default): `https` only,
//!   literal addresses must be public unicast.
//! - [`DestinationClass::Private`] (explicit opt-in): `https` to
//!   public, private or loopback destinations; plain `http` only when
//!   the host is a private/loopback IP literal, `localhost` (or a
//!   `*.localhost` name) or a `.local` name. A public hostname over
//!   `http` is refused even if it currently resolves privately —
//!   resolution is not trusted to stay private.
//!
//! Always-blocked space (link-local including cloud metadata,
//! multicast, CGNAT, documentation/benchmark, reserved, unspecified,
//! unvettable transition prefixes) is refused in both classes by
//! [`foundation::webhook_destination::classify_ip`], the shared
//! classifier extracted from the cloud surface. Literal classification
//! runs on the parsed address, so numeric spellings the URL parser
//! normalises (`2130706433`, `0x7f000001`) and IPv4-mapped IPv6 are
//! judged as the address they denote. Query strings are permitted
//! (receivers with tokenised paths exist) but must never be logged or
//! audited by callers; refusal codes likewise carry no URL, host or
//! resolved address.

use std::fmt;
use std::net::IpAddr;

use foundation::webhook_destination::{IpClass, classify_ip};

/// Maximum accepted destination URL length, in bytes.
const MAX_URL_LEN: usize = 2048;

/// Destination class an endpoint was created in (ADR-89 D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DestinationClass {
    /// `https` only; every resolved address must be public unicast.
    PublicHttps,
    /// Explicit opt-in: private/loopback space may be reached, and
    /// plain `http` is admitted for private/loopback/local hosts.
    Private,
}

impl DestinationClass {
    /// Stable stored spelling of the class.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PublicHttps => "public_https",
            Self::Private => "private",
        }
    }

    /// Parse the stored spelling; anything else is not a class.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "public_https" => Some(Self::PublicHttps),
            "private" => Some(Self::Private),
            _ => None,
        }
    }
}

/// A destination that passed registration shape validation.
#[derive(Clone, PartialEq, Eq)]
pub struct ValidatedDestination {
    /// Normalised URL as parsed; store this spelling, not the raw input.
    pub url: String,
    /// Host: the normalised domain, or the IP literal without brackets.
    pub host: String,
    /// Effective port, scheme default (443/80) applied.
    pub port: u16,
    /// Class the destination was validated against.
    pub class: DestinationClass,
}

impl fmt::Debug for ValidatedDestination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Manual: `url` may carry a tokenised query — it must not
        // reach a log line through a stray `{:?}`. `host` stays:
        // it is the log-safe destination handle.
        f.debug_struct("ValidatedDestination")
            .field("url", &"<redacted>")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("class", &self.class)
            .finish()
    }
}

/// Why a destination was refused at registration.
///
/// Codes are stable and address-free: a refusal never echoes the URL,
/// its host, a tokenised query or a resolved address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationError {
    /// URL exceeds the length cap.
    TooLong,
    /// Whitespace, control character or backslash in the input. The
    /// input is never trimmed or repaired: the WHATWG parser would
    /// strip or reinterpret those bytes into a different destination
    /// than the operator typed.
    InvalidCharacters,
    /// Not a parseable absolute URL.
    Unparseable,
    /// Scheme not permitted for the destination class.
    SchemeNotAllowed,
    /// Credentials embedded in the URL.
    UserInfoPresent,
    /// Fragment present; fragments are never sent to a receiver.
    FragmentPresent,
    /// No host.
    MissingHost,
    /// Literal address outside the class, or always-blocked space.
    AddressNotAllowed,
    /// Plain `http` to a host shape the private class does not admit.
    HttpHostNotAllowed,
    /// Loopback destination on one of the desktop's own listener ports.
    OwnListenerPort,
}

impl DestinationError {
    /// Stable refusal code; carries no URL, host or resolved address.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::TooLong => "url_too_long",
            Self::InvalidCharacters => "invalid_characters",
            Self::Unparseable => "unparseable_url",
            Self::SchemeNotAllowed => "scheme_not_allowed",
            Self::UserInfoPresent => "userinfo_present",
            Self::FragmentPresent => "fragment_present",
            Self::MissingHost => "missing_host",
            Self::AddressNotAllowed => "address_not_allowed",
            Self::HttpHostNotAllowed => "http_host_not_allowed",
            Self::OwnListenerPort => "own_listener_port",
        }
    }
}

impl fmt::Display for DestinationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "webhook destination refused: {}", self.code())
    }
}

impl std::error::Error for DestinationError {}

/// Validate the registration-decidable shape of one destination URL.
///
/// No DNS is performed: a hostname is admitted on shape alone and the
/// per-send check classifies every resolved answer against `class`.
/// `own_ports` are the desktop's own listener ports (the local API port
/// at minimum); loopback destinations on those ports are refused in
/// both classes so a webhook cannot call the register itself.
///
/// # Errors
/// Returns the typed refusal; see [`DestinationError::code`].
pub fn validate_destination_shape(
    raw: &str,
    class: DestinationClass,
    own_ports: &[u16],
) -> Result<ValidatedDestination, DestinationError> {
    let parsed = parse_destination_url(raw, class)?;
    let scheme = parsed.scheme();
    let (host, literal) = destination_host(&parsed)?;
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });

    check_not_own_listener(&host, literal, port, own_ports)?;
    check_address_class(&host, literal, scheme, class)?;

    Ok(ValidatedDestination {
        url: parsed.to_string(),
        host,
        port,
        class,
    })
}

/// Raw-input refusals, then parse, then the per-class scheme and the
/// userinfo/fragment refusals: everything decidable from the URL
/// spelling alone, before its host is judged.
fn parse_destination_url(raw: &str, class: DestinationClass) -> Result<url::Url, DestinationError> {
    if raw.len() > MAX_URL_LEN {
        return Err(DestinationError::TooLong);
    }
    if raw
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return Err(DestinationError::InvalidCharacters);
    }
    let parsed = url::Url::parse(raw).map_err(|_| DestinationError::Unparseable)?;

    let scheme = parsed.scheme();
    let scheme_ok = match class {
        DestinationClass::PublicHttps => scheme == "https",
        DestinationClass::Private => scheme == "https" || scheme == "http",
    };
    if !scheme_ok {
        return Err(DestinationError::SchemeNotAllowed);
    }

    // Credentials in the URL would be forwarded to the target and are
    // never part of the webhook contract. The authority scan also
    // catches the empty-userinfo spelling (`https://@host`), which the
    // parser normalises away.
    if !parsed.username().is_empty() || parsed.password().is_some() || authority_has_at(raw) {
        return Err(DestinationError::UserInfoPresent);
    }
    if parsed.fragment().is_some() {
        return Err(DestinationError::FragmentPresent);
    }
    Ok(parsed)
}

/// The normalised host spelling, plus the literal address when the
/// host is one (a domain carries `None`: it is not resolved here).
fn destination_host(parsed: &url::Url) -> Result<(String, Option<IpAddr>), DestinationError> {
    match parsed.host() {
        Some(url::Host::Domain(domain)) if !domain.is_empty() => Ok((domain.to_owned(), None)),
        Some(url::Host::Ipv4(v4)) => Ok((v4.to_string(), Some(IpAddr::V4(v4)))),
        Some(url::Host::Ipv6(v6)) => Ok((v6.to_string(), Some(IpAddr::V6(v6)))),
        _ => Err(DestinationError::MissingHost),
    }
}

/// The register must not be its own webhook receiver, in either
/// class, under any loopback spelling.
fn check_not_own_listener(
    host: &str,
    literal: Option<IpAddr>,
    port: u16,
    own_ports: &[u16],
) -> Result<(), DestinationError> {
    let loopback_host = match literal {
        Some(ip) => is_loopback_ip(ip),
        None => is_localhost_name(host),
    };
    if loopback_host && own_ports.contains(&port) {
        return Err(DestinationError::OwnListenerPort);
    }
    Ok(())
}

/// Literal addresses are classified against the class; a domain is
/// admitted on shape alone, except plain `http` in the private class
/// needs a local host shape (a public hostname over `http` is refused
/// even if it currently resolves privately).
fn check_address_class(
    host: &str,
    literal: Option<IpAddr>,
    scheme: &str,
    class: DestinationClass,
) -> Result<(), DestinationError> {
    match literal {
        Some(ip) => match classify_ip(ip) {
            IpClass::AlwaysBlocked => Err(DestinationError::AddressNotAllowed),
            IpClass::PrivateOrLoopback if class == DestinationClass::PublicHttps => {
                Err(DestinationError::AddressNotAllowed)
            }
            IpClass::Public if class == DestinationClass::Private && scheme == "http" => {
                Err(DestinationError::HttpHostNotAllowed)
            }
            IpClass::Public | IpClass::PrivateOrLoopback => Ok(()),
        },
        None => {
            if class == DestinationClass::Private && scheme == "http" && !is_local_http_name(host) {
                return Err(DestinationError::HttpHostNotAllowed);
            }
            Ok(())
        }
    }
}

/// True when the raw authority (between `://` and the first `/`, `?` or
/// `#`) contains an `@`, i.e. a userinfo delimiter — including the
/// empty-userinfo spelling the parser drops.
fn authority_has_at(raw: &str) -> bool {
    let Some((_, rest)) = raw.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    authority.contains('@')
}

/// Loopback under every spelling: 127.0.0.0/8, `::1`, IPv4-mapped
/// loopback, and 6to4/NAT64 prefixes embedding a loopback target.
pub(crate) fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.is_loopback();
            }
            let s = v6.segments();
            // 6to4 embeds the target in bits 16..48; NAT64 in the last
            // 32 bits. Only the first embedded octet decides loopback.
            if s[0] == 0x2002 {
                return (s[1] >> 8) == 127;
            }
            if s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0
            {
                return (s[6] >> 8) == 127;
            }
            false
        }
    }
}

/// The host name with one trailing dot removed, lowercased. The URL
/// parser already lowercases domains; doing it here keeps the suffix
/// rules independent of that normalisation.
fn normalised_name(host: &str) -> String {
    host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase()
}

/// `localhost` or a `*.localhost` name: names that resolve to loopback
/// by definition (RFC 6761), trailing dot handled.
fn is_localhost_name(host: &str) -> bool {
    let name = normalised_name(host);
    name == "localhost"
        || name
            .strip_suffix(".localhost")
            .is_some_and(|prefix| !prefix.is_empty())
}

/// Host names plain `http` is admitted for in the private class:
/// localhost names and `.local` (mDNS) names.
fn is_local_http_name(host: &str) -> bool {
    if is_localhost_name(host) {
        return true;
    }
    normalised_name(host)
        .strip_suffix(".local")
        .is_some_and(|prefix| !prefix.is_empty())
}

#[cfg(test)]
#[path = "webhook_destination_tests.rs"]
mod tests;
