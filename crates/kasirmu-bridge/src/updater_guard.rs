//! Shared trust-boundary guards for self-update sources.
//!
//! The tablet updater fetches a manifest that carries BOTH the APK url and
//! the sha256 the download is verified against, so the hash only proves the
//! bytes match the manifest: if either hop rides plain HTTP, a network
//! attacker rewrites both and the checksum verifies the attacker APK. These
//! guards are the one place that boundary is decided, so a shell that
//! fetches an update manifest or binary itself shares the rule instead of
//! forking it. (The desktop shell does not fetch updates itself: its
//! updater plugin enforces HTTPS endpoints and verifies the minisign
//! signature, so it has no copy of this logic to share.)
//!
//! Extracted from the tablet shell's updater commands, behaviour and
//! refusal messages unchanged; the shell keeps the session checks, the
//! network/filesystem work and the door pins that prove these guards run
//! before either.

use crate::error::BridgeError;

/// Longest update URL accepted from the renderer or a manifest.
pub const MAX_UPDATE_URL_LEN: usize = 2048;

/// Whether `url` may carry an update manifest or APK.
///
/// HTTPS is required, with plain HTTP allowed only to a loopback host (a
/// dev server on the device itself is not a network attacker). Credentials
/// embedded in the URL are refused too -- they would be sent to whatever
/// host the URL names and logged with it.
pub fn update_url_is_trusted(url: &str) -> bool {
    if url.trim() != url || url.is_empty() || url.len() > MAX_UPDATE_URL_LEN {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let credential_free = parsed.username().is_empty() && parsed.password().is_none();
    match parsed.scheme() {
        "https" if credential_free => parsed.host().is_some(),
        "http" if credential_free => parsed.host_str().is_some_and(|h| {
            let h = h.trim_start_matches('[').trim_end_matches(']');
            h == "localhost"
                || h.parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        }),
        _ => false,
    }
}

/// Refuse an update URL outside the trust boundary above, by name.
pub fn validate_update_url(url: &str, what: &str) -> Result<(), BridgeError> {
    update_url_is_trusted(url).then_some(()).ok_or_else(|| {
        BridgeError::Invalid(format!(
            "Refusing {what} URL that is not HTTPS (loopback HTTP excepted)"
        ))
    })
}

/// Whether `digest` is shaped like a SHA-256 hex digest.
pub fn sha256_hex_is_well_formed(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Refuse a caller-supplied digest that cannot be a SHA-256, before any
/// network or filesystem work: a blank digest used to delete the verified
/// APK already on disk (it cannot match) and then download 100 MB only to
/// fail the checksum.
pub fn validate_expected_sha256(digest: &str) -> Result<(), BridgeError> {
    sha256_hex_is_well_formed(digest)
        .then_some(())
        .ok_or_else(|| {
            BridgeError::Invalid("Refusing APK download without a SHA-256 hex digest".to_string())
        })
}

/// Redirect policy for update fetches: follow at most five hops, and never
/// to a URL outside the trust boundary -- an HTTPS manifest that redirects
/// to plain HTTP would hand the manifest (and the digest in it) to the
/// network exactly as if it had been fetched over HTTP directly.
pub fn update_redirect_policy() -> reqwest::redirect::Policy {
    // `previous()` includes the initial URL, so its length is already
    // 1 at the first redirect attempt: the sixth attempt is the first
    // one past the five-hop budget.
    reqwest::redirect::Policy::custom(|attempt| match attempt.previous().len() {
        6.. => attempt.error("too many update redirects"),
        _ if update_url_is_trusted(attempt.url().as_str()) => attempt.follow(),
        _ => attempt.error("update redirect left HTTPS"),
    })
}

/// True when accepting `chunk` more bytes would exceed the manifest size.
///
/// The storage pre-flight trusts the expected size, but nothing bounded the
/// stream itself: a server could send bytes forever and fill the cache
/// volume, because the checksum only runs after the stream ends. A body
/// longer than the manifest size cannot be the APK the digest names, so the
/// chunk that crosses the bound refuses the download. `expected == 0` means
/// the manifest stated no size; there is no bound to enforce then and the
/// checksum stays the arbiter.
pub fn download_exceeded_expected(received: u64, chunk: u64, expected: u64) -> bool {
    expected > 0 && received.saturating_add(chunk) > expected
}

#[cfg(test)]
#[path = "updater_guard_tests.rs"]
mod tests;
