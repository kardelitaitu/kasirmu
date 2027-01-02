//! Token management endpoint.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-api slice A: tokens deep read; API-2 FIXED 25-07-26)
crate: kasirmu-api | status: SAFE | lint: CLEAN
findings: API-2 FIXED — admin_key_authorised now compares via HMAC-SHA256 digests under a fixed context key with subtle-backed verify_slice (constant-time; plain == short-circuited on the first differing byte), 4 new unit tests (exact match, wrong/prefix/suffix probes, dev-open, missing header); dev-open mode remains documented and unreachable behind OZ_PRODUCTION=1 via the API-1 production-secrets gate. Clean structure otherwise — P2 admin-gated label mint, P3 terminal client-credentials path takes tenant from the registration (never the body)
next: none | perf: N/A
*/
//!
//! `POST /api/v1/tokens` — generate a new API token.
//!
//! ADR sync-auth-hardening P2: when the server is started with an
//! `OZ_ADMIN_KEY` environment variable, minting a token requires an
//! `X-Admin-Key` header matching it. When `OZ_ADMIN_KEY` is unset the
//! endpoint stays open (dev mode / local Docker) so auto-provisioning
//! keeps working without extra configuration.

use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::ApiTokenClaims;
use crate::auth::TokenResponse;
use crate::revocation::{self, RevocationOutcome};
use crate::routes::validate::valid_tenant;

/// A request marker the SINGLE-TENANT embedder inserts so this route knows
/// which surface it is serving (C39).
///
/// The house shape is the one `AppState::allow_terminal_credentials` already
/// sets: the SURFACE declares what it allows and the route honours it. The
/// embedded local API serves exactly one store, so a caller-supplied
/// `tenant_id` names a tenant that surface can never honour - and one the
/// desktop boot check would later reject (see the C34 boundary guard).
///
/// WHY AN EXTENSION AND NOT A FIELD ON `AppState`. `AppState` is built as a
/// struct literal by ~20 sites, nearly all of them test files outside this
/// change; a new field would break them or force a sweep of files the change
/// has no business touching. A request extension is inserted by the
/// embedder's own layer, cannot be set by an HTTP client (unlike a sentinel
/// header), and is ABSENT on every other surface - so the cloud path is
/// untouched by construction rather than by a branch that could drift.
#[derive(Clone, Copy, Debug)]
pub struct SingleTenantSurface;

/// Request body for creating a new API token.
#[derive(Deserialize)]
pub struct CreateTokenRequest {
    /// Human-readable label for this token (e.g. "kitchen-display-1").
    pub label: String,
    /// Expiry in hours. Defaults to 24 if omitted.
    pub expiry_hours: Option<i64>,
    /// Optional tenant / store ID for multi-tenant cloud isolation.
    pub tenant_id: Option<String>,
    /// Client credentials from a registered terminal (ADR sync-auth-hardening
    /// P3). When both are present the token is minted for that terminal
    /// without requiring the admin key; the tenant is taken from the
    /// terminal's registration, never from the request body.
    #[serde(default)]
    pub client_id: Option<String>,
    /// Device secret paired with `client_id` (ADR sync-auth-hardening P3).
    #[serde(default)]
    pub client_secret: Option<String>,
    /// Scope preset name (one of
    /// `crate::read_tiers::PRESET_NAMES`) — admin-key path only.
    /// Terminal client-credentials always bind the `terminal`
    /// preset server-side and cannot self-elevate via this field.
    #[serde(default)]
    pub preset: Option<String>,
    /// Explicit permission list — admin-key path only, validated
    /// against the ADR-87 D8 mint allowlist (read keys, grantable
    /// write keys, pending-read exceptions; anything else is a 422
    /// naming the rejected keys). Mutually exclusive with `preset`
    /// and with `full_access: true`. Terminal client-credentials
    /// cannot set this field.
    #[serde(default)]
    pub permissions: Option<Vec<String>>,
    /// Explicit legacy full-access opt-in (ADR-87 D9 Stage A):
    /// `true` alone mints a token with no `permissions` claim.
    /// Combined with any scope field it is a 422 conflict; absent
    /// or `false` with no scope field defaults to the `dashboard`
    /// preset instead of legacy.
    #[serde(default)]
    pub full_access: Option<bool>,
    /// Deprecated alias of `preset`. May repeat it only with the
    /// identical value; a differing duplicate is a 422 conflict.
    #[serde(default)]
    pub read_preset: Option<String>,
    /// Deprecated alias of `permissions`. May repeat it only with
    /// the identical list; a differing duplicate is a 422 conflict.
    #[serde(default)]
    pub read_permissions: Option<Vec<String>>,
}

/// Response body containing the newly created token.
#[derive(Serialize)]
pub struct CreateTokenResponse {
    /// The token details (JWT string, expiry, id).
    pub token: TokenResponse,
}

/// The expiry a mint request actually gets: the requested value floored at
/// one hour, mirroring the IPC door clamp of `1..=MAX` (the ceiling half
/// lives in `create_token_full`). Without the floor a zero/negative value
/// minted an already-dead token, and an extreme negative overflowed
/// chrono duration arithmetic — a handler panic a mere terminal
/// credential could trigger at will.
fn floored_expiry_hours(requested: Option<i64>) -> Option<i64> {
    requested.map(|hours| hours.max(1))
}

/// Header carrying the admin key that gates token minting (ADR
/// sync-auth-hardening P2).
const ADMIN_KEY_HEADER: &str = "x-admin-key";
const OZ_TERMINAL_READ_TIER_ENV: &str = "OZ_TERMINAL_READ_TIER";

/// Check whether the request is authorised to mint a token.
///
/// Returns `true` when the server has no admin key configured (dev mode),
/// or when the `X-Admin-Key` header matches the configured key.
///
/// API-2 fix: the comparison is constant-time. Both values are hashed
/// with HMAC-SHA256 under a fixed context key and the digests are checked
/// with `verify_slice` (subtle-backed), so response timing does not leak
/// how many leading bytes of the header matched — a plain `==` on strings
/// short-circuits on the first differing byte. The fixed HMAC key is fine
/// here: the admin key is not attacker-chosen secret input to the MAC, the
/// hashing exists only to make the equality check data-independent.
/// [`admin_key_authorised`] on a declared surface (ADR-88 D5):
/// on LAN the admin factor authorises nothing — scope is the
/// only authority, the install secret must never be a
/// LAN-presentable credential, and a `None` configured key must
/// never read as dev-open there. Other surfaces keep the
/// existing semantics exactly.
pub fn admin_key_authorised_on(
    surface: crate::mount::MountSurface,
    headers: &HeaderMap,
    configured: Option<&str>,
) -> bool {
    surface.admin_factor_allowed() && admin_key_authorised(headers, configured)
}

/// The admin-key comparison itself; see the doc block above
/// [`admin_key_authorised_on`] for the dev-mode semantics and
/// the constant-time construction. Prefer the surface-aware
/// wrapper at handler call sites.
pub fn admin_key_authorised(headers: &HeaderMap, configured: Option<&str>) -> bool {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;

    let Some(key) = configured else {
        return true; // dev mode — no admin key configured
    };
    // A repeated admin-key header refuses rather than first-wins,
    // the same ambiguous-credential rule the Authorization doors
    // apply: no reader may disagree about which key was presented.
    let mut supplied_values = headers
        .get_all(header::HeaderName::from_static(ADMIN_KEY_HEADER))
        .iter();
    let Some(supplied) = supplied_values.next().and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if supplied_values.next().is_some() {
        return false;
    }

    type HmacSha256 = Hmac<Sha256>;
    let digest = |value: &str| {
        let mut mac = HmacSha256::new_from_slice(b"kasirmu-api-admin-key-compare")
            // INVARIANT: HMAC accepts keys of any length (RFC 2104), so a fixed
            // literal domain-separation key cannot fail.
            .expect("HMAC accepts any key length");
        mac.update(value.as_bytes());
        mac.finalize().into_bytes()
    };

    let provided = digest(supplied);
    let mut mac = HmacSha256::new_from_slice(b"kasirmu-api-admin-key-compare")
        // INVARIANT: HMAC accepts keys of any length (RFC 2104), so a fixed
        // literal domain-separation key cannot fail.
        .expect("HMAC accepts any key length");
    mac.update(key.as_bytes());
    // `verify_slice` is the constant-time comparison; a digest `==` is not
    // guaranteed data-independent.
    mac.verify_slice(provided.as_slice()).is_ok()
}

/// Gate a write handler on the operator admin-key tier (D1 residual,
/// API-4 class).
///
/// Master-data writes (products, stock, tax rates, exchange rates)
/// must not be reachable with a bare tenant JWT or a device credential.
/// This helper enforces both defenses, mirroring the `users.rs` gate:
///
/// 1. **Admin key** (when configured): 401 `invalid_admin_key` unless
///    the `X-Admin-Key` header matches — same second factor as token
///    minting, plan changes, settings, and user creation.
/// 2. **Terminal-scope denial** (defense in depth): 403
///    `insufficient_scope` when the token is scoped to a registered
///    terminal — a device credential must never mutate money-relevant
///    master data even if it somehow carries a valid admin key.
///
/// Returns `Ok(())` to proceed, or the error response to short-circuit.
#[allow(clippy::result_large_err)]
pub fn require_admin_write(
    surface: crate::mount::MountSurface,
    headers: &HeaderMap,
    claims: &ApiTokenClaims,
    configured: Option<&str>,
) -> Result<(), Response> {
    if !admin_key_authorised_on(surface, headers, configured) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "invalid_admin_key"})),
        )
            .into_response());
    }
    if claims.terminal_id.is_some() {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "insufficient_scope",
                "message": "master-data writes require an admin-minted token; \
                            this token is scoped to a registered terminal",
            })),
        )
            .into_response());
    }
    Ok(())
}

/// `POST /api/v1/tokens` — create a new API token.
///
/// Returns 401 when an admin key is configured but missing/mismatched.
/// Returns 500 if JWT encoding fails (should never happen in practice).
pub async fn create_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    single_tenant: Option<Extension<SingleTenantSurface>>,
    Json(body): Json<CreateTokenRequest>,
) -> impl IntoResponse {
    // A blank label mints a blank `sub` -- the actor the write audit
    // and topology publish record as nobody -- and validation now
    // refuses such a token, so minting one would hand back a dead
    // credential. Refused before either path: the label is
    // caller-chosen on both, and naming it leaks nothing.
    if body.label.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "invalid_label"})),
        )
            .into_response();
    }

    // ADR sync-auth-hardening P3: terminal client-credentials path. A
    // registered terminal mints its own scoped token — no admin key needed.
    if let (Some(client_id), Some(client_secret)) =
        (body.client_id.as_deref(), body.client_secret.as_deref())
    {
        // Embedder opt-out (review MED-5): the desktop local API sets
        // `allow_terminal_credentials = false` — device credentials are
        // a cloud-fleet provisioning concept and must not become a
        // local credential the operator never minted.
        if !state.allow_terminal_credentials {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "terminal_credentials_disabled"})),
            )
                .into_response();
        }
        let verified = if let Some(pool) = &state.pg {
            crate::pg::verify_terminal_credentials(pool, client_id, client_secret)
                .await
                .map_err(|e| e.to_string())
        } else {
            let db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = state.db.lock().await;
            let verified = crate::routes::terminals::verify_terminal_credentials(
                &db,
                client_id,
                client_secret,
            );
            // The db guard drops at the end of this block.
            verified.map_err(|e| e.to_string())
        };
        return match verified {
            // A stored row carrying an identity no door would accept
            // today (blank/padded tenant or terminal, written before
            // the registration guards or directly) must not keep
            // minting tokens that carry it. Same answer as a secret
            // mismatch: naming the stored shape would confirm the row
            // exists, and the remedy is re-registration either way.
            Ok(Some(terminal))
                if foundation::identity::classify_identity(&terminal.terminal_id).is_err()
                    || terminal
                        .tenant_id
                        .as_deref()
                        .is_some_and(|id| foundation::identity::classify_identity(id).is_err()) =>
            {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({"error": "invalid_credentials"})),
                )
                    .into_response()
            }
            Ok(Some(terminal)) => {
                // Terminal client-credentials bind the `terminal` preset
                // unconditionally (spec 0047 F2).  The escape hatch
                // OZ_TERMINAL_READ_TIER=full preserves legacy full-read.
                let permissions: Option<Vec<String>> =
                    if std::env::var(OZ_TERMINAL_READ_TIER_ENV).as_deref() == Ok("full") {
                        warn_terminal_read_tier_escape_once();
                        None
                    } else {
                        Some(
                            crate::read_tiers::TERMINAL_PRESET
                                .iter()
                                .map(|k| k.to_string())
                                .collect(),
                        )
                    };
                match crate::auth::create_token_full(
                    &body.label,
                    floored_expiry_hours(body.expiry_hours),
                    terminal.tenant_id.as_deref(),
                    Some(&terminal.terminal_id),
                    permissions.as_deref(),
                    Some(&state.api_secret),
                ) {
                    Ok(resp) => Json(CreateTokenResponse { token: resp }).into_response(),
                    Err(e) => {
                        tracing::error!(?e, "JWT encoding failed");
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({"error": "token generation failed"})),
                        )
                            .into_response()
                    }
                }
            }
            Ok(None) => (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"error": "invalid_credentials"})),
            )
                .into_response(),
            Err(e) => {
                tracing::error!(error = %e, "verifying terminal credentials failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error": "token generation failed"})),
                )
                    .into_response()
            }
        };
    }

    // Admin-gated label mint (P2).
    if !admin_key_authorised(&headers, state.admin_key.as_deref()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "invalid_admin_key"})),
        )
            .into_response();
    }

    // A supplied tenant claim must be a tenant id every other door
    // accepts (`valid_tenant`): blank/padded claims used to mint verbatim
    // into the JWT, scoping the token to a tenant nothing else names.
    if let Some(tenant) = body.tenant_id.as_deref()
        && !valid_tenant(tenant)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "invalid_tenant", "tenant": tenant})),
        )
            .into_response();
    }

    // C39: the embedded (single-tenant) surface REFUSES a caller-supplied
    // tenant rather than dropping it.
    //
    // WHY REFUSE AND NOT IGNORE. Dropping the claim would mint a token whose
    // scope silently differs from what the caller asked for: a script that
    // sent `tenant_id: "acme"` would receive a `default`-scoped token and
    // believe it holds acme scope. Every later request would then be judged
    // against a tenant the caller never agreed to - a silent authority
    // mismatch, which is worse than an error because nothing surfaces it.
    // A refusal names the problem at the only moment the caller can act on
    // it, and it is the shape this surface already uses for the sibling
    // restriction (`terminal_credentials_disabled`, 400).
    //
    // An ABSENT claim and an explicit `"default"` are both accepted: the
    // former is every UI-minted token (`mint_token` passes no tenant) and the
    // latter is the one value this surface can actually honour. Only a
    // DIFFERENT tenant is refused - which is exactly the set the C34 boundary
    // guard would later block on the write path, caught one step earlier.
    if single_tenant.is_some()
        && let Some(tenant) = body.tenant_id.as_deref()
        && tenant != "default"
    {
        tracing::warn!(
            tenant = %tenant,
            "local API: refused a token request naming a tenant - this surface serves a single store"
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "tenant_claim_not_supported",
                "message": "this local API serves a single store; a token cannot be scoped to another tenant",
            })),
        )
            .into_response();
    }

    // Resolve mint scope (ADR-87 D8/D9 Stage A).
    let permissions = match resolve_mint_permissions(&body) {
        Ok(perms) => perms,
        Err((code, error, rejected)) => {
            // The refusal names the rejected keys (ADR-87 D8): they
            // are scope names the caller itself supplied, not secret,
            // and naming them is what makes the 422 actionable.
            let body = if rejected.is_empty() {
                serde_json::json!({"error": error})
            } else {
                serde_json::json!({"error": error, "rejected": rejected})
            };
            return (code, Json(body)).into_response();
        }
    };

    match crate::auth::create_token_full(
        &body.label,
        floored_expiry_hours(body.expiry_hours),
        body.tenant_id.as_deref(),
        None,
        permissions.as_deref(),
        Some(&state.api_secret),
    ) {
        Ok(resp) => Json(CreateTokenResponse { token: resp }).into_response(),
        Err(e) => {
            tracing::error!(?e, "JWT encoding failed");
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                axum::Json(serde_json::json!({"error": "token generation failed"})),
            )
                .into_response()
        }
    }
}

// Mint-scope refusal: `(status, error_code, rejected_keys)`, the
// tuple `resolve_mint_permissions` returns to short-circuit the
// response (rejected keys empty when the refusal names no key).
type MintScopeRefusal = (StatusCode, &'static str, Vec<String>);

/// Resolve the mint scope for an admin-key mint (ADR-87 D8/D9
/// Stage A). Exactly one scope choice may be expressed:
///
/// - `preset` (or its deprecated alias `read_preset`) → that
///   preset's key list; unknown name → 422 `unknown_preset`.
/// - `permissions` (or alias `read_permissions`) → the explicit
///   list, validated against the D8 mint allowlist; any key
///   outside it → 422 `unknown_permission` naming the rejected
///   keys, and an explicitly empty list → 422
///   `empty_permissions`.
/// - `full_access: true` alone → `None` (legacy full access, the
///   explicit warned opt-in).
/// - Nothing, or `full_access: false` alone → the `dashboard`
///   read preset. Stage A ends scopeless-equals-legacy at this
///   door; re-minting scripts that want legacy must say so.
///
/// Any combination of two choices — preset + list under any
/// naming, `full_access: true` + any scope field, or an alias
/// repeating its primary field with a different value — is a 422
/// `conflicting_scope_fields` and mints nothing: a scope written
/// two ways is a scope nobody reviewed, and silently picking a
/// winner is how the old explicit-list-overrides-preset rule
/// could widen a token past what one of the two fields said. An
/// alias repeating the identical value is accepted.
///
/// Returns `Ok(None)` only for the explicit legacy opt-in, or
/// `Err((StatusCode, error_code, rejected_keys))` to short-circuit
/// the response (`rejected_keys` empty when the refusal names no
/// key).
fn resolve_mint_permissions(
    body: &CreateTokenRequest,
) -> Result<Option<Vec<String>>, MintScopeRefusal> {
    let conflict = || {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "conflicting_scope_fields",
            Vec::new(),
        )
    };
    // Merge each deprecated alias into its primary field; a
    // differing duplicate is a conflict, an identical one is the
    // same choice stated twice.
    let preset = match (&body.preset, &body.read_preset) {
        (Some(primary), Some(alias)) if primary != alias => return Err(conflict()),
        (Some(primary), _) => Some(primary.as_str()),
        (None, alias) => alias.as_deref(),
    };
    let permissions = match (&body.permissions, &body.read_permissions) {
        (Some(primary), Some(alias)) if primary != alias => return Err(conflict()),
        (Some(primary), _) => Some(primary),
        (None, alias) => alias.as_ref(),
    };
    if preset.is_some() && permissions.is_some() {
        return Err(conflict());
    }
    if body.full_access == Some(true) && (preset.is_some() || permissions.is_some()) {
        return Err(conflict());
    }
    if let Some(keys) = permissions {
        if keys.is_empty() {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "empty_permissions",
                Vec::new(),
            ));
        }
        if let Err(rejected) = crate::read_tiers::validate_keys(keys) {
            tracing::warn!(
                ?rejected,
                "token mint rejected permission(s) outside the mint allowlist"
            );
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "unknown_permission",
                rejected,
            ));
        }
        return Ok(Some(keys.clone()));
    }
    if let Some(preset) = preset {
        return match crate::read_tiers::resolve_preset(preset) {
            Some(keys) => Ok(Some(keys.iter().map(|k| k.to_string()).collect())),
            None => {
                tracing::warn!(preset, "token mint rejected unknown preset");
                Err((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "unknown_preset",
                    Vec::new(),
                ))
            }
        };
    }
    if body.full_access == Some(true) {
        // The explicit legacy opt-in (ADR-87 D9 Stage A).
        return Ok(None);
    }
    // Scopeless default: the dashboard read preset, never legacy.
    Ok(Some(
        crate::read_tiers::DASHBOARD_PRESET
            .iter()
            .map(|k| k.to_string())
            .collect(),
    ))
}

/// Warn once if the `OZ_TERMINAL_READ_TIER=full` escape hatch is set
/// (spec 0047 decision 1: window + flag, slated for removal).
///
/// MSL-24: this goes through `tracing`, not `eprintln!`. The server installs a
/// stdout subscriber (`kasirmu_logging::try_init`), which the container log
/// captures, so a plain `eprintln!` reaches stderr only — the warning for a
/// PRIVILEGE-WIDENING configuration would never reach the log an operator
/// reads. (This previously claimed the subscriber "includes a syslog layer",
/// which `try_init` has never done; the syslog/eventlog sinks were unwired and
/// were deleted 2026-09-29 under C29 / D13.) The `Once` is kept: one warning
/// per process is the point, and `tracing` carries no rate limit of its own.
fn warn_terminal_read_tier_escape_once() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "OZ_TERMINAL_READ_TIER=full — terminal tokens keep legacy full read access. \
             This escape hatch is slated for removal after one release cycle; see \
             spec 0047 decision 1."
        );
    });
}

// ── Revocation (M3) ──────────────────────────────────────────────────

/// Request body for `POST /api/v1/tokens/revoke`.
///
/// `jti` is the `token_id` returned when the token was minted (it is also the
/// JWT's `jti` claim). `exp` is optional and is used ONLY as the pruning
/// horizon: the server keeps the denial until that instant and then forgets it.
/// Omitting it keeps the denial for the longest lifetime this server can mint.
#[derive(Debug, Deserialize)]
pub struct RevokeTokenRequest {
    /// The token id to deny (the `token_id` from the mint response).
    pub jti: String,
    /// The token's expiry (Unix epoch seconds), when the operator knows it.
    pub exp: Option<i64>,
}

/// The JSON body shared by all three revoke endpoints.
fn revocation_body(outcome: &RevocationOutcome) -> serde_json::Value {
    serde_json::json!({
        "revoked": outcome.scope,
        "cutoff": outcome.cutoff,
        "terminal_id": outcome.terminal_id,
        "jti": outcome.jti,
    })
}

/// The audit line every revoke emits.
///
/// `api_audit::AuditSink` is layered only on PROTECTED routes, and these are
/// public admin-key-gated routes, so a structured `tracing` event is the audit
/// channel here: the server installs a stdout subscriber and the container log
/// captures it. The event name is stable so an operator can alert on it.
fn audit_revoke(outcome: &RevocationOutcome) {
    tracing::warn!(
        audit_event = "auth.token.revoke",
        scope = outcome.scope,
        terminal_id = outcome.terminal_id.as_deref().unwrap_or(""),
        jti = outcome.jti.as_deref().unwrap_or(""),
        cutoff = outcome.cutoff,
        "token revocation recorded"
    );
}

/// `POST /api/v1/tokens/revoke` — deny exactly one token id (M3).
///
/// Takes effect on the token's NEXT authenticated request in every process that
/// shares the store: the revocation record is read at validation time, not
/// cached in a token's claims. Idempotent — denying an already-denied id is a
/// success with the same effect. Admin-key gated like minting.
pub async fn revoke_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RevokeTokenRequest>,
) -> impl IntoResponse {
    if !admin_key_authorised(&headers, state.admin_key.as_deref()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "invalid_admin_key"})),
        )
            .into_response();
    }
    let jti = body.jti.trim();
    if jti.is_empty() || jti.len() > crate::auth::MAX_JTI_LEN {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "invalid_jti"})),
        )
            .into_response();
    }
    let backend = revocation::state_backend(&state);
    match revocation::revoke_token(&backend, &state.api_secret, jti, body.exp).await {
        Ok(outcome) => {
            audit_revoke(&outcome);
            Json(revocation_body(&outcome)).into_response()
        }
        Err(e) => {
            // A revoke that did not persist is NOT a revoke; report it rather
            // than answering 200 and leaving a live credential behind.
            tracing::error!(error = %e, jti, "recording a token revocation failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "revocation_failed"})),
            )
                .into_response()
        }
    }
}

/// `POST /api/v1/tokens/revoke-all` — revoke every token minted up to now (M3).
///
/// The signing-secret-compromised path: it stamps a server-wide cutoff, so
/// every outstanding token (web and terminal alike) is refused from its next
/// request while tokens minted a second later keep working. Admin-key gated.
pub async fn revoke_all_tokens_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if !admin_key_authorised(&headers, state.admin_key.as_deref()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "invalid_admin_key"})),
        )
            .into_response();
    }
    let backend = revocation::state_backend(&state);
    match revocation::revoke_all(&backend, &state.api_secret).await {
        Ok(outcome) => {
            audit_revoke(&outcome);
            Json(revocation_body(&outcome)).into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "recording a global revocation failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "revocation_failed"})),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tests;
