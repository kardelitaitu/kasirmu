//! JSON Web Token generation and validation for the kasir.mu OpenAPI.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-api slice A: auth deep read; API-1 FIXED 25-07-26)
crate: kasirmu-api | status: SAFE | lint: CLEAN
findings: (API-2 BOTH HALVES LANDED 25-07-26, marker corrected 2026-10-04: constant-time admin-key compare lives in crates/kasirmu-api/src/routes/tokens.rs:101 `admin_key_authorised` — HMAC-SHA256 digests under a fixed domain key with subtle-backed verify_slice, pinned by 4 unit tests in routes/tokens_tests.rs; the decrypted-GET tradeoff is documented at crates/kasirmu-api/src/routes/settings.rs:204 '# API-2 security note (decrypted SMTP password)'. The 'API-2 INFO unchanged' phrasing below was superseded.) API-1 FIXED — serve() now refuses to boot when OZ_PRODUCTION=1 and OZ_API_SECRET (or OZ_ADMIN_KEY) is missing (validate_production_secrets, mirroring the cloud-server boot gate), so the hard-coded dev JWT signing secret is unreachable in production; the dev fallback itself remains for zero-config dev startup with a one-time loud eprintln warning (warn_dev_fallback_once); signing_secret_for_tests() exposes the resolved secret for tests. API-2 INFO unchanged — 60s JWT validation cache means an expired token passes up to 60s past exp (documented tradeoff, bounded cache); structured 401 taxonomy per P4 with WWW-Authenticate; exp validated, HS256-only validation default (no alg confusion)
next: none | perf: N/A (both API-2 halves landed — see note)
*/
//!
//! Tokens are signed with HS256 and carry an `exp` (expiration) claim.
//! The signing secret is loaded from the `OZ_API_SECRET` env var at
//! startup. Every request to a protected route must include an
//! `Authorization: Bearer <token>` header.
//!
//! Token generation via `POST /api/v1/tokens` returns the JWT string
//! and the expiry timestamp. A token's life is bounded by TWO things: its
//! `exp` claim (see the lifetime caps below) and the server-side revocation
//! record in [`crate::revocation`], which the bearer-token step consults on
//! every authenticated request. Neither alone ends a token.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use axum::{
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{Duration, Utc};
use foundation::time_verdict::{Boundary, deadline_verdict};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

const DEFAULT_EXPIRY_HOURS: i64 = 24;

/// How far ahead of the validator a token's `iat` may claim to be
/// minted, in seconds. Mint and validate can run on different fleet
/// machines, so a few seconds of clock skew is legitimate; anything
/// beyond this is a pre-minted credential whose `exp - iat` lifetime
/// looks bounded while its life from today is not, and whose future
/// `iat` would also survive every revocation cutoff.
const MAX_IAT_FUTURE_SKEW_SECS: u64 = 60;

/// Longest lifetime a WEB / dashboard / script token may have, in hours (one day).
///
/// M3, 2026-12-26: this used to be 8760 (a year) and it was the ONLY bound on
/// a leaked credential, because there was no revocation path at all. A web
/// token is presented from an online context by definition (a dashboard, a
/// script, a browser session), so it can be re-minted whenever it lapses:
/// one business day is the honest bound, and every hour beyond it buys an
/// attacker nothing but a longer window on the same credential.
pub const MAX_WEB_TOKEN_HOURS: i64 = 24;

/// Longest lifetime a TERMINAL / device token may have, in hours (7 days).
///
/// A tablet is offline-first: it keeps selling on its local database while the
/// sync token ages, and it can only re-mint when it next reaches the cloud. A
/// realistic gap is a weekend plus public holidays, so anything shorter than
/// about 72 h strands devices; one week covers the longest plausible offline
/// window while keeping a leaked device token dead within seven days. The
/// revocation record in [`crate::revocation`] is the mechanism for cutting
/// that window short deliberately.
pub const MAX_TERMINAL_TOKEN_HOURS: i64 = 7 * 24;

/// Ceiling for a web token, kept under its C14 name.
///
/// This is the value the mint funnel and `kasirmu-local-api`'s operator door
/// both clamp to (C14: one ceiling, defined once, so the two doors cannot
/// disagree). Terminal-scoped tokens are capped separately by
/// [`MAX_TERMINAL_TOKEN_HOURS`].
pub const MAX_TOKEN_HOURS: i64 = MAX_WEB_TOKEN_HOURS;

/// The longest lifetime, in hours, a token of this class may be minted with.
///
/// Classification is by `terminal_id`: a token minted for a registered device
/// survives an offline window, everything else is a web token and dies within
/// a business day. Used by BOTH the mint funnel and validation, so a token that
/// was minted under an older ceiling cannot outlive the current one.
pub fn max_lifetime_hours(terminal_id: Option<&str>) -> i64 {
    match terminal_id {
        Some(_) => MAX_TERMINAL_TOKEN_HOURS,
        None => MAX_WEB_TOKEN_HOURS,
    }
}

/// JWT validation cache: (resolved secret, token) → (claims, cached_at).
/// Reduces CPU by skipping HMAC + base64 decode on repeat requests.
/// TTL is 60 seconds — short enough that expired tokens are caught
/// quickly, long enough to eliminate redundant crypto on hot paths.
/// The secret is part of the key so a server configured with one secret
/// can never serve a cached validation result produced under another
/// (relevant now that the desktop app signs with a per-install secret
/// while tests/dev may use the fallback constant in the same process).
const JWT_CACHE_TTL_SECS: u64 = 60;

/// Maximum entries cached per signing secret before incremental eviction.
const MAX_CACHE_ENTRIES_PER_SECRET: usize = 1000;

/// Cache entry: validated claims + timestamp of validation.
#[derive(Clone)]
pub(crate) struct JwtCacheEntry {
    pub(crate) claims: ApiTokenClaims,
    pub(crate) cached_at: Instant,
}

#[derive(Default)]
pub(crate) struct SecretCache {
    tokens: HashMap<Arc<str>, JwtCacheEntry>,
    order: VecDeque<(Arc<str>, Instant)>,
}

impl SecretCache {
    pub(crate) fn get(&self, token: &str) -> Option<&JwtCacheEntry> {
        self.tokens.get(token)
    }

    pub(crate) fn insert(&mut self, token: &str, claims: ApiTokenClaims, cached_at: Instant) {
        // Incremental eviction (O-L06): evict expired entries from the front of the queue
        // rather than doing an O(n) full sweep across the entire table.
        while let Some((_, at)) = self.order.front() {
            if deadline_verdict(
                at.elapsed().as_secs(),
                JWT_CACHE_TTL_SECS,
                Boundary::Exclusive,
            )
            .is_live()
            {
                break;
            }
            if let Some((old_token, old_at)) = self.order.pop_front()
                && let Some(entry) = self.tokens.get(&old_token)
                && entry.cached_at == old_at
            {
                self.tokens.remove(&old_token);
            }
        }

        // Keep cache bounded to MAX_CACHE_ENTRIES_PER_SECRET.
        if self.tokens.len() >= MAX_CACHE_ENTRIES_PER_SECRET
            && let Some((old_token, old_at)) = self.order.pop_front()
            && let Some(entry) = self.tokens.get(&old_token)
            && entry.cached_at == old_at
        {
            self.tokens.remove(&old_token);
        }

        let token_arc: Arc<str> = Arc::from(token);
        self.tokens
            .insert(Arc::clone(&token_arc), JwtCacheEntry { claims, cached_at });
        self.order.push_back((token_arc, cached_at));
    }

    #[cfg(test)]
    pub(crate) fn remove(&mut self, token: &str) -> bool {
        self.tokens.remove(token).is_some()
    }
}

/// In-memory JWT validation cache (O-L06: `Arc<str>` keys partitioned by secret,
/// avoiding 2 String allocations per request lookup).
#[derive(Default)]
pub(crate) struct JwtCache {
    by_secret: HashMap<Arc<str>, SecretCache>,
}

impl JwtCache {
    pub(crate) fn get(&self, secret: &str, token: &str) -> Option<&JwtCacheEntry> {
        self.by_secret.get(secret).and_then(|sc| sc.get(token))
    }

    pub(crate) fn insert(
        &mut self,
        secret: &str,
        token: &str,
        claims: ApiTokenClaims,
        cached_at: Instant,
    ) {
        if let Some(sc) = self.by_secret.get_mut(secret) {
            sc.insert(token, claims, cached_at);
        } else {
            let mut sc = SecretCache::default();
            sc.insert(token, claims, cached_at);
            self.by_secret.insert(Arc::from(secret), sc);
        }
    }

    #[cfg(test)]
    pub(crate) fn remove(&mut self, secret: &str, token: &str) -> bool {
        if let Some(sc) = self.by_secret.get_mut(secret) {
            sc.remove(token)
        } else {
            false
        }
    }
}

pub(crate) static JWT_CACHE: LazyLock<RwLock<JwtCache>> =
    LazyLock::new(|| RwLock::new(JwtCache::default()));

/// Longest `jti` the revoke door will name. Validation refuses a
/// longer one: a token the denylist cannot name is individually
/// unrevocable, killable only by a cutoff that ends its siblings.
pub(crate) const MAX_JTI_LEN: usize = 128;

/// The payload embedded in every API token.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ApiTokenClaims {
    /// Standard JWT subject — a human-readable label for this token.
    pub sub: String,
    /// Token identifier (UUID v4).
    pub jti: String,
    /// Standard JWT expiry (epoch seconds).
    pub exp: usize,
    /// When the token was issued (epoch seconds).
    pub iat: usize,
    /// Tenant / store ID for multi-tenant cloud isolation.
    /// `None` for single-store deployments (backward compatible).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,

    /// Registered terminal that minted this token (ADR sync-auth-hardening
    /// P3). `None` for admin-minted or legacy tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_id: Option<String>,

    /// Read-tier permission keys (spec 0047 Part B). `None` = legacy
    /// full-read — every GET is allowed, byte-compatible with tokens
    /// minted before this field existed. When present, GETs are gated
    /// through the registry (`has_permission`) with a 403 on denial.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Vec<String>>,
}

/// Response body returned when a new token is created.
#[derive(Serialize, specta::Type)]
pub struct TokenResponse {
    /// The signed JWT string. Pass this as `Authorization: Bearer <token>`.
    pub token: String,
    /// ISO-8601 expiry timestamp for display.
    pub expires_at: String,
    /// Token identifier (same as `jti` in claims).
    pub token_id: String,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenResponse")
            .field("token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("token_id", &self.token_id)
            .finish()
    }
}

/// Hard-coded development fallback secret (API-1).
///
/// Only reachable when `OZ_API_SECRET` is unset/empty AND `OZ_PRODUCTION`
/// is not enabled — `serve()` refuses to boot in production without a real
/// secret, so a known-constant forgery path cannot exist on a production
/// deployment.
const DEV_FALLBACK_SECRET: &str = "oz-pos-dev-secret-change-in-production";
const OZ_API_SECRET_ENV: &str = "OZ_API_SECRET";

/// Warn once when the dev fallback secret is in use (API-1).
///
/// MSL-24: routed through `tracing` rather than `eprintln!`, for the reason the
/// sibling warning in `routes/tokens.rs` states — the server's subscriber writes
/// to stdout, which the container log captures, and a security warning that only
/// reaches stderr is not in the log an operator monitors. This one matters most:
/// it says every token is forgeable by anyone who knows the constant.
fn warn_dev_fallback_once() {
    static DEV_FALLBACK_WARNED: std::sync::Once = std::sync::Once::new();
    DEV_FALLBACK_WARNED.call_once(|| {
        tracing::warn!(
            "OZ_API_SECRET is not set — using the hard-coded dev signing secret. \
             Tokens are forgeable by anyone who knows the constant. Set OZ_API_SECRET \
             (required when OZ_PRODUCTION=1)."
        );
    });
}

/// Load the signing secret from the environment.
///
/// Falls back to a hard-coded dev secret if `OZ_API_SECRET` is unset,
/// so the server starts in development without extra config. A loud
/// one-time warning is printed when the fallback is used. Production
/// deployments MUST set `OZ_API_SECRET` — `serve()` refuses to start
/// when `OZ_PRODUCTION=1` and the secret is missing, so this fallback
/// is unreachable in production.
pub(crate) fn signing_secret(provided: Option<&str>) -> String {
    match provided
        .filter(|s| !s.is_empty())
        .map(|s| s.to_owned())
        .or_else(|| std::env::var(OZ_API_SECRET_ENV).ok())
        .filter(|s| !s.is_empty())
    {
        Some(secret) => secret,
        None => {
            warn_dev_fallback_once();
            DEV_FALLBACK_SECRET.to_owned()
        }
    }
}

/// Expose the resolved signing secret for tests/ops introspection.
///
/// `signing_secret` is crate-private (implementation detail of mint/validate,
/// and the partition key of the revocation record); this `#[doc(hidden)]`
/// wrapper lets tests assert the dev-fallback constant without widening the
/// real API surface.
#[doc(hidden)]
pub fn signing_secret_for_tests() -> String {
    signing_secret(None)
}

/// Generate a new signed JWT with the given subject label, optionally
/// scoped to a tenant.
///
/// The token expires after `expiry_hours` (default 24). Returns the
/// signed token string and its expiry timestamp.
///
/// # Errors
///
/// Returns an error if the JWT encoding fails (extremely rare; requires
/// a malformed key or a serialization bug).
pub fn create_token(
    subject: &str,
    expiry_hours: Option<i64>,
    tenant_id: Option<&str>,
    secret: Option<&str>,
) -> Result<TokenResponse, jsonwebtoken::errors::Error> {
    create_token_scoped(subject, expiry_hours, tenant_id, None, secret)
}

/// Mint a token scoped to a registered terminal (ADR sync-auth-hardening
/// P3). `terminal_id` is embedded in the claims so the server knows which
/// device the token belongs to.
pub fn create_token_scoped(
    subject: &str,
    expiry_hours: Option<i64>,
    tenant_id: Option<&str>,
    terminal_id: Option<&str>,
    secret: Option<&str>,
) -> Result<TokenResponse, jsonwebtoken::errors::Error> {
    create_token_full(subject, expiry_hours, tenant_id, terminal_id, None, secret)
}

/// Mint a token with optional read-tier permissions (spec 0047 Part B).
///
/// `expiry_hours` is clamped by token class: terminal-scoped mints to
/// [`MAX_TERMINAL_TOKEN_HOURS`], everything else to [`MAX_WEB_TOKEN_HOURS`].
/// The default is `DEFAULT_EXPIRY_HOURS` when it is `None` (C14).
///
/// `permissions` is a list of registry keys that narrow the token's GET
/// surface: when `Some`, reads are gated through `has_permission` and a
/// denied key yields 403. `None` preserves the legacy full-read contract
/// (byte-compatible with pre-tier tokens — the claim is skipped entirely).
///
/// # Errors
///
/// Returns an error if the JWT encoding fails (extremely rare; requires
/// a malformed key or a serialization bug).
pub fn create_token_full(
    subject: &str,
    expiry_hours: Option<i64>,
    tenant_id: Option<&str>,
    terminal_id: Option<&str>,
    permissions: Option<&[String]>,
    secret: Option<&str>,
) -> Result<TokenResponse, jsonwebtoken::errors::Error> {
    // C14: the UPPER bound lives here, at the single funnel both mint doors
    // pass through, so a limit applied at one call site (the IPC mint) and
    // forgotten at another (the HTTP route) cannot happen again.
    //
    // Only the ceiling is enforced here, deliberately. A floor would break the
    // legitimate use of this primitive to mint an ALREADY-EXPIRED token, which
    // `expired_token_is_rejected` relies on -- and the floor is not the
    // security property: an over-long token is the risk, a short one is not.
    // That floor stays where it already was, on the operator-facing IPC door.
    //
    // M3: the ceiling is per token CLASS (terminal vs web), and the same
    // classifier is applied at validation, so a caller cannot ask for a
    // device-length token and receive a credential the validator will then
    // treat as a web one.
    let hours = expiry_hours
        .unwrap_or(DEFAULT_EXPIRY_HOURS)
        .min(max_lifetime_hours(terminal_id));
    let now = Utc::now();
    let exp_time = now + Duration::hours(hours);
    let token_id = uuid::Uuid::now_v7().to_string();

    let claims = ApiTokenClaims {
        sub: subject.to_owned(),
        jti: token_id.clone(),
        exp: exp_time.timestamp() as usize,
        iat: now.timestamp() as usize,
        tenant_id: tenant_id.map(|s| s.to_owned()),
        terminal_id: terminal_id.map(|s| s.to_owned()),
        permissions: permissions.map(|p| p.to_vec()),
    };

    let secret = signing_secret(secret);
    let encoding_key = EncodingKey::from_secret(secret.as_bytes())?;
    let token = encode(&Header::default(), &claims, &encoding_key)?;

    Ok(TokenResponse {
        token,
        expires_at: exp_time.to_rfc3339(),
        token_id,
    })
}

/// Validate a JWT and return its claims.
///
/// Returns `Ok(claims)` if the token is valid and not expired.
/// Uses an in-memory cache to skip redundant HMAC + base64 decode
/// on hot paths (saves ~0.005 core at 200+ terminals).
pub async fn validate_token(
    token_str: &str,
) -> Result<ApiTokenClaims, jsonwebtoken::errors::Error> {
    validate_token_with_secret(token_str, None).await
}

/// Validate a JWT against an explicit signing secret.
///
/// `secret` follows the same resolution order as [`signing_secret`]:
/// non-empty provided value → `OZ_API_SECRET` env → dev fallback
/// constant. This is the variant the stateful middleware uses so a
/// server can sign and validate with a per-instance secret (the desktop
/// local API) instead of the process-wide env, without ever touching
/// `std::env::set_var` (UB from async workers — removed in C-2).
pub async fn validate_token_with_secret(
    token_str: &str,
    secret: Option<&str>,
) -> Result<ApiTokenClaims, jsonwebtoken::errors::Error> {
    // Resolve the secret ONCE: it is both the validation key and the partition
    // key of the revocation record, so the two can never disagree about which
    // server a token belongs to. An empty supplied secret resolves exactly the
    // way `None` does (env, then the dev fallback).
    let secret_str = signing_secret(secret);

    // Check cache first (read lock — non-blocking for concurrent readers).
    // O-L06: Zero heap allocations on lookup — queries by (&str, &str).
    //
    // The entry is served only while BOTH hold: the cache entry is younger
    // than the TTL, AND the token itself has not expired. The TTL alone was
    // the cache's only bound until 2026-10-05, which meant a token expiring
    // one second after it was cached kept validating for up to
    // JWT_CACHE_TTL_SECS past its own `exp` — the cache outliving the
    // credential. A cache must never be able to extend a token's life.
    //
    // `exp` is a Unix epoch second count and `Utc::now().timestamp()` is the
    // same clock `jsonwebtoken` compares against, so this reuses the exact
    // comparison the crypto path already makes rather than inventing a
    // second notion of "now".
    let cached_claims = {
        let cache = JWT_CACHE.read().await;
        cache
            .get(&secret_str, token_str)
            .filter(|entry| {
                deadline_verdict(
                    entry.cached_at.elapsed().as_secs(),
                    JWT_CACHE_TTL_SECS,
                    Boundary::Exclusive,
                )
                .is_live()
            })
            .filter(|entry| (entry.claims.exp as i64) > chrono::Utc::now().timestamp())
            .map(|entry| entry.claims.clone())
    };

    let claims = match cached_claims {
        Some(claims) => claims,
        None => {
            // Cache miss or expired — validate the token cryptographically.
            let decoding_key = DecodingKey::from_secret(secret_str.as_bytes())?;
            // Zero leeway, nbf enforced: Validation::default() carries
            // 60s of clock-skew grace and ignores nbf, so a token up to
            // a minute past exp (or before its nbf) validated here even
            // though the cache path above already refused it at exp.
            // Expiry is the credential's death instant, not a suggestion
            // with a grace window.
            let validation = Validation {
                validate_exp: true,
                validate_nbf: true,
                leeway: 0,
                ..Validation::default()
            };
            let claims = decode::<ApiTokenClaims>(token_str, &decoding_key, &validation)?.claims;

            // jsonwebtoken never checks `iat`, so a token issued far in
            // the future (`iat = now + 10y, exp = iat + 24h`) satisfied
            // the lifetime cap below while living a decade from today —
            // and its future `iat` sat past every revocation cutoff, so
            // revoke-all could not kill it either. Refuse a not-yet-issued
            // token as immature (the `nbf` twin), allowing only a small
            // mint-clock skew: mint and validate can be different fleet
            // machines, but skew is seconds, not years. `exp`/`nbf` keep
            // zero leeway above; this bounds only how far ahead of the
            // validator a mint clock may claim to be. Compared in u128
            // so an `iat` past i64::MAX cannot wrap into the past.
            if claims.iat as u128
                > u128::try_from(chrono::Utc::now().timestamp().max(0)).unwrap_or(0)
                    + u128::from(MAX_IAT_FUTURE_SKEW_SECS)
            {
                return Err(jsonwebtoken::errors::Error::from(
                    jsonwebtoken::errors::ErrorKind::ImmatureSignature,
                ));
            }

            // M3: a token minted to outlive its class ceiling is refused even
            // though its signature is valid. That is what retires credentials
            // minted under the old one-year bound at their NEXT request, and it
            // keeps a caller who mints through some future door from obtaining
            // a credential this validator would never have honoured.
            //
            // Classified as an EXPIRY on purpose: the documented client
            // behaviour for `token_expired` is "re-mint", which is exactly the
            // remedy. `invalid_token` would read as a configuration error.
            if exceeds_lifetime_cap(&claims) {
                warn_overlong_token_once(&claims);
                return Err(jsonwebtoken::errors::Error::from(
                    jsonwebtoken::errors::ErrorKind::ExpiredSignature,
                ));
            }

            // Store in cache (write lock — brief). O-L06: Incremental eviction.
            // Over-long tokens are never cached: they are refused above.
            {
                let mut cache = JWT_CACHE.write().await;
                cache.insert(&secret_str, token_str, claims.clone(), Instant::now());
            }
            claims
        }
    };

    // A present-but-invalid identity claim is not a scope. The mint and
    // registration doors refuse blank/padded tenant and terminal ids,
    // so a token carrying one is a legacy (pre-guard) credential or one
    // minted from a stored row written before those guards: a blank
    // tenant passed the tenantless refusal (which judges absence only)
    // and scoped every such token to one shared phantom tenant, while
    // a blank terminal claimed the device lifetime ceiling yet could
    // never be terminal-revoked (that door refuses blank ids).
    // Validation is the one door every surface passes -- including a
    // cached entry, which is why the check sits after the cache read --
    // so it refuses both, as `InvalidToken` rather than an expiry:
    // re-minting through the same broken registration would reproduce
    // the claim; an operator must fix the identity.
    // The `jti` and `sub` are identity claims of the same kind. The
    // revoke door trims its input and refuses blank or over-long
    // ids, so a blank, padded, or over-`MAX_JTI_LEN` `jti` can never
    // be named on the denylist verbatim -- individually unrevocable,
    // killable only by a global/terminal cutoff that also ends every
    // sibling credential. Mint always writes a UUID, so such a claim
    // is legacy or foreign-minter material. A blank `sub` names no
    // actor: it is what the write audit and topology publish record,
    // and the local mint door already defaults a blank label rather
    // than minting one. A label with interior spaces stays legitimate
    // -- `sub` is a human label, not a matched identity -- so only
    // blankness faults there.
    let identity_claim_invalid = claims
        .tenant_id
        .as_deref()
        .is_some_and(|id| foundation::identity::classify_identity(id).is_err())
        || claims
            .terminal_id
            .as_deref()
            .is_some_and(|id| foundation::identity::classify_identity(id).is_err())
        || foundation::identity::classify_identity(&claims.jti).is_err()
        || claims.jti.len() > MAX_JTI_LEN
        || claims.sub.trim().is_empty();
    if identity_claim_invalid {
        return Err(jsonwebtoken::errors::Error::from(
            jsonwebtoken::errors::ErrorKind::InvalidToken,
        ));
    }

    Ok(claims)
}

/// True when a token was minted to live longer than its class ceiling.
///
/// `exp - iat` is the lifetime the MINT chose, so this is independent of how
/// much of it has been used: a validly signed year-long token is refused even
/// while it is still far from expiry.
fn exceeds_lifetime_cap(claims: &ApiTokenClaims) -> bool {
    let cap_secs = max_lifetime_hours(claims.terminal_id.as_deref()) * 3600;
    // u128, not i64: an `exp`/`iat` past i64::MAX must not wrap into a
    // short or negative lifetime that slips under the cap.
    (claims.exp as u128).saturating_sub(claims.iat as u128) > cap_secs as u128
}

/// Warn ONCE per process that an over-long token was refused.
///
/// `Once` rather than a per-request line: a leaked legacy token can be replayed
/// as fast as the attacker likes, and one warning naming the cause is the
/// signal an operator needs; a log flood is not. The first refusal is the one
/// that matters (it is the deploy that retired the old ceiling).
fn warn_overlong_token_once(claims: &ApiTokenClaims) {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            terminal_scoped = claims.terminal_id.is_some(),
            max_web_hours = MAX_WEB_TOKEN_HOURS,
            max_terminal_hours = MAX_TERMINAL_TOKEN_HOURS,
            "rejected an API token minted past the lifetime cap (M3). Tokens minted \
             under the old one-year bound are refused from their next request on; \
             re-mint the client. This warning is emitted once per process."
        );
    });
}

/// Build a structured 401 response distinguishing why auth failed
/// (ADR sync-auth-hardening P4): `token_expired`, `invalid_token`,
/// `missing_token`, or `token_revoked` (M3). The client refreshes its stored
/// key ONLY on `token_expired`; `token_revoked` means an operator ended this
/// credential and the device must be re-provisioned, not silently re-minted —
/// the other codes indicate a configuration problem.
fn unauthorized(error_code: &'static str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        axum::Json(serde_json::json!({ "error": error_code })),
    )
        .into_response()
}

/// Classify a JWT validation failure as `token_expired` or `invalid_token`.
fn error_code_for(e: &jsonwebtoken::errors::Error) -> &'static str {
    if matches!(e.kind(), jsonwebtoken::errors::ErrorKind::ExpiredSignature) {
        "token_expired"
    } else {
        "invalid_token"
    }
}

/// Extract the bearer token, validate it, and insert the claims into the
/// request extensions. Shared by both middleware variants.
///
/// `secret` is forwarded to [`validate_token_with_secret`] (None = env /
/// dev-fallback resolution).
#[allow(clippy::result_large_err)]
async fn authenticate(req: &mut Request, secret: Option<&str>) -> Result<(), Response> {
    // A repeated Authorization header refuses rather than
    // first-wins: the credential that authenticated must never
    // depend on header order (see the combined door in
    // `api_key_auth`, which applies the same rule before branching).
    if req.headers().get_all(header::AUTHORIZATION).iter().count() > 1 {
        return Err(unauthorized("invalid_token"));
    }
    let auth_header = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| unauthorized("missing_token"))?;

    let token = auth_header
        .strip_prefix("Bearer ")
        .ok_or_else(|| unauthorized("missing_token"))?;

    match validate_token_with_secret(token, secret).await {
        Ok(claims) => {
            // M3: signature and `exp` are only half of "is this token still
            // valid". The revocation record is consulted LAST, on every
            // authenticated request, so a revoke takes effect on the next call
            // even while the JWT validation cache still holds the claims.
            if let Some(cause) = crate::revocation::revoked_reason(secret, &claims).await {
                tracing::warn!(
                    jti = %claims.jti,
                    sub = %claims.sub,
                    terminal_id = claims.terminal_id.as_deref().unwrap_or(""),
                    cause = cause.as_str(),
                    "rejected a revoked API token"
                );
                return Err(unauthorized("token_revoked"));
            }
            req.extensions_mut().insert(claims);
            Ok(())
        }
        Err(e) => Err(unauthorized(error_code_for(&e))),
    }
}

/// Axum middleware that rejects requests without a valid JWT.
///
/// Attach to protected routes via `Router::layer(from_fn(auth_middleware))`.
/// Returns a structured 401 body (`token_expired` / `invalid_token` /
/// `missing_token` / `token_revoked`) plus `WWW-Authenticate: Bearer` so
/// clients can tell why auth failed (ADR sync-auth-hardening P4, M3).
///
/// How many requests [`require_tenant_claim_middleware`] has refused for
/// carrying no tenant claim, since process start.
///
/// Kept here rather than in a metrics crate because the decision lives here:
/// the embedding server (today `kasirmu-cloud`) samples this counter at scrape
/// time and publishes it. Counts refusals only — the single-tenant exemption
/// is not a refusal — so a nonzero value always means a real request was
/// turned away.
static TENANTLESS_REJECTIONS: AtomicU64 = AtomicU64::new(0);

/// Total tenantless refusals since process start, for metric publication.
///
/// Monotonic; sampled by the embedding server as a Prometheus counter.
pub fn tenantless_rejections_total() -> u64 {
    TENANTLESS_REJECTIONS.load(Ordering::Relaxed)
}

/// Refuse a request whose token carries NO `tenant_id` claim, unless the surface
/// declared itself single-tenant.
///
/// CLOUD-TENANT-MISSING-BECOMES-DEFAULT-01. The route readers coalesced a missing
/// claim to the literal `"default"` (`claims.tenant_id.as_deref().unwrap_or(
/// "default")` at ~40 sites), so a token minted without one read and wrote that
/// tenant's data: absent scope became granted scope. Rejecting at ONE door is the
/// only version of this that cannot be re-opened by the next route.
///
/// The exemption is a marker, not an env var: `kasirmu-local-api` inserts
/// [`crate::routes::tokens::SingleTenantSurface`] on every request it serves, and on
/// that surface "no tenant" has always meant "the one store". The cloud server never
/// inserts it.
///
/// Runs INSIDE auth (layered after it), so `ApiTokenClaims` are present when a token
/// was accepted; a request with no claims is a public route and passes.
#[allow(clippy::result_large_err)]
pub async fn require_tenant_claim_middleware(
    req: Request,
    next: Next,
) -> Result<Response, Response> {
    let single_tenant = req
        .extensions()
        .get::<crate::routes::tokens::SingleTenantSurface>()
        .is_some();
    if single_tenant {
        return Ok(next.run(req).await);
    }
    if let Some(claims) = req.extensions().get::<ApiTokenClaims>()
        && claims.tenant_id.is_none()
    {
        TENANTLESS_REJECTIONS.fetch_add(1, Ordering::Relaxed);
        return Err((
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": "tenant_claim_required",
                "message": "this token carries no tenant; mint one with a tenant_id",
            })),
        )
            .into_response());
    }
    Ok(next.run(req).await)
}

/// Resolves the signing secret from the environment — use
/// [`auth_middleware_with_state`] when the server carries its own secret
/// in [`crate::AppState`] (the desktop local API does).
#[allow(clippy::result_large_err)]
pub async fn auth_middleware(mut req: Request, next: Next) -> Result<Response, Response> {
    authenticate(&mut req, None).await?;
    Ok(next.run(req).await)
}

/// Minimal state for [`auth_middleware_with_state`]: just the signing
/// secret behind an `Arc`, so per-request extraction is an `Arc::clone`
/// instead of a full [`crate::AppState`] clone (~7 heap allocations on
/// every protected request).
#[derive(Clone)]
pub struct AuthState {
    /// JWT signing secret for this server instance.
    pub secret: std::sync::Arc<String>,
}

/// Stateful variant of [`auth_middleware`]: validates bearer tokens
/// against [`AuthState::secret`] instead of the process environment, so
/// multiple servers with different secrets can coexist (and the desktop
/// app can sign with a per-install random secret without mutating env).
#[allow(clippy::result_large_err)]
pub async fn auth_middleware_with_state(
    State(auth): State<AuthState>,
    mut req: Request,
    next: Next,
) -> Result<Response, Response> {
    authenticate(&mut req, Some(auth.secret.as_str())).await?;
    Ok(next.run(req).await)
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
