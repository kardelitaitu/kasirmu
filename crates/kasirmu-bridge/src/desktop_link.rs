//! Device-link orchestration (ADR #54 §2.5): bind, start, redirect, consume.
//!
//! The app cannot receive Google's redirect itself — embedded webviews are prohibited and
//! a custom URI scheme is unsupported on Android — so it opens the system browser and
//! waits on a loopback port: bind, hand the shell a redirect URI, then accept until a
//! request actually carries the code or the failure reason.
//!
//! The loopback listener itself lives in `platform_core::desktop_link`
//! (std-only platform infrastructure, moved 2026-12-27); it is
//! re-exported here so `kasirmu_bridge::desktop_link::{LoopbackListener,
//! LinkCallback, BrowserHandoff}` and the mounted tests resolve
//! unchanged. This module keeps `link_device`, which couples the
//! listener to the core desktop-link client and `BridgeError`. The
//! token-shaped reason shown to the user comes from
//! `foundation::desktop_link::shown_reason`.
//!
//! Key items: [`LoopbackListener`](crate::desktop_link::LoopbackListener) and [`LinkCallback`](crate::desktop_link::LinkCallback).
//! The pure consume/retry policy and the callback verdict live in
//! `foundation::desktop_link`; this module keeps the doors and the
//! consume orchestration, mapping every refusal onto the exact
//! `BridgeError` arm it carried before the moves.
//!
//! Invariants: the query is parsed and never reflected (the failure sentence is chosen from a
//! fixed list of the server's own reason tokens, so a crafted `link_error` cannot inject markup
//! into the browser), a request carrying neither parameter — the favicon fetch a browser
//! makes right after the redirect — is answered and ignored rather than ending the wait, and
//! a code or reason is accepted only with this flow's state echoed back by the licence
//! server: any local process can find the ephemeral port, so a callback carrying a foreign
//! or missing state is refused and the wait continues.

use std::time::Duration;

#[cfg(test)]
use std::net::SocketAddr;

use crate::error::BridgeError;

// The consume/retry policy is foundation's pure projection; the
// listener, callback shape and handoff are platform_core's. The
// foundation `LinkCallback` is a distinct type, converted to only
// inside `callback_code` below; `shown_reason` is named by the tests.
#[cfg(test)]
use foundation::desktop_link::shown_reason;
use foundation::desktop_link::{CONSUME_MAX_ATTEMPTS, consume_retry_delay, consume_settle_delay};

pub use platform_core::desktop_link::{
    BrowserHandoff, LinkCallback, LoopbackError, LoopbackListener,
};

#[cfg(test)]
pub(crate) use platform_core::desktop_link::{
    AcceptStep, MAX_CONCURRENT_CALLBACK_CONNECTIONS, MAX_REQUEST_LINE_BYTES, accept_step,
    bound_port, callback_deadline, constant_time_eq, decode_component, failure_page,
    failure_sentences, is_transient_accept_error, listener_setup, parse_callback_target, serve,
    serve_with, success_page, write_response,
};

/// The code a completed callback carried, or the refusal sentence
/// the wizard explains. The platform listener's callback shape is
/// converted to foundation's so the verdict — a code passes, a
/// failure reason refuses naming only the shown token, never a code
/// to spend — stays foundation policy; the door maps the sentence
/// onto `BridgeError::Invalid` unchanged.
fn callback_code(outcome: LinkCallback) -> Result<String, String> {
    let outcome = match outcome {
        LinkCallback::Code(code) => foundation::desktop_link::LinkCallback::Code(code),
        LinkCallback::Error(reason) => foundation::desktop_link::LinkCallback::Error(reason),
    };
    foundation::desktop_link::callback_code(outcome)
}

/// Awaits the blocking callback wait, mapping a panicked or
/// cancelled wait task to the flow's `Internal` fault. Split out
/// so the join-failure arm is reachable in a test: the wait
/// itself does not panic on a healthy listener, and a dead wait
/// task must refuse the flow rather than hang or fabricate a
/// callback.
async fn await_callback(
    handle: tokio::task::JoinHandle<Result<LinkCallback, BridgeError>>,
) -> Result<LinkCallback, BridgeError> {
    handle
        .await
        .map_err(|e| BridgeError::Internal(format!("loopback task failed: {e}")))?
}

/// Parks the blocking callback wait on the blocking pool with the
/// caller's timeout, so the caller's runtime stays free while the
/// browser round-trips.
fn spawn_callback_wait(
    listener: LoopbackListener,
    timeout: Duration,
) -> tokio::task::JoinHandle<Result<LinkCallback, BridgeError>> {
    tokio::task::spawn_blocking(move || {
        listener
            .wait_for_callback(timeout)
            .map_err(BridgeError::from)
    })
}

/// Exchanges the callback's code for the linked account, retrying
/// transport failures: on mobile the OS network policy may take a
/// moment to restore outbound socket permissions after the browser
/// round-trip, so a first failure is not yet a verdict. A
/// validation refusal is terminal — the spent code is not
/// presented again.
async fn consume_after_callback(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    code: &str,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, BridgeError> {
    use kasirmu_core::desktop_link::consume_desktop_link;

    // Give the operating system a moment to transition the app window back to the
    // foreground and unfreeze network egress before calling consume.
    tokio::time::sleep(consume_settle_delay()).await;

    // Retry on transport/network errors (attempt count and spacing are
    // foundation policy), because on mobile the OS network policy may
    // take a moment to restore outbound socket permissions.
    let mut last_err = None;
    for attempt in 0..CONSUME_MAX_ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(consume_retry_delay(attempt)).await;
        }
        match consume_desktop_link(base_url, api_key, machine_id, code).await {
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
    // INVARIANT: the loop above iterates 0..CONSUME_MAX_ATTEMPTS (non-zero), so its
    // body runs at least once and always
    // either returns Ok or returns early on Validation — every remaining path assigns to
    // last_err. The Option is therefore Some here; the expect documents that, and cannot
    // fire. (ADR #33 requires the invariant be stated, not merely true.)
    Err(BridgeError::from(last_err.expect(
        "the consume loop always assigns last_err before falling through",
    )))
}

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
    use kasirmu_core::desktop_link::generate_link_state;

    let state = generate_link_state();
    let listener = LoopbackListener::bind_with_handoff(handoff, &state).map_err(BridgeError::from);
    link_device_with_listener(
        base_url, api_key, machine_id, timeout, open, state, listener,
    )
    .await
}

/// [`link_device`] with the bind result supplied, so the
/// bind-failure arm is reachable in a test: the generated state
/// is never empty and an ephemeral loopback bind does not fail
/// on demand, and a failed bind must refuse before the flow is
/// recorded server-side or a browser is opened onto a redirect
/// URI nothing is listening on.
#[allow(clippy::too_many_arguments)]
async fn link_device_with_listener<F, Fut>(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    timeout: std::time::Duration,
    open: F,
    state: String,
    listener: Result<LoopbackListener, BridgeError>,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, BridgeError>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), BridgeError>>,
{
    use kasirmu_core::desktop_link::{generate_pkce, start_desktop_link};

    let listener = listener?;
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
    let outcome = await_callback(spawn_callback_wait(listener, timeout)).await?;
    let code = callback_code(outcome).map_err(BridgeError::Invalid)?;
    consume_after_callback(base_url, api_key, machine_id, &code).await
}
#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
