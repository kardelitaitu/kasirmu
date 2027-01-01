//! The shell's browser-opener URL gate, kept out of the command
//! tree so the decision is testable without Tauri and the commands
//! stay wrappers. The pairing QR gate is not here: both shells
//! delegate to `kasirmu_bridge::browser::pairing_qr_url_ok`,
//! re-exported below so the pairing command's call site is stable.
//!
//! Duplication debt: the honest home is a shared
//! `kasirmu_bridge::browser` helper, but the bridge was dirty in
//! another lane with zero ceiling headroom when this landed, so
//! this mirrors the mobile shell's `browser_url` gate
//! (25e8dbe28) instead. Fold both twins into the bridge when it
//! has room.

use std::net::IpAddr;

use crate::error::AppError;

/// The only URL shape this shell hands to the OS opener: absolute
/// https on a public host with no embedded credentials, returned in
/// the parser's canonical spelling so the opener sees exactly what
/// was validated.
///
/// One caller builds its URL in the bridge (the product-image
/// search), but the device-link caller passes the licence
/// server's consent URL, a server-supplied string the core only
/// checks for non-emptiness. Without this gate a compromised or
/// misconfigured server could name any scheme -- `intent:`,
/// `file:`, another app's deep link -- and the desktop would
/// fire it at the OS opener. Both real producers emit plain
/// https (the Google Images search and the licence server's
/// Google consent endpoint), percent-encoded, so
/// whitespace/control characters are refused rather than left
/// for the URL parser to strip into a different string than the
/// opener would have read. The refused URL is never echoed into
/// the error: it may carry credentials.
pub(crate) fn validated_browser_url(url: &str) -> Result<String, AppError> {
    let refuse = || {
        AppError::Internal(
            "refusing to open a browser URL that is not plain https on a public host".to_string(),
        )
    };
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(refuse());
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| refuse())?;
    let plain_https = parsed.scheme() == "https"
        && parsed
            .host_str()
            .is_some_and(|host| !host.is_empty() && host_is_public(host))
        && parsed.username().is_empty()
        && parsed.password().is_none();
    if !plain_https {
        return Err(refuse());
    }
    Ok(parsed.to_string())
}

/// True when the parsed host names a public target. Neither producer
/// ever names a private one (Google Images search, Google consent),
/// so a loopback, LAN or link-local host can only be a compromised or
/// misconfigured server aiming the desktop's browser at a local
/// service -- router admin, a local https service, the cloud
/// metadata address. IP literals are judged by the foundation SSRF
/// classifier the webhook destinations use, on the parser's
/// canonical host spelling, so numeric forms (`2130706433`,
/// `0x7f000001`, IPv4-mapped IPv6) cannot hide a private target
/// behind a public-looking text. `localhost` names resolve to
/// loopback in every browser and are refused by name, trailing dot
/// included. So are the other names that can only mean this
/// machine or its LAN: a single label resolves through search
/// domains / the hosts file, `.local` is mDNS, `.internal` is
/// reserved for private use, `home.arpa` (root included -- it is
/// two labels, so the single-label arm cannot catch it) is the
/// home-network special-use domain, and an empty label is not a
/// well-formed public name at all. The remaining reserved
/// special-use TLDs are refused with them: `.test`, `.invalid`
/// and `.example` (RFC 6761), `.onion` (RFC 7686) and `.alt`
/// (RFC 9476) are never public hosts, so naming one can only aim
/// the opener at a local resolver/hosts entry (`.test` is the
/// conventional LAN/dev suffix) or at an onion service. Any other
/// domain is left to DNS, which this gate does not second-guess.
fn host_is_public(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let name = host.strip_suffix('.').unwrap_or(host);
    if name == "localhost" || name.ends_with(".localhost") {
        return false;
    }
    match name.parse::<IpAddr>() {
        Ok(ip) => foundation::webhook_destination::is_public_unicast(ip),
        Err(_) => {
            !name.split('.').any(str::is_empty)
                && name.contains('.')
                && !name.ends_with(".local")
                && !name.ends_with(".internal")
                && ![".test", ".invalid", ".example", ".onion", ".alt"]
                    .iter()
                    .any(|tld| name.ends_with(tld))
                && name != "home.arpa"
                && !name.ends_with(".home.arpa")
        }
    }
}

/// The single pairing-QR gate, owned by the bridge; this shell
/// only re-exports it for its pairing command.
pub(crate) use kasirmu_bridge::browser::pairing_qr_url_ok;

#[cfg(test)]
#[path = "browser_url_tests.rs"]
mod tests;
