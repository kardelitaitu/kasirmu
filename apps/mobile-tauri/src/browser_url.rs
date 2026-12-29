//! The browser-opener URL gate, kept out of `commands::browser` so
//! the decision is testable without Tauri and the command tree stays
//! wrappers (the same shape as `lan_backoff` / `kds_ticket`).

use crate::error::AppError;

/// The only URL shape this shell hands to the OS opener: absolute
/// https with a host and no embedded credentials, returned in the
/// parser's canonical spelling so the opener sees exactly what was
/// validated.
///
/// One caller builds its URL here (the product-image search), but
/// the device-link caller passes the licence server's consent URL,
/// a server-supplied string the core only checks for non-emptiness.
/// Without this gate a compromised or misconfigured server could
/// name any scheme -- `intent:`, `file:`, another app's deep link --
/// and the tablet would fire it at Android's ACTION_VIEW. Both real
/// producers emit plain https (the Google Images search in commands::browser and
/// the licence server's Google consent endpoint), percent-encoded,
/// so whitespace/control characters are refused rather than left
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
