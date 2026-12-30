//! The shell's URL gates, kept out of the command tree so the
//! decisions are testable without Tauri and the commands stay
//! wrappers: the browser-opener gate below, and the pairing QR
//! gate at the end of the file.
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
/// included; any other domain is left to DNS, which this gate does
/// not second-guess.
fn host_is_public(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let name = host.strip_suffix('.').unwrap_or(host);
    if name == "localhost" || name.ends_with(".localhost") {
        return false;
    }
    match name.parse::<IpAddr>() {
        Ok(ip) => foundation::webhook_destination::is_public_unicast(ip),
        Err(_) => true,
    }
}

/// True when a pairing session's QR URL is exactly the shape the
/// licence server mints: https on a kasir.mu/ozpos.my.id host, no
/// credentials or port, path `/pair`, and the session's own code as
/// the only query value.
///
/// Judged with a real parser, not by splitting on '/': a fragment,
/// query or backslash ends the authority, so
/// `https://evil.example#.kasir.mu/pair?code=...` puts the
/// allowlisted name between the first two slashes while every
/// browser dials evil.example -- and the QR is rendered for the
/// operator's phone to claim the session on, so a smuggled host
/// sends the phone to a foreign origin. Whitespace/control
/// characters are refused outright rather than left for the parser
/// to strip into a different string than the QR carries.
pub(crate) fn pairing_qr_url_ok(qr_url: &str, code: &str) -> bool {
    let query = format!("code={code}");
    !qr_url.chars().any(|c| c.is_whitespace() || c.is_control())
        && reqwest::Url::parse(qr_url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
                && u.port().is_none()
                && u.path() == "/pair"
                && u.fragment().is_none()
                && u.query() == Some(query.as_str())
                && u.host_str().is_some_and(|h| {
                    ["kasir.mu", "ozpos.my.id"].contains(&h)
                        || h.ends_with(".kasir.mu")
                        || h.ends_with(".ozpos.my.id")
                })
        })
}

#[cfg(test)]
#[path = "browser_url_tests.rs"]
mod tests;
