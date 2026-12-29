//! The browser-opener URL gate, kept out of `commands::browser` so
//! the decision is testable without Tauri and the command tree stays
//! wrappers.
//!
//! Duplication debt: the honest home is a shared
//! `kasirmu_bridge::browser` helper, but the bridge was dirty in
//! another lane with zero ceiling headroom when this landed, so
//! this mirrors the mobile shell's `browser_url` gate
//! (25e8dbe28) instead. Fold both twins into the bridge when it
//! has room.

use crate::error::AppError;

/// The only URL shape this shell hands to the OS opener: absolute
/// https with a host and no embedded credentials, returned in the
/// parser's canonical spelling so the opener sees exactly what was
/// validated.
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
    let refuse =
        || AppError::Internal("refusing to open a browser URL that is not plain https".to_string());
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(refuse());
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| refuse())?;
    let plain_https = parsed.scheme() == "https"
        && parsed.host_str().is_some_and(|host| !host.is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none();
    if !plain_https {
        return Err(refuse());
    }
    Ok(parsed.to_string())
}

#[cfg(test)]
#[path = "browser_url_tests.rs"]
mod tests;
