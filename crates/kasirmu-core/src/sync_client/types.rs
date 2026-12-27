//! Bounded sync response readers (ADR sync-auth-hardening P1/P4).
//!
//! The pure wire vocabulary (outcomes, errors, caps, classification)
//! lives in `foundation::sync_wire`; this module keeps only the
//! reqwest-bound readers.
//!
//! `PushOutcome` is defined once in `foundation::sync_wire`;
//! `platform_sync::transport` and `kasirmu_core::sync_client` both
//! re-export that single definition.
//!
//! Invariant: a 401 is SPLIT (`AuthExpired` vs `AuthInvalid`) so a caller can
//! refresh-and-retry exactly once on an expired token, while a genuinely invalid
//! key stays a configuration problem that no refresh may mask. A duplicate-id
//! reason is NOT a rejection: ids are client-generated once at enqueue, so the
//! server already holding one means this item was pushed before.

use serde::Deserialize;

use foundation::sync_wire::{
    PushOutcome, SYNC_ERROR_BODY_MAX_BYTES, SyncHttpError, classify_http_status,
};

/// Server response envelope for push.
#[derive(Debug, Deserialize)]
pub(crate) struct PushResponse {
    pub(crate) results: Vec<PushOutcome>,
}

// ── Bounded response bodies ─────────────────────────────────────────
//
// Cap rationale lives with the cap constants in
// `foundation::sync_wire`; the readers below enforce them.
/// Marker appended when an error body is truncated at the cap, so a
/// reader of the diagnostic knows the server sent more.
const TRUNCATED_MARKER: &str = "\n[truncated: error body exceeded cap]";

/// Read a response body as bytes, refusing past `max_bytes`.
///
/// Streaming: chunks are appended only while the running total stays
/// within the cap, and the first chunk that crosses it ends the read
/// (the response is dropped, closing the body) without appending it.
/// `what` names the endpoint in the refusal. The reserve is bounded
/// by the cap and by 1 MiB so a 64 MiB cap never pre-allocates 64 MiB
/// for a small body, and a lying Content-Length cannot inflate it.
pub async fn read_sync_response_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
    what: &str,
) -> Result<Vec<u8>, SyncHttpError> {
    let reserve = resp
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .unwrap_or(0)
        .min(max_bytes)
        .min(1024 * 1024);
    let mut body = Vec::with_capacity(reserve);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > max_bytes {
                    return Err(SyncHttpError::Parse(format!(
                        "{what} response exceeds {max_bytes} byte cap"
                    )));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(body),
            Err(e) => return Err(SyncHttpError::Network(e.to_string())),
        }
    }
}

/// Read a response body as JSON through [`read_sync_response_bytes`]:
/// a body past `max_bytes` is refused before any parse is attempted,
/// so a partial/oversized document can never be half-applied.
pub async fn read_sync_response_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
    what: &str,
) -> Result<T, SyncHttpError> {
    let body = read_sync_response_bytes(resp, max_bytes, what).await?;
    serde_json::from_slice(&body).map_err(|e| SyncHttpError::Parse(e.to_string()))
}

/// Take at most `max_bytes` of an error body as text, for classification
/// and diagnostics. Unlike a success body, an error body is truncated
/// rather than refused: the structured error code sits at the start of
/// every producer's body, so the capped prefix still classifies
/// 401/403/426 correctly while memory stays bounded, and reading stops
/// at the cap instead of draining a bomb to EOF. A mid-body read
/// failure returns what arrived — classification on a prefix beats the
/// empty string the old `text().unwrap_or_default()` produced.
pub async fn take_sync_error_text(mut resp: reqwest::Response, max_bytes: usize) -> String {
    let mut body: Vec<u8> = Vec::new();
    let mut truncated = false;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let room = max_bytes.saturating_sub(body.len());
                if chunk.len() > room {
                    body.extend_from_slice(&chunk[..room]);
                    truncated = true;
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    let mut text = String::from_utf8_lossy(&body).into_owned();
    if truncated {
        text.push_str(TRUNCATED_MARKER);
    }
    text
}

/// Consume a non-2xx response into its classified transport error.
///
/// Reads the body once, capped at [`SYNC_ERROR_BODY_MAX_BYTES`] (a
/// hostile error body must not buffer unboundedly), and delegates to
/// [`classify_http_status`]. Five call sites spelled the same four lines by hand.
pub(crate) async fn ensure_http_success(
    resp: reqwest::Response,
) -> Result<reqwest::Response, SyncHttpError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status();
    let body = take_sync_error_text(resp, SYNC_ERROR_BODY_MAX_BYTES).await;
    Err(classify_http_status(status.as_u16(), &body))
}
