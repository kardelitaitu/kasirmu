/*
last audited 25-07-26 by RSA-Agent (mobile-tauri slice A: auth verified)
crate: kasirmu-mobile | status: SAFE | lint: CLEAN
findings: auth surface mirrors desktop-tauri: STAFF-06 uniform pre-auth, STAFF-07 layered persistent rate limiting via record_login_attempt_scoped, picker-ticket identity binding; NO verify_pin command here (DC-3 does not exist on tablet). Coverage note: risk-ranked sampling
next: none | perf: N/A
*/
//! Staff authentication commands — login, logout, session verification.
//!
//! These commands are the IPC surface for `ui/src/features/auth/`. Every
//! body is a thin shim over `kasirmu_bridge::auth` (the one shared
//! implementation, same as the desktop shell); the per-client
//! `debug_upgrade` audit policy rides `BridgeCtx` (tablet injects
//! `false`). `create_session` joined the shims in slice 6 (ADR-58
//! adoption): the bridge body carries the same store-DB
//! identity/catalog/tax/currency/location replication the tablet copy
//! had, plus the revocation gates it lacked.

#[allow(unused_imports)] // sibling *_tests.rs depends on it
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{State, command};

#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::auth::LoginSession;
#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::db::Store;
#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::db::assignments::ScopeType;
#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::session::SessionContext;

#[allow(unused_imports)] // sibling *_tests.rs depends on it
use crate::commands::picker_ticket;
use crate::error::AppError;
use crate::state::AppState;

// Phase 3.3 T5: the auth wire DTOs moved to the shared `kasirmu_bridge::auth`
// module and are re-exported here, same as the desktop shell. The wire
// contract is one definition across shells — including `CreateSessionArgs`,
// whose `picker_ticket` the tablet copy had silently dropped (UI always sent
// it; the H-3 gate now runs here, restored field-for-field from the bridge).
pub use kasirmu_bridge::auth::{
    CheckUsernameArgs, CheckUsernameResult, CreateSessionArgs, CreateSessionResult, HasUsersResult,
    IMPERSONATION_SESSION_TTL_SECONDS, OrganizationSummary, RefreshPickerTicketResult,
    SessionContextDto, SessionKeepaliveResult, StaffLoginArgs, StaffLoginResult,
};

/// Check whether any staff accounts exist in the database.
///
/// Used on startup to decide whether to show the owner bootstrap
/// screen (CreatePinScreen) or the regular login screen. This is a
/// pre-auth query — it does not reveal any account details, only
/// whether the `users` table is non-empty.
#[command]
pub async fn has_users(state: State<'_, AppState>) -> Result<HasUsersResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::has_users(&ctx)
        .await
        .map_err(Into::into)
}

/// Check a username before the PIN step (STAFF-06).
///
/// Returns a **uniform** pre-auth response so the command cannot be used as
/// an account-enumeration oracle: it always answers `proceed: true` for any
/// syntactically valid username, whether the account exists, is inactive,
/// or is unknown. The actual found/active state is emitted as a server-side
/// trace only. Failed login attempts are handled by `staff_login`, which
/// reports a single uniform error for every bad-credential case.
#[command]
pub async fn staff_check_username(
    args: CheckUsernameArgs,
    state: State<'_, AppState>,
) -> Result<CheckUsernameResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::check_username(&ctx, &args)
        .await
        .map_err(Into::into)
}

/// Authenticate a staff member by username and PIN.
///
/// Rate limiting (STAFF-07) combines per-account, per-device, and global
/// abuse controls with exponential backoff. Returns a **uniform**
/// credential failure for unknown user, deactivated account, and wrong
/// PIN alike (STAFF-06/STAFF-07); security events record under the
/// tablet's `debug_upgrade: false` policy via the bridge ctx.
#[command]
pub async fn staff_login(
    args: StaffLoginArgs,
    state: State<'_, AppState>,
) -> Result<StaffLoginResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::staff_login(&ctx, &args)
        .await
        .map_err(Into::into)
}

/// Create a new session and return an opaque session token.
///
/// ADR #4 / ADR #7: Called after login + workspace selection.
/// Session TTL (default 24h) is configurable via `session.ttl_seconds`.
///
/// ADR-58 adoption (slice 6): the bridge body is the one
/// implementation, so the tablet now gets the gates its native copy
/// lacked -- the 3-day pre-expiry re-auth window (section 2.3,
/// best-effort and fail-open on transport), the revoked-tenant refusal
/// (section 2.5) and the cached revoked-device refusal (section
/// 2.4a.2) -- alongside the store-DB identity/catalog/tax/currency/
/// location replication both bodies already carried.
///
/// Login latency bound: the network leg runs only for a paid tenant
/// inside the 3-day window, with no DB lock held across it, and each
/// call is timeout-bounded in the licence client (15s status + 15s
/// CRL ride-along, sequential worst case 30s, then fail-open into
/// grace). Free tenants and paid tenants outside the window take no
/// network call at all; the revocation refusals are local reads.
#[command]
pub async fn create_session(
    args: CreateSessionArgs,
    state: State<'_, AppState>,
) -> Result<CreateSessionResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::create_session(&ctx, &args)
        .await
        .map_err(Into::into)
}

/// Enumerate the Organizations (legal entities) this device knows about.
///
/// SaaS-3 L194 (pre-login org selector source). Device-local enumeration:
/// returns the legal_entities belonging to the device tenant (default) and
/// nothing else. Callable before authentication because it reveals only org
/// ids/names (device configuration, not account secrets).
#[command]
pub async fn list_organizations(
    state: State<'_, AppState>,
) -> Result<Vec<OrganizationSummary>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::list_organizations(&ctx)
        .await
        .map_err(Into::into)
}

/// Switch the active Organization (legal entity) for an authenticated session.
///
/// SaaS-3 L194. Fail-closed: the current token is INVALIDATED FIRST, then a
/// fresh session is minted whose scope re-derives from the user assignment
/// alone — full PIN re-authentication, no credential carryover, no grant
/// merge. Org/assignment/PIN/integrity checks run under a single DB lock
/// (O-M31) in the bridge body.
#[command]
pub async fn switch_organization(
    session_token: String,
    org_id: String,
    pin: String,
    state: State<'_, AppState>,
) -> Result<CreateSessionResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::switch_organization(&ctx, &session_token, &org_id, &pin)
        .await
        .map_err(Into::into)
}

/// Begin an operator impersonation session for support.
///
/// The caller must hold `operator:impersonate`; the produced session
/// carries ONLY the target user's scope and grants (never merged, never
/// propagating the capability), is short-lived
/// ([`IMPERSONATION_SESSION_TTL_SECONDS`]), and records an
/// `impersonate.start` security event naming operator and target.
#[command]
pub async fn impersonate_user_scoped(
    session_token: String,
    target_user_id: String,
    state: State<'_, AppState>,
) -> Result<CreateSessionResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::impersonate_user_scoped(&ctx, &session_token, &target_user_id)
        .await
        .map_err(Into::into)
}

/// Destroy an active session, invalidating the token.
///
/// Records a `logout` security event when the token actually resolved; an
/// unknown or already-evicted token records nothing, so a replayed logout
/// cannot manufacture phantom events.
#[command]
pub async fn destroy_session(
    state: State<'_, AppState>,
    session_token: String,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::destroy_session(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Refresh the current session's TTL so long-lived screens keep the
/// session alive during active use.
///
/// Returns `AppError::InvalidSession` when the token is unknown or
/// already expired. Sessions without an expiry are a no-op and return
/// `expires_at: None`.
#[command]
pub async fn session_keepalive(
    state: State<'_, AppState>,
    session_token: String,
) -> Result<SessionKeepaliveResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::session_keepalive(&ctx, &session_token).map_err(Into::into)
}

/// Re-mint the picker ticket for the caller's own live session.
///
/// Holding a valid session token already proves authentication; the ticket
/// minted is bound to the session's user, not to anything the caller sent.
#[command]
pub async fn refresh_picker_ticket(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<RefreshPickerTicketResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::refresh_picker_ticket(&ctx, &session_token).map_err(Into::into)
}

/// Verify a staff PIN against the current session.
#[command]
pub async fn verify_pin(
    state: State<'_, AppState>,
    session_token: String,
    pin: String,
) -> Result<bool, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::auth::verify_pin(&ctx, &session_token, &pin)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
