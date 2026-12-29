//! Named API key authentication (ADR-87 D4/D5, sub-slice 4B).
//!
//! A bearer token with the `kasir_` prefix is a named, long-lived API
//! key, branched on prefix BEFORE JWT validation (D4). This module is
//! the combined auth door: key-shaped bearers go to the embedder's
//! [`ApiKeyVerifier`] (the desktop local API implements it over the
//! global DB's key store); every other request delegates unchanged to
//! the JWT middleware in [`crate::auth`], so token behaviour —
//! taxonomy, revocation, lifetime caps — is byte-identical to before.
//!
//! A mount with no verifier configured (cloud server, standalone
//! door) refuses `kasir_` bearers as `invalid_token`: keys are a
//! local-mount credential and must never become a cloud one by
//! accident of a shared router.
//!
//! Verified keys synthesize the same [`ApiTokenClaims`] the scope
//! gates already consume — permissions always `Some(list)`, never
//! legacy `None`, never a `terminal_id`, never a tenant — so one
//! scope vocabulary serves both credential types. There is no
//! positive auth cache: the verifier is consulted on every request,
//! so revocation lands on the next request (D4).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::auth::{ApiTokenClaims, AuthState};

/// Bearer prefix that branches key auth before JWT validation.
pub const KEY_PREFIX: &str = "kasir_";

/// Whether `presented` has the exact key shape: `kasir_` plus 64
/// lowercase hex characters (32 CSPRNG bytes). Shape only — a
/// well-shaped string can still be unknown, revoked, or expired;
/// that is the verifier's answer. Mirrors the key store's shape
/// check in `kasirmu-local-api`, which this crate cannot depend on.
#[must_use]
pub fn looks_like_api_key(presented: &str) -> bool {
    presented.len() == KEY_PREFIX.len() + 64
        && presented.starts_with(KEY_PREFIX)
        && presented[KEY_PREFIX.len()..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A verified key: everything claims synthesis needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedApiKey {
    /// Key id; write-audit events carry this, not only the name (D5).
    pub key_id: String,
    /// Display label; becomes the claims `sub`.
    pub name: String,
    /// Granted permission keys (mint-allowlist validated by the store).
    pub permissions: Vec<String>,
}

/// The distinct outcomes of presenting a key. `WrongStore` is kept
/// distinct internally (logging, tests) but answers the same
/// `invalid_token` as `Unknown` on the wire — which store a key
/// belongs to is not an oracle this surface offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiKeyOutcome {
    /// Live key bound to the served store; synthesize claims.
    Valid(VerifiedApiKey),
    /// No such key.
    Unknown,
    /// The key exists and was revoked.
    Revoked,
    /// The key exists, is not revoked, and its expiry has passed.
    Expired,
    /// The key exists but is bound to a different store than the one
    /// served (or the served store is unknown): fail closed.
    WrongStore,
}

/// Embedder-provided key verification. Implementations do blocking
/// store I/O; the middleware calls both methods on a blocking thread,
/// never on the async request path. A store failure must fail closed
/// (return [`ApiKeyOutcome::Unknown`]), never grant.
pub trait ApiKeyVerifier: Send + Sync + 'static {
    /// Verify `presented` against the store this mount serves.
    /// `served_store_id: None` means the mount does not know which
    /// store it serves — every key is then `WrongStore` (fail closed).
    fn verify(&self, presented: &str, served_store_id: Option<&str>) -> ApiKeyOutcome;

    /// Record use of a verified key (`last_used_at`, throttled by the
    /// store). Called off the request path after a `Valid` verify;
    /// failure must never fail the request, so this returns nothing.
    fn touch(&self, key_id: &str);
}

/// Key-auth configuration for one router mount: the verifier plus
/// the store this mount serves (the binding every key is checked
/// against, fail-closed).
#[derive(Clone)]
pub struct ApiKeyAuth {
    /// The key verifier (global-DB key store on the local mount).
    pub verifier: Arc<dyn ApiKeyVerifier>,
    /// Store served by this mount; `None` refuses every key.
    pub served_store_id: Option<String>,
}

/// Request-extension marker naming the API key that authenticated
/// this request. The write-audit middleware reads it to populate
/// `ApiWriteEvent.key_id` (D5); JWT requests carry no marker.
#[derive(Debug, Clone)]
pub struct ApiKeyMarker {
    /// The verified key's id.
    pub key_id: String,
}

/// Combined middleware state: the JWT door's state plus optional
/// key auth. `None` keys = JWT-only mount (cloud, standalone).
#[derive(Clone)]
pub struct CombinedAuthState {
    /// JWT signing-secret state, delegated to unchanged.
    pub jwt: AuthState,
    /// Key auth when this mount accepts named API keys.
    pub keys: Option<ApiKeyAuth>,
}

/// Synthesize claims for a verified key at `now` (epoch seconds).
///
/// `exp` is `now + 1h`: the claims live for this one request only —
/// the verifier has already checked the key's real expiry (which may
/// be never) — and a sane bounded value keeps any downstream
/// lifetime logic from treating the credential as immortal, without
/// tripping the JWT lifetime caps (those run in token validation,
/// which keys never pass through).
#[must_use]
pub fn synthesize_claims(verified: &VerifiedApiKey, now: usize) -> ApiTokenClaims {
    ApiTokenClaims {
        sub: verified.name.clone(),
        jti: verified.key_id.clone(),
        exp: now + 3600,
        iat: now,
        tenant_id: None,
        terminal_id: None,
        permissions: Some(verified.permissions.clone()),
    }
}

/// Structured 401 matching the JWT door's taxonomy shape
/// (`{"error": code}` + `WWW-Authenticate: Bearer`).
fn unauthorized(error_code: &'static str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        axum::Json(serde_json::json!({ "error": error_code })),
    )
        .into_response()
}

/// The combined auth middleware replacing the JWT-only layer
/// registration in the router.
///
/// Branch rule: an `Authorization: Bearer kasir_…` header is a key
/// presentation — verified here, or refused `invalid_token` when the
/// mount has no verifier or the shape is malformed. Everything else
/// (JWTs, missing/malformed headers) delegates to
/// [`crate::auth::auth_middleware_with_state`] unchanged, so the
/// `missing_token` / `token_expired` / `token_revoked` taxonomy and
/// the revocation check stay owned by the JWT door.
#[allow(clippy::result_large_err)]
pub async fn combined_auth_middleware(
    State(state): State<CombinedAuthState>,
    mut req: Request,
    next: Next,
) -> Result<Response, Response> {
    let presented = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|token| token.starts_with(KEY_PREFIX))
        .map(str::to_string);
    let Some(presented) = presented else {
        return crate::auth::auth_middleware_with_state(State(state.jwt), req, next).await;
    };

    let Some(keys) = state.keys else {
        // JWT-only mount: a key is not a credential here.
        return Err(unauthorized("invalid_token"));
    };
    if !looks_like_api_key(&presented) {
        return Err(unauthorized("invalid_token"));
    }

    // Store I/O off the async path; a panicked/failed verify task
    // fails closed as an unknown key.
    let verifier = keys.verifier.clone();
    let served_store_id = keys.served_store_id.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        verifier.verify(&presented, served_store_id.as_deref())
    })
    .await
    .unwrap_or(ApiKeyOutcome::Unknown);

    let verified = match outcome {
        ApiKeyOutcome::Valid(verified) => verified,
        ApiKeyOutcome::Revoked => return Err(unauthorized("token_revoked")),
        ApiKeyOutcome::Expired => return Err(unauthorized("token_expired")),
        // Unknown and WrongStore answer identically: no oracle for
        // which store a key belongs to, or whether it exists at all.
        ApiKeyOutcome::Unknown | ApiKeyOutcome::WrongStore => {
            return Err(unauthorized("invalid_token"));
        }
    };

    let now = usize::try_from(chrono::Utc::now().timestamp()).unwrap_or(0);
    req.extensions_mut().insert(ApiKeyMarker {
        key_id: verified.key_id.clone(),
    });
    req.extensions_mut()
        .insert(synthesize_claims(&verified, now));

    // last_used touch: throttled inside the store, spawned off the
    // request path, failure never fails the request (D4).
    let verifier = keys.verifier.clone();
    let key_id = verified.key_id.clone();
    tokio::task::spawn_blocking(move || verifier.touch(&key_id));

    Ok(next.run(req).await)
}

#[cfg(test)]
#[path = "api_key_auth_tests.rs"]
mod tests;
