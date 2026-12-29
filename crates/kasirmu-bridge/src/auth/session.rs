//! Session and pre-auth command bodies (Wave B / B4b).
//!
//! The half of `auth.rs` that runs AFTER a staff login: session keepalive,
//! organization switching, session destruction, and the two pre-auth lookups
//! the login screen needs (`check_username`, `has_users`).
//!
//! Main entry points: [`session_keepalive`], [`switch_organization`],
//! [`destroy_session`], [`check_username`], [`has_users`],
//! [`list_organizations`], [`invalidate_all_sessions`].
//!
//! Invariant: the session gates run on the global identity DB and every
//! mutation records a security event; `record_security_event` and the session
//! insert helpers are shared with the login half through `super`.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use foundation::validate_identity_exact;
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::db::audit_security::SecurityEvent;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

use super::{
    Argon2PinVerifier, CreateSessionResult, PinVerifier, SessionContextDto, insert_session,
    insert_session_at, record_security_event, record_session_pin_attempt,
};

/// Bounded lifetime of an impersonation session, in seconds.
///
/// Verbatim port of the constant the desktop command module declared:
/// impersonation sessions are deliberately short-lived and never inherit the
/// operator's session.ttl_seconds, so a support session expires on its own
/// rather than riding a 24h operator login. The integration suite asserts that
/// the emitted expires_at always reflects this constant.
pub const IMPERSONATION_SESSION_TTL_SECONDS: i64 = 1800;

/// Arguments for the staff_check_username command.
#[derive(Debug, Deserialize, specta::Type)]
pub struct CheckUsernameArgs {
    /// Staff username to look up.
    pub username: String,
}

/// Result of a username existence check.
#[derive(Debug, Serialize, specta::Type)]
pub struct CheckUsernameResult {
    /// Always true. The pre-check never reveals whether the account
    /// exists or is active (STAFF-06); the real state is written to the
    /// server log only, and the login endpoint reports a uniform failure.
    pub proceed: bool,
}

/// Summary of an Organization (legal entity) available on this device.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OrganizationSummary {
    /// Legal entity id (the legal_entities.id a session can be scoped to).
    pub id: String,
    /// Display name for the org selector.
    pub name: String,
}

/// Result of the has_users check.
#[derive(Debug, Serialize, specta::Type)]
pub struct HasUsersResult {
    /// Whether at least one user account exists in the database.
    pub has_users: bool,
}

/// Result of session_keepalive — the refreshed expiry timestamp.
#[derive(Debug, Serialize, specta::Type)]
pub struct SessionKeepaliveResult {
    /// Refreshed unix expiry (seconds). Always `Some`: no TTL value
    /// disables expiry (non-positive falls back to 24h), so a
    /// keepalive can never clear a session into immortality. The
    /// `Option` is the existing wire shape.
    pub expires_at: Option<i64>,
}

/// Remove EVERY live session. Returns how many were dropped.
///
/// ADR #58 §2.5: "Live sessions must be invalidated on revocation." A ban that
/// only refused NEW sessions would leave the revoked tenant trading until their
/// current session's TTL expired — up to 24 hours of selling after an abuse
/// verdict, which is not what a revocation is for.
///
/// The session store is in-memory and process-wide, so this is the whole fleet
/// for this terminal's shell. It does NOT fail a command on a poisoned lock: the
/// caller is reporting a verdict, and a lock-poison warn is the same posture
/// `invalidate_session` already takes.
#[must_use]
pub fn invalidate_all_sessions(ctx: &BridgeCtx<'_>) -> usize {
    let mut store = match ctx.sessions.write() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("session store lock poisoned during revocation sweep: {e}");
            return 0;
        }
    };
    let dropped = store.len();
    store.clear();
    dropped
}

/// Remove one token from the shell's shared session map.
///
/// Verbatim port of AppState::invalidate_session, including the warn-on-
/// poison text: the caller gets false rather than an error, and the single
/// invalidation never fails a command.
pub(super) fn invalidate_session(ctx: &BridgeCtx<'_>, token: &str) -> bool {
    let mut store = match ctx.sessions.write() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("session store lock poisoned during single invalidation: {e}");
            return false;
        }
    };
    store.remove(token).is_some()
}

/// Unix seconds, or `None` when the clock cannot be read.
///
/// This mirrored the command bodies' `.unwrap_or_default()`, which returned 0 on
/// a pre-epoch clock. Zero is not a harmless default for a session timestamp: the
/// expiry is computed as `now_ts + TTL` and `created_at` IS this value, so a
/// keepalive would stamp an expiry in 1970 and a switch/impersonation mint would
/// create an already-dead session. That direction happens to be closed — the
/// resulting session reads as expired — but only because `is_expired` was fixed
/// to fail closed as well; relying on the two to agree silently was the real
/// hazard, and this now refuses at the source.
fn now_ts() -> Option<i64> {
    now_ts_at(SystemTime::now())
}

/// [`now_ts`] over a supplied clock reading, so the pre-epoch refusal
/// is testable without moving the system clock.
pub(super) fn now_ts_at(now: SystemTime) -> Option<i64> {
    match now.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(e) => {
            tracing::error!(
                error = %e,
                "system clock is before the UNIX epoch; refusing to timestamp a session"
            );
            None
        }
    }
}

/// The STAFF-06 timing-mask seed for a supplied clock reading.
///
/// Normally the sub-second nanoseconds of the reading; on a pre-epoch
/// clock the seed degrades to a process-local counter that still
/// differs per attempt (see the call site for why a constant would
/// defeat the mask). Split out so that fallback is testable without
/// moving the system clock.
pub(super) fn timing_mask_nanos_at(now: SystemTime) -> u32 {
    now.duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or_else(|_| {
            tracing::warn!("system clock is before the UNIX epoch; timing mask seeded without it");
            // A CONSTANT would defeat the mask, which is this line's whole purpose,
            // so fall back to a process-local counter that still differs per attempt.
            use std::sync::atomic::{AtomicU32, Ordering};
            static FALLBACK_SEQ: AtomicU32 = AtomicU32::new(0);
            FALLBACK_SEQ
                .fetch_add(2654435761, Ordering::Relaxed)
                .wrapping_mul(0x9E37_79B9)
        })
}

/// Check a username before the PIN step (STAFF-06).
///
/// Returns a uniform pre-auth response so the command cannot be used as an
/// account-enumeration oracle: it always answers proceed: true for any
/// syntactically valid username, whether the account exists, is inactive, or
/// is unknown. The actual found/active state is emitted as a server-side trace
/// only, behind a randomized 50-200ms delay that masks timing side-channels.
///
/// # Errors
///
/// Returns [BridgeError::Invalid] for an empty username and
/// [BridgeError::Core] on DB errors.
pub async fn check_username(
    ctx: &BridgeCtx<'_>,
    args: &CheckUsernameArgs,
) -> Result<CheckUsernameResult, BridgeError> {
    let username = args.username.trim().to_lowercase();
    validate_identity_exact("username", &username)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    // S3: Random delay (50-200ms) to mask timing side-channels.
    //
    // A pre-epoch clock must NOT collapse this to a constant: `subsec_nanos()` of a
    // failed read is `0`, which yields exactly 50 ms on every attempt and defeats the
    // mask this line exists to provide — the STAFF-06 account-enumeration defence.
    // The seed degrades to a clock-independent value rather than refusing, because a
    // refusal here would deny a legitimate login for a reason unrelated to
    // credentials, and because the mask only needs to be unpredictable to a remote
    // client, not cryptographically strong.
    //
    // Formerly twinned with the tablet copy (ADR-49); mobile auth deletion
    // slices 0-5 removed that body, so this is the single implementation.
    // Unlike the
    // `now_ts` helper below, this one does NOT propagate an error — see the note
    // there for why the two sites legitimately differ.
    let nanos = timing_mask_nanos_at(std::time::SystemTime::now());
    let delay_ms: u64 = 50 + (nanos % 151) as u64;

    // Scope the DB lock so Store<'_> (which is not Send) is dropped
    // before the tokio::time::sleep await point.
    {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        match &store.get_user_by_username(&username)? {
            Some(u) => tracing::debug!(
                username = %username,
                is_active = u.is_active,
                "staff_check_username: account exists (server-side detail only)"
            ),
            None => tracing::debug!(
                username = %username,
                "staff_check_username: no such account (server-side detail only)"
            ),
        }
    } // db + Store dropped here — not held across the await

    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;

    Ok(CheckUsernameResult { proceed: true })
}

/// Enumerate the Organizations (legal entities) this device knows about.
///
/// SaaS-3 L194 (pre-login org selector source). This is a DEVICE-LOCAL
/// enumeration: it returns the legal_entities belonging to the device tenant
/// (default) and nothing else. It is callable before authentication because it
/// reveals only org ids/names (device configuration, not account secrets), and
/// it is the enumerated allow-list that create_session and switch_organization
/// constrain org selection to — no cross-tenant identity broker exists.
///
/// # Errors
///
/// Returns [BridgeError::Core] when the entity list fails.
pub async fn list_organizations(
    ctx: &BridgeCtx<'_>,
) -> Result<Vec<OrganizationSummary>, BridgeError> {
    let orgs = Store::new(&*ctx.lock_global().await)
        .list_legal_entities("default")?
        .into_iter()
        .map(|le| OrganizationSummary {
            id: le.id,
            name: le.name,
        })
        .collect();
    Ok(orgs)
}

/// Check whether any staff accounts exist in the database.
///
/// Used on startup to decide whether to show the owner bootstrap screen
/// (CreatePinScreen) or the regular login screen. This is a pre-auth query —
/// it does not reveal any account details, only whether the users table is
/// non-empty.
///
/// # Errors
///
/// Returns [BridgeError::Core] when the user list fails.
pub async fn has_users(ctx: &BridgeCtx<'_>) -> Result<HasUsersResult, BridgeError> {
    let users = Store::new(&*ctx.lock_global().await).list_users()?;
    Ok(HasUsersResult {
        has_users: !users.is_empty(),
    })
}

/// Destroy an active session, invalidating the token.
///
/// ADR #4 / ADR #7: called on logout or store switch. After this call, any
/// commands using the old token fail with InvalidSession. Records a logout
/// security event when the token actually resolved; an unknown or already-
/// evicted token records nothing, so a replayed logout cannot manufacture
/// phantom events.
///
/// # Errors
///
/// Returns [BridgeError::Internal] with the shell's exact poisoned-lock text
/// when the session map's write lock is poisoned, and [BridgeError::Core] on
/// a DB failure while recording the event.
pub async fn destroy_session(ctx: &BridgeCtx<'_>, session_token: &str) -> Result<(), BridgeError> {
    // Take the context out with the token so the logout event can name who
    // left. The std RwLock guard is scoped and dropped before the DB await —
    // it is not Send and must never be held across it.
    let session = {
        let mut sessions = ctx
            .sessions
            .write()
            .map_err(|e| BridgeError::Internal(format!("session store lock poisoned: {e}")))?;
        sessions.remove(session_token)
    };

    if let Some(session) = session {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        let username = store
            .get_user(&session.user_id)
            .ok()
            .flatten()
            .map(|u| u.username)
            .unwrap_or_default();
        record_security_event(
            &store,
            &SecurityEvent::logout(&session.user_id, username, Some(&session.terminal_id)),
            ctx.debug_upgrade,
        );
    }

    tracing::info!("session destroyed");
    Ok(())
}

/// Refresh the current session's TTL so long-lived screens (analytics,
/// reports, dashboards) keep the session alive during active use.
///
/// ADR #7: extends expires_at to now + the effective session TTL for a
/// still-valid session, identical to the expiry create_session assigns.
/// Returns InvalidSession when the token is unknown or already expired
/// (matching resolve_session), so the frontend hears about a dead
/// session through the same typed error as any command. The effective
/// TTL is always bounded (non-positive config falls back to 24h), so
/// keepalive stamps an expiry even onto a legacy no-expiry entry.
///
/// The holder is re-read live before extension, as `refresh_picker_ticket`
/// re-reads before minting: map-only extension let a dead account ping its
/// token forever. A dead holder is refused and evicted.
///
/// # Errors
///
/// Returns [BridgeError::InvalidSession] for an unknown/expired token or a
/// dead holder, and [BridgeError::Internal] with the shell's exact
/// poisoned-lock text.
pub fn session_keepalive(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<SessionKeepaliveResult, BridgeError> {
    session_keepalive_with_clock(ctx, session_token, &now_ts)
}

/// [`session_keepalive`] with the clock read injected, so the
/// pre-epoch refusal arm is reachable from a test without moving the
/// system clock. The read is a closure, not a value, so it still
/// happens at the same point in the sequence: after the unknown /
/// expired token refusals, which keep their `InvalidSession` answer
/// (and the eviction) even when the clock is unreadable.
///
/// The seam is a trait object, not a generic `impl FnOnce`, on
/// purpose: a generic seam monomorphises a second copy of the door
/// for every test closure, and the production copy's refusal arms
/// (unreadable clock, faulting verifier, poisoned mint) then read
/// as uncovered lines no test can reach. One shared body means the
/// arms the tests drive are the arms production runs. The same
/// applies to the switch and impersonation seams below.
///
/// The `Send + Sync` bound is load-bearing, not decoration: these
/// bodies are awaited inside Tauri commands, whose command futures
/// must be `Send`, so the clock reference is held across an `await`
/// and has to be shareable across threads. Without the bound the
/// desktop and tablet shells stop compiling with `dyn Fn() ->
/// Option<i64> cannot be shared between threads safely` (measured
/// 2026-12-27 on `cargo check -p kasirmu-app --all-features`).
pub(super) fn session_keepalive_with_clock(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    now_ts: &(dyn Fn() -> Option<i64> + Send + Sync),
) -> Result<SessionKeepaliveResult, BridgeError> {
    let mut store = ctx
        .sessions
        .write()
        .map_err(|e| BridgeError::Internal(format!("session store lock poisoned: {e}")))?;

    // One lookup under the write lock: the entry checked for
    // expiry is the entry refreshed, so there is no second
    // lookup whose missing arm would have to guess. The clock
    // read stays after the unknown/expired refusals and before
    // the mutation, so an unreadable clock leaves the stored
    // expiry untouched.
    let mut evict = false;
    let expires_at = match store.get_mut(session_token) {
        None => return Err(BridgeError::InvalidSession),
        Some(entry) if entry.is_expired() || !super::account_is_live(ctx, &entry.user_id) => {
            evict = true;
            None
        }
        Some(entry) => {
            let Some(now_ts) = now_ts() else {
                return Err(BridgeError::Internal(
                    "system clock is before the UNIX epoch; refusing to refresh a session expiry"
                        .into(),
                ));
            };
            let expires_at = ctx.session_expiry_from(now_ts);
            entry.expires_at = Some(expires_at);
            Some(expires_at)
        }
    };
    if evict {
        store.remove(session_token);
        return Err(BridgeError::InvalidSession);
    }

    tracing::debug!(ttl_seconds = %ctx.session_ttl_seconds, "session keepalive");
    Ok(SessionKeepaliveResult { expires_at })
}

/// Switch the active Organization (legal entity) for an authenticated session.
///
/// SaaS-3 L194. The sequence is fail-closed and mirrors the impersonation
/// guard, but the leak class it closes is different: it must never leave BOTH
/// the old and new tokens live. So it INVALIDATES the current token FIRST (old
/// token dead before any new session exists), then mints a fresh session whose
/// scope re-derives from the user assignment alone — no credential carryover,
/// no grant merge.
///
/// Steps (verbatim order from the command body):
/// 1. Resolve + authenticate the current session (caller identity).
/// 2. The chosen org must be in the device-local enumerated set.
/// 3. The user assignment must cover the org (assignment_covers_resource with
///    ScopeType::LegalEntity) — fail-closed, mirroring the impersonation guard.
/// 4. FULL re-authentication: the PIN is verified against the users stored
///    pin_hash — no credential carryover from the old session. The attempt
///    is recorded in the shared per-account login limiter (the verify_pin
///    bucket) before comparison and cleared on success, so this door
///    cannot be used to guess PINs past the lockout.
/// 5. check_tenant_integrity re-runs on the single already-open tenant DB as
///    defense-in-depth, exactly as at startup.
/// 6. Invalidate the old token, THEN mint the new session through
///    [insert_session] — the shared mint primitive, so the prune, the
///    deterministic LRU eviction, the poisoned-lock text and the trailing
///    location-cache invalidation are identical to every other login.
///
/// # Errors
///
/// Returns [BridgeError::InvalidSession] for a dead token,
/// [BridgeError::Invalid] for "Unknown organization" / an uncovered org / a
/// missing user / an "invalid PIN", [BridgeError::Internal] for a PIN-hash
/// library failure, an integrity-check failure or a poisoned session lock, and
/// [BridgeError::Core] on DB errors.
pub async fn switch_organization(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    org_id: &str,
    pin: &str,
) -> Result<CreateSessionResult, BridgeError> {
    switch_organization_with_clock(ctx, session_token, org_id, pin, &now_ts).await
}

/// [`switch_organization`] with the clock read injected, so the
/// pre-epoch refusal arm is reachable from a test without moving the
/// system clock. The read is a closure, not a value, so it still
/// happens after every check and before the old token is
/// invalidated: a clock fault refuses the switch with the live
/// session intact.
pub(super) async fn switch_organization_with_clock(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    org_id: &str,
    pin: &str,
    now_ts: &(dyn Fn() -> Option<i64> + Send + Sync),
) -> Result<CreateSessionResult, BridgeError> {
    switch_organization_with_clock_and_verifier(
        ctx,
        session_token,
        org_id,
        pin,
        now_ts,
        &Argon2PinVerifier,
    )
    .await
}

/// [`switch_organization_with_clock`] with the PIN verifier
/// injected, mirroring `staff_login_with`: the production
/// verifier answers `Ok(false)` for every malformed hash, so
/// its library-fault arm cannot be driven through a stored row,
/// and a faulting verifier must refuse the switch as `Internal`
/// with the old token live — never as a wrong PIN, never as a
/// pass.
pub(super) async fn switch_organization_with_clock_and_verifier(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    org_id: &str,
    pin: &str,
    now_ts: &(dyn Fn() -> Option<i64> + Send + Sync),
    verifier: &dyn PinVerifier,
) -> Result<CreateSessionResult, BridgeError> {
    // 1. Resolve + authenticate the current session.
    let current = ctx.resolve_session(session_token)?;
    let user_id = current.user_id.clone();

    // 2-5. Verify org, assignment, PIN and tenant integrity under a
    // SINGLE DB lock (O-M31, the tablet body's shape): the four checks
    // must observe one consistent DB state, with no lock-drop window
    // between the assignment gate and the PIN re-authentication.
    let (org_name, role_id) = {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);

        // 2. Enumerated-list-only: the org must be one this device knows.
        let org_name = store
            .get_legal_entity("default", org_id)?
            .map(|le| le.name)
            .ok_or_else(|| {
                tracing::warn!(
                    user_id = %user_id,
                    org_id = %org_id,
                    "organization switch denied — org not in device-local enumerated set"
                );
                BridgeError::Invalid("Unknown organization".into())
            })?;

        // 3. Assignment gate (fail-closed — mirrors the impersonation guard).
        let covered = store.assignment_covers_resource(&user_id, ScopeType::LegalEntity, org_id)?;
        if !covered.unwrap_or(false) {
            tracing::warn!(
                user_id = %user_id,
                org_id = %org_id,
                "organization switch denied — assignment does not cover org"
            );
            return Err(BridgeError::Invalid(
                "User does not have access to this organization".into(),
            ));
        }

        // 4. FULL re-authentication — no credential carryover.
        // Dead = missing (staff_login posture): deactivated OR trashed
        // (deleted_at set, is_active never cleared) must not trade a
        // pre-death token plus PIN for a fresh session past account
        // revalidation — the verify_pin live-roster predicate.
        if !store.user_is_live(&user_id)? {
            return Err(BridgeError::Invalid("user not found".into()));
        }
        let (username, pin_hash, role_id): (String, String, String) =
            rusqlite::OptionalExtension::optional(db.query_row(
                "SELECT username, pin_hash, role_id FROM users WHERE id = ?1",
                rusqlite::params![user_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ))?
            .ok_or_else(|| BridgeError::Invalid("user not found".into()))?;
        // Record through the shared per-account limiter before
        // comparing, exactly as verify_pin does: this re-authentication
        // is a PIN-guessing door for whoever holds the live token, and
        // it previously compared with no limiter at all.
        record_session_pin_attempt(&store, &username)?;
        let valid = verifier.verify(pin, &pin_hash)?;
        if !valid {
            tracing::warn!(
                user_id = %user_id,
                org_id = %org_id,
                "organization switch denied — PIN re-authentication failed"
            );
            return Err(BridgeError::Invalid("invalid PIN".into()));
        }
        // PIN correct — clear the shared limiter for this account.
        store.clear_login_attempts(&username)?;

        // 5. Defense-in-depth: re-run tenant integrity on the active DB.
        store
            .check_tenant_integrity()
            .map_err(|e| BridgeError::Internal(format!("tenant integrity check: {e}")))?;

        (org_name, role_id)
    };

    // The mint timestamp is read BEFORE the old token dies: a clock
    // fault must refuse the switch with the live session intact, the
    // same posture every check above takes. Only the mint itself may
    // strand the old token, and only because the alternative — both
    // tokens live — is the leak this sequence exists to close.
    let Some(now_ts) = now_ts() else {
        return Err(BridgeError::Internal(
            "system clock is before the UNIX epoch; refusing to mint a switched session".into(),
        ));
    };

    // 6. INVALIDATE the old token FIRST, then mint the new session.
    invalidate_session(ctx, session_token);

    let token = insert_session(
        ctx,
        &user_id,
        &role_id,
        &current.terminal_id,
        &current.store_id,
        &current.instance_id,
        &current.type_key,
        now_ts,
    )?;

    // Security audit (todo-global-saas-3.md L227 multi-org follow-up): a
    // successful switch is a full re-authentication that re-scopes the
    // operator's data authority, so it is recorded like the other session
    // lifecycle events. Emitted only on the success path — the deny paths
    // above already log and leave no re-scoped session behind. A write
    // failure or tier skip never fails the switch itself (the
    // record_security_event helper logs and continues).
    {
        // Everything the audit write needs — the DB guard, the Store
        // borrow over it, the username lookup and the write itself —
        // lives and dies inside this scope. Nothing borrows the guard
        // across an await or outlives it, so the async future stays
        // Send (the same shape destroy_session uses for its logout
        // event).
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        let username = store
            .get_user(&user_id)
            .ok()
            .flatten()
            .map(|u| u.username)
            .unwrap_or_default();
        record_security_event(
            &store,
            &SecurityEvent::org_switch(
                user_id.clone(),
                username,
                Some(current.terminal_id.clone()),
                org_id.to_string(),
            ),
            ctx.debug_upgrade,
        );
    }

    tracing::info!(user_id = %user_id, org_id = %org_id, "organization switched");

    Ok(CreateSessionResult {
        session_token: token,
        context: SessionContextDto {
            user_id,
            role_id,
            store_id: current.store_id.clone(),
            instance_id: current.instance_id.clone(),
            type_key: current.type_key.clone(),
            terminal_id: current.terminal_id.clone(),
            org_label: Some(org_name),
        },
    })
}

/// Begin an operator impersonation session for support.
///
/// The caller must present a valid operator session that holds the
/// operator:impersonate capability (granted to the ADMIN preset; OWNER
/// inherits it via *). The produced session carries ONLY the target user's
/// scope and grants — the impersonated context reuses the operator's
/// store/instance/type/terminal scope with the target's user_id/role_id. The
/// operator's own grants are never merged, and operator:impersonate is never
/// propagated into the produced token, so privilege amplification is
/// structurally impossible.
///
/// The target must belong to the operator's authorized tenant scope (the same
/// store/instance); otherwise the request is denied fail-closed. The session is
/// short-lived ([IMPERSONATION_SESSION_TTL_SECONDS]) and an
/// impersonate.start security event is recorded naming the operator (actor) and
/// the impersonated user (subject) — still BEFORE the mint, as the command body
/// did. The mint itself runs through [insert_session_at] because this path
/// pins its own expiry instead of the cached session TTL.
///
/// # Errors
///
/// Returns [BridgeError::InvalidSession] for a dead operator token,
/// [BridgeError::PermissionDenied] for a missing capability, a non-live
/// operator account or a target outside the operator's tenant scope,
/// [BridgeError::Invalid] for an empty,
/// unknown or non-live target, [BridgeError::Internal] with the shell's exact
/// poisoned-lock text, and [BridgeError::Core] on DB errors.
pub async fn impersonate_user_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    target_user_id: &str,
) -> Result<CreateSessionResult, BridgeError> {
    impersonate_user_scoped_with_clock(ctx, session_token, target_user_id, &now_ts).await
}

/// [`impersonate_user_scoped`] with the clock read injected, so the
/// pre-epoch refusal arm is reachable from a test without moving the
/// system clock. The read is a closure, not a value, so it still
/// happens after the capability / target / tenant-scope checks and
/// before the audit event and the mint: a clock fault records
/// nothing and mints nothing.
pub(super) async fn impersonate_user_scoped_with_clock(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    target_user_id: &str,
    now_ts: &(dyn Fn() -> Option<i64> + Send + Sync),
) -> Result<CreateSessionResult, BridgeError> {
    // 1. Resolve and authenticate the operator's own session.
    let operator = ctx.resolve_session(session_token)?;

    // 2. Capability gate: the operator must hold operator:impersonate. This
    //    locks the DB internally and releases before returning, so the later
    //    locks below cannot deadlock.
    ctx.require_session_permission(&operator, kasirmu_core::permissions::OPERATOR_IMPERSONATE)
        .await?;

    // 3. Validate the target identifier (H-3: no empty input).
    if target_user_id.trim().is_empty() {
        return Err(BridgeError::Invalid(
            "target_user_id must not be empty".into(),
        ));
    }

    // 4. Resolve the target user and enforce tenant isolation within a single
    //    DB lock.
    let (target_id, target_username, target_role_id) = {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);

        // Dead = missing (the verify_pin / switch_organization posture):
        // get_user selects no deleted_at and verify_instance_access checks
        // is_active only, so a trashed-but-active target would otherwise
        // mint a session resolve_session honours on first use. Refuse
        // here, before the audit event and the mint, exactly as the
        // unknown-target arm does. The operator's own liveness is read
        // through the same core seam: the capability gate reads the
        // operator through get_user too, and resolve_session's account
        // revalidation skips the first resolve and then windows, so a
        // trashed-but-active operator with a still-valid session would
        // otherwise impersonate a live target. A deactivated operator
        // is already denied by the capability gate; this arm gives the
        // trashed shape the same PermissionDenied, before audit/mint.
        // Target first, operator second, preserving the refusal
        // precedence the one-statement read had: a dead or unknown
        // target answers Invalid even when the operator is dead too.
        if !store.user_is_live(target_user_id)? {
            return Err(BridgeError::Invalid(format!(
                "no such user: {target_user_id}"
            )));
        }
        if !store.user_is_live(&operator.user_id)? {
            return Err(BridgeError::PermissionDenied("operator not live".into()));
        }
        let target: (String, String, String) =
            rusqlite::OptionalExtension::optional(db.query_row(
                "SELECT id, username, role_id FROM users WHERE id = ?1",
                rusqlite::params![target_user_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            ))?
            .ok_or_else(|| BridgeError::Invalid(format!("no such user: {target_user_id}")))?;

        // Tenant-isolation guard: the target must be reachable from the
        // operator's authorized store/instance. Impersonation never crosses a
        // tenant boundary.
        if !store.verify_instance_access(
            &target.2,
            &target.0,
            &operator.instance_id,
            &operator.store_id,
        )? {
            tracing::warn!(
                operator = %operator.user_id,
                target = %target.0,
                operator_instance = %operator.instance_id,
                operator_store = %operator.store_id,
                "impersonation denied — target outside operator tenant scope"
            );
            return Err(BridgeError::PermissionDenied(
                "Target user is outside the operator's authorized tenant scope".into(),
            ));
        }

        (target.0, target.1, target.2)
    };

    // Snapshot time once for both the expiry and the creation timestamp.
    let Some(now_ts) = now_ts() else {
        return Err(BridgeError::Internal(
            "system clock is before the UNIX epoch; refusing to mint an impersonation session"
                .into(),
        ));
    };

    // 5. Record the start event (actor = operator, subject = target). The
    //    produced session reuses the operator's scope with the target's
    //    identity, so the audit must name BOTH the operator (actor) and the
    //    impersonated user (subject) explicitly.
    {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        // Resolve the operator's username for the audit actor field; fall back
        // to the id (e.g. when the operator row is unavailable) rather than
        // failing the whole impersonation over an audit detail.
        let operator_username = store
            .get_user(&operator.user_id)?
            .map(|u| u.username)
            .unwrap_or_else(|| operator.user_id.clone());
        record_security_event(
            &store,
            &SecurityEvent::impersonate_start(
                operator.user_id.clone(),
                operator_username,
                target_id.clone(),
                target_username,
                Some(operator.terminal_id.clone()),
            ),
            ctx.debug_upgrade,
        );
    }

    // 6. Insert the target-scoped session through the shared mint primitive
    //    (prune-at-200 / LRU-at-256 / location-cache invalidation), pinned to
    //    the short impersonation lifetime.
    let token = insert_session_at(
        ctx,
        &target_id,
        &target_role_id,
        &operator.terminal_id,
        &operator.store_id,
        &operator.instance_id,
        &operator.type_key,
        now_ts,
        Some(now_ts + IMPERSONATION_SESSION_TTL_SECONDS),
    )?;

    tracing::info!(
        operator = %operator.user_id,
        target = %target_id,
        ttl_seconds = %IMPERSONATION_SESSION_TTL_SECONDS,
        "impersonation session started"
    );

    Ok(CreateSessionResult {
        session_token: token,
        context: SessionContextDto {
            user_id: target_id,
            role_id: target_role_id,
            store_id: operator.store_id,
            instance_id: operator.instance_id,
            type_key: operator.type_key,
            terminal_id: operator.terminal_id,
            org_label: None,
        },
    })
}
