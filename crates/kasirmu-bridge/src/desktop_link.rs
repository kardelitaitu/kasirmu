//! Device-link orchestration (ADR #54 §2.5): bind, start, redirect, consume.
//!
//! The loopback listener itself lives in `platform_core::desktop_link`
//! (std-only platform infrastructure, moved 2026-12-27); it is
//! re-exported here so `kasirmu_bridge::desktop_link::{LoopbackListener,
//! LinkCallback, BrowserHandoff}` and the mounted tests resolve
//! unchanged. This module keeps `link_device`, which couples the
//! listener to the core desktop-link client and `BridgeError`.

use std::time::Duration;

use crate::error::BridgeError;

pub use platform_core::desktop_link::{
    BrowserHandoff, LinkCallback, LoopbackError, LoopbackListener,
};

#[cfg(test)]
pub(crate) use platform_core::desktop_link::{
    MAX_CONCURRENT_CALLBACK_CONNECTIONS, MAX_REQUEST_LINE_BYTES, callback_deadline,
    constant_time_eq, decode_component, failure_page, failure_sentences, is_transient_accept_error,
    parse_callback_target, serve, success_page, write_response,
};

/// Runs one device link from bind to linked account.
///
/// `open` receives the consent URL and is responsible for launching the browser; injecting
/// it is what keeps this function free of any UI toolkit, and lets a test drive the whole
/// flow — bind, PKCE, start, redirect, consume — without a window or a real browser. It is
/// async because every real opener is (the Tauri plugin is), and wrapping that in a
/// blocking call would park the very runtime the command runs on.
///
/// `handoff` shapes the page the browser is left on. It cannot be inferred here: the bridge is
/// headless, so only the shell knows whether it registered a URL scheme the tab can aim at.
/// Passing [`BrowserHandoff::DeepLink`] from a shell that registers none is how this flow
/// produced "Safari cannot open the page because the address is invalid" on macOS while the
/// device behind it had linked successfully.
///
/// A failure the server reports through the redirect (`link_error`) becomes
/// [`BridgeError::Invalid`] so the wizard can explain it; a transport failure or a silent
/// browser stays [`BridgeError::Internal`].
pub async fn link_device<F, Fut>(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    timeout: std::time::Duration,
    handoff: BrowserHandoff,
    open: F,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, BridgeError>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), BridgeError>>,
{
    use kasirmu_core::desktop_link::{
        consume_desktop_link, generate_link_state, generate_pkce, start_desktop_link,
    };

    let state = generate_link_state();
    let listener = LoopbackListener::bind_with_handoff(handoff, &state)?;
    let redirect_uri = listener.redirect_uri();
    let pkce = generate_pkce();

    let authorize_url = start_desktop_link(
        base_url,
        api_key,
        machine_id,
        &state,
        &pkce.verifier,
        &redirect_uri,
    )
    .await?;

    // Open only after the flow is recorded server-side: a browser that arrives before the
    // pending state exists has nothing to complete.
    open(authorize_url).await?;

    // The wait blocks; parking it keeps the caller's runtime free.
    let outcome = tokio::task::spawn_blocking(move || listener.wait_for_callback(timeout))
        .await
        .map_err(|e| BridgeError::Internal(format!("loopback task failed: {e}")))??;

    let code = match outcome {
        LinkCallback::Code(code) => code,
        LinkCallback::Error(reason) => {
            // The reason vocabulary is the server's own tokens; the
            // value on the wire is whatever arrived. Echo only a
            // token-shaped reason — anything else (newlines, markup,
            // a forged log line) is reported as unknown, keeping the
            // module invariant that the query is never reflected.
            let shown = if !reason.is_empty()
                && reason.len() <= 64
                && reason
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                reason.as_str()
            } else {
                "unknown"
            };
            return Err(BridgeError::Invalid(format!(
                "the sign-in was not completed ({shown})"
            )));
        }
    };
    // Give the operating system a moment to transition the app window back to the
    // foreground and unfreeze network egress before calling consume.
    tokio::time::sleep(Duration::from_millis(600)).await;

    // Retry consume_desktop_link up to 4 times on transport/network errors, because on
    // mobile the OS network policy may take a moment to restore outbound socket permissions.
    let mut last_err = None;
    for attempt in 0..4 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(600 * attempt as u64)).await;
        }
        match consume_desktop_link(base_url, api_key, machine_id, &code).await {
            Ok(account) => return Ok(account),
            Err(e) => {
                if matches!(e, kasirmu_core::error::CoreError::Validation { .. }) {
                    return Err(BridgeError::from(e));
                }
                tracing::warn!(
                    "consume_desktop_link attempt {} failed: {:?}",
                    attempt + 1,
                    e
                );
                last_err = Some(e);
            }
        }
    }
    // INVARIANT: the loop above iterates 0..4, so its body runs at least once and always
    // either returns Ok or returns early on Validation — every remaining path assigns to
    // last_err. The Option is therefore Some here; the expect documents that, and cannot
    // fire. (ADR #33 requires the invariant be stated, not merely true.)
    Err(BridgeError::from(last_err.expect(
        "the 0..4 loop always assigns last_err before falling through",
    )))
}

#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
