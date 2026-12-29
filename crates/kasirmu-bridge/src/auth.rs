//! Auth command bodies (Wave B / B4a) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/auth.rs`.
//!
//! Key items: [`record_security_event`](crate::auth::record_security_event) (the desktop's single security-event
//! sink, shared with `commands/staff.rs`), [[`insert_session`](crate::auth::insert_session)] (the session
//! mint primitive — lazy prune, deterministic LRU eviction, location-cache
//! invalidation) and the headless [`staff_login`](crate::auth::staff_login), [`create_session`](crate::auth::create_session),
//! [`verify_pin`](crate::auth::verify_pin) and [`refresh_picker_ticket`](crate::auth::refresh_picker_ticket) operations.
//!
//! Gate order is a verbatim port of the command bodies: user lookup → rate
//! limit → active check → PIN verify → backoff clear → ticket mint → security
//! events for login, and ticket verify → user match → instance access →
//! subscription entitlement → prune → LRU evict → insert → invalidate for
//! session creation. Errors are `BridgeError`s that the shim maps to
//! `AppError` variant-for-variant, so the wire shape never moves.
//!
//! `ctx.sessions` IS the shell's shared session map: minting here is visible to
//! `AppState::resolve_session` with no copying. No `.await` happens while the
//! write guard is held.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use foundation::time_verdict::{Boundary::Inclusive, window_verdict};
use foundation::validate_identity_exact;
use kasirmu_core::Settings;
use kasirmu_core::auth::LoginSession;
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::db::audit_security::{
    SECURITY_REASON_BAD_PIN, SECURITY_REASON_INACTIVE, SECURITY_REASON_RATE_LIMITED,
    SECURITY_REASON_UNKNOWN_USER, SecurityEvent,
};
use kasirmu_core::session::SessionContext;
use kasirmu_core::subscription::TenantSubscription;
use kasirmu_security::mask::mask_token;
use platform_core::settings::keys;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Read the Unix clock, refusing a pre-epoch value rather than defaulting to 0.
///
/// Every timestamp this module hands to a session or a picker ticket is derived
/// from this, and 0 is the one value that must never be assumed. A session minted
/// at 0 expires in 1970 and a picker-ticket expiry compared against 0 is never
/// "in the past", so `.unwrap_or_default()` — which is what this replaced, in
/// three separate places — turned an unreadable clock into a clock that trusts
/// every stale credential.
///
/// Returning `None` is the fail-closed answer: the caller denies. It is a
/// `Result`-free helper because the only sensible response is a denial, and
/// making each caller match on an error would invite one of them to default.
///
/// `pub(crate)` on purpose, and the scoping was load-bearing in the wrong
/// direction: this was private to this module while THREE callers elsewhere kept
/// their own `.unwrap_or_default()` copies — the picker-ticket verifies in
/// `workspaces.rs` (two) and the ticket mint in `staff.rs`. A fix that stops at a
/// module boundary leaves exactly the duplicates ADR-49 creates. Reach for this
/// helper rather than a fresh `SystemTime::now()` in any new caller.
pub(crate) fn now_unix_secs() -> Option<i64> {
    unix_secs_from(SystemTime::now().duration_since(UNIX_EPOCH))
}

/// The fail-closed reading of a clock result, split from
/// [`now_unix_secs`] so both refusal arms are reachable from a test:
/// a pre-epoch clock (`Err`) and a duration too large for `i64`
/// seconds both answer `None`, never 0 and never a wrapped value.
fn unix_secs_from(
    since_epoch: Result<std::time::Duration, std::time::SystemTimeError>,
) -> Option<i64> {
    match since_epoch {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(e) => {
            tracing::error!(
                error = %e,
                "system clock is before the UNIX epoch; refusing to mint or verify a credential against it"
            );
            None
        }
    }
}

/// The current Unix second, or the caller's refusal when the clock is
/// unreadable. Each credential door names its own refusal text; the
/// shared part is that `None` is an `Internal` denial, never a
/// defaulted timestamp the door proceeds with.
pub(crate) fn now_or_refuse(refusal: &str) -> Result<i64, BridgeError> {
    now_or_refuse_from(now_unix_secs(), refusal)
}

/// [`now_or_refuse`] over an injected reading, so the refusal arm is
/// testable without setting the machine clock before the epoch.
fn now_or_refuse_from(now: Option<i64>, refusal: &str) -> Result<i64, BridgeError> {
    now.ok_or_else(|| BridgeError::Internal(refusal.to_owned()))
}
use crate::picker;

/// Arguments for the `staff_login` command.
#[derive(Deserialize, specta::Type)]
pub struct StaffLoginArgs {
    /// Staff username (case-sensitive).
    pub username: String,
    /// Plain-text PIN entered by the staff member.
    pub pin: String,
    /// Optional device/terminal identifier the client already holds.
    ///
    /// This is a *claim*, and only an already-registered one is honoured:
    /// STAFF-07's per-device abuse controls are keyed on an id the server
    /// trusts (the host name — `COMPUTERNAME`/`HOSTNAME` — or an id this
    /// account registered earlier). An unregistered value is discarded and a
    /// fresh id is minted, returned in [`StaffLoginResult::device_id`], so a
    /// caller can never adopt another device's identity while distributed
    /// brute-force from a single terminal stays bounded.
    #[serde(default)]
    pub device_id: Option<String>,
}
impl std::fmt::Debug for StaffLoginArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StaffLoginArgs")
            .field("username", &self.username)
            .field("pin", &"<redacted>")
            .field("device_id", &self.device_id)
            .finish()
    }
}

/// Result of a successful staff login.
#[derive(Debug, Serialize, specta::Type)]
pub struct StaffLoginResult {
    /// Session info including user id, display name, and role.
    pub session: LoginSession,
    /// Short-lived picker ticket (audit-open-findings residual).
    ///
    /// The pre-session `list_workspaces` / `list_workspace_screens`
    /// commands verify this ticket and resolve the caller's REAL role
    /// from the database — caller-supplied `role_id` / `user_id` are
    /// never trusted for the workspace picker.
    pub picker_ticket: String,
    /// The device id this login was recorded under (L3).
    ///
    /// Server-issued: either the caller's id, because this account had already
    /// registered it, or one minted for this login. The client persists it and
    /// presents it on the next login — which is the only way an id becomes
    /// "registered". It is never an identity on its own.
    pub device_id: String,
}

/// Arguments for `create_session`.
#[derive(Debug, Deserialize, specta::Type)]
pub struct CreateSessionArgs {
    /// The authenticated user ID (must match the picker ticket).
    pub user_id: String,
    /// The user's active role ID.
    pub role_id: String,
    /// The resolved store ID.
    pub store_id: String,
    /// The resolved workspace instance ID.
    pub instance_id: String,
    /// The workspace type key — a CLAIM, validated against the instance
    /// row; the session carries the row's value, never this one.
    pub type_key: String,
    /// The terminal/device ID — a CLAIM, validated against the identity
    /// the shell resolved and the terminal's binding; the session
    /// carries the registered terminal row id when one resolves.
    pub terminal_id: String,
    /// HMAC-signed picker ticket from `staff_login`/`bootstrap_owner`.
    /// Used to authenticate the caller's identity before minting a session.
    pub picker_ticket: String,
    /// Optional Organization (legal entity) id the session should be scoped to.
    ///
    /// SaaS-3 L194: this is a routing hint only — never an authentication or
    /// authorization input. The session authority derives from the user
    /// assignments row. create_session validates that the org is in the
    /// device-local enumerated set (legal_entities for tenant "default") and
    /// that the user assignment covers it (assignment_covers_resource with
    /// ScopeType::LegalEntity) before setting the display-only org_label.
    /// An org not on the device, or one the user cannot access, is refused
    /// (fail-closed), mirroring the impersonation guard.
    #[serde(default)]
    pub org_id: Option<String>,
}

/// Result of `create_session` — returns the opaque session token.
#[derive(Serialize, specta::Type)]
pub struct CreateSessionResult {
    /// Opaque session token to be passed with every subsequent command.
    pub session_token: String,
    /// The resolved session context (for frontend display).
    pub context: SessionContextDto,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for CreateSessionResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateSessionResult")
            .field("session_token", &"<redacted>")
            .field("context", &self.context)
            .finish()
    }
}

/// Lightweight session context DTO for the frontend.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionContextDto {
    /// ID of the associated user.
    pub user_id: String,
    /// ID of the associated role.
    pub role_id: String,
    /// ID of the associated store.
    pub store_id: String,
    /// ID of the associated instance.
    pub instance_id: String,
    /// Type Key.
    pub type_key: String,
    /// ID of the associated terminal.
    pub terminal_id: String,
    /// Display-only label for the Organization (legal entity) this session is
    /// scoped to. NEVER an authentication or authorization input — purely for
    /// UI presentation (SaaS-3 L194). The session authority derives from the
    /// user assignments row, not from this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_label: Option<String>,
}

/// Result of `refresh_picker_ticket` — a fresh HMAC-signed ticket.
#[derive(Debug, Serialize, specta::Type)]
pub struct RefreshPickerTicketResult {
    /// Fresh picker ticket valid for another 5 minutes.
    pub picker_ticket: String,
}

/// The desktop's single security-event sink — the auth paths and the
/// staff-management paths both route here (todo-global-saas-2.md P1
/// "audit baseline").
///
/// Deliberately infallible from the caller's point of view: a failed audit
/// write is not a reason to refuse a correct PIN or destroy a session, so the
/// `Err` arm logs and drops. `Ok(false)` is the Free-tier gate — that tenant
/// keeps no tenant-facing audit records — and is silent by design.
///
/// Takes a borrowed [`Store`] rather than the whole context because every
/// login site already holds the global DB lock; re-entering it would deadlock
/// the tokio mutex.
///
/// `debug_upgrade` is the caller's per-client policy, carried on
/// [`BridgeCtx::debug_upgrade`](crate::ctx::BridgeCtx::debug_upgrade) and
/// passed through unchanged: desktop injects `true` (matching its other
/// tier reads, `require_audit_tier`; `apply_debug_upgrade` is
/// `cfg!(debug_assertions)`-gated, so only a dev build promotes its own
/// active Free row), tablet injects `false` so it never mirrors the
/// desktop divergence. The shared store documents the same split
/// (`kasirmu-core/src/db/audit_security.rs`). Merging the two values is a
/// decision needing its own ruling, not a consolidation cleanup;
/// `the_debug_upgrade_policy_is_per_client_by_design` in the tablet auth
/// tests pins all legs as text.
pub fn record_security_event(store: &Store, event: &SecurityEvent, debug_upgrade: bool) {
    match store.record_security_event(event, debug_upgrade) {
        Ok(true) => {}
        Ok(false) => tracing::debug!(
            action = event.action,
            "security event skipped: tier carries no audit retention entitlement"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            action = event.action,
            "security event write failed — authentication continues"
        ),
    }
}

/// Mint a session into the shell's shared session map and return its token.
///
/// Verbatim port of the `create_session` store section: UUID v7 token, expiry
/// from the effective TTL (always bounded — non-positive config falls
/// back to 24h, absurd values clamp; no immortal sessions), lazy prune at 200
/// entries, a collision warning, deterministic LRU eviction at
/// `MAX_SESSIONS` = 256 by oldest `created_at`, then the insert, then
/// `invalidate_location_cache()` so no location binding from the previous
/// session carries over.
///
/// # Errors
///
/// Returns [`BridgeError::Internal`] with the shell's exact
/// "session store lock poisoned" text when the map's lock is poisoned.
#[allow(clippy::too_many_arguments)] // the flat list IS the session row; see insert_session_at
pub fn insert_session(
    ctx: &BridgeCtx<'_>,
    user_id: &str,
    role_id: &str,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
    type_key: &str,
    now_ts: i64,
) -> Result<String, BridgeError> {
    // Compute session expiry from the effective TTL: always Some,
    // always bounded (see foundation::constants::effective_session_ttl_seconds).
    let expires_at = Some(ctx.session_expiry_from(now_ts));
    insert_session_at(
        ctx,
        user_id,
        role_id,
        terminal_id,
        store_id,
        instance_id,
        type_key,
        now_ts,
        expires_at,
    )
}

/// The same mint primitive with the expiry supplied by the caller.
///
/// [[`insert_session`]] is the TTL-aware form every ordinary login path uses;
/// this variant exists because the impersonation mint deliberately ignores
/// the cached TTL and pins its own short lifetime. Everything else - token
/// shape, lazy prune, collision warning, deterministic LRU eviction, the
/// exact poisoned-lock text and the trailing location-cache invalidation -
/// stays in one place so no caller can drift from it.
///
/// # Errors
///
/// Returns [`BridgeError::Internal`] with the shell's exact
/// "session store lock poisoned" text when the map's lock is poisoned.
#[allow(clippy::too_many_arguments)] // the flat list IS the session row: six identity columns plus the clock, plus the caller's expiry
pub fn insert_session_at(
    ctx: &BridgeCtx<'_>,
    user_id: &str,
    role_id: &str,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
    type_key: &str,
    now_ts: i64,
    expires_at: Option<i64>,
) -> Result<String, BridgeError> {
    // Wave 5: session tokens are bearer credentials, not identifiers.
    // UUIDv7 embeds a millisecond timestamp and carries only ~62 random
    // bits; two v4 UUIDs give 244 random bits with no structure to guess.
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    insert_session_with_token(
        ctx,
        token,
        user_id,
        role_id,
        terminal_id,
        store_id,
        instance_id,
        type_key,
        now_ts,
        expires_at,
    )
}

/// [`insert_session_at`] with the token supplied, so the collision arm
/// is reachable: a minted token collides with a live one only with
/// astronomical improbability, but the overwrite it performs (the new
/// context replaces the old under the same token) is behaviour a test
/// can pin once the token is an input.
#[allow(clippy::too_many_arguments)] // the flat list IS the session row, plus the token
fn insert_session_with_token(
    ctx: &BridgeCtx<'_>,
    token: String,
    user_id: &str,
    role_id: &str,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
    type_key: &str,
    now_ts: i64,
    expires_at: Option<i64>,
) -> Result<String, BridgeError> {
    {
        let mut session_store = ctx
            .sessions
            .write()
            .map_err(|e| BridgeError::Internal(format!("session store lock poisoned: {e}")))?;

        // Lazy prune: sweep expired sessions when the store is near capacity.
        if session_store.len() >= 200 {
            let before = session_store.len();
            session_store.retain(|_, ctx| !ctx.is_expired());
            let pruned = before - session_store.len();
            if pruned > 0 {
                tracing::info!("lazy prune removed {pruned} expired session(s)");
            }
        }

        // Defensive: log if a UUID collision occurs (astronomically unlikely).
        if session_store.contains_key(&token) {
            tracing::warn!(token = %mask_token(&token), "session token collision detected — overwriting");
        }

        // Enforce a maximum session count with deterministic LRU eviction.
        // Iterates all entries to find the oldest by created_at timestamp.
        // With max 256 entries, this is negligible overhead and guarantees
        // fair eviction (unlike the previous non-deterministic keys().next()).
        const MAX_SESSIONS: usize = 256;
        if session_store.len() >= MAX_SESSIONS {
            evict_oldest_session(&mut session_store);
        }

        let context = SessionContext::new(
            user_id.to_owned(),
            role_id.to_owned(),
            terminal_id.to_owned(),
            store_id.to_owned(),
            instance_id.to_owned(),
            type_key.to_owned(),
            expires_at,
            now_ts,
        );
        session_store.insert(token.clone(), context.clone());
    }

    // Invalidate the location cache — a new session means either a fresh
    // login or a workspace switch, so cached location bindings from the
    // previous session should not carry over.
    kasirmu_core::location_resolver::invalidate_location_cache();

    Ok(token)
}

/// Remove the oldest session by `created_at`, warning with the masked
/// token only. Split out of [`insert_session_with_token`] so the
/// empty-map arm is pinned directly: at the call site the map holds at
/// least `MAX_SESSIONS` entries, so an oldest entry always exists
/// there, but the helper itself must no-op on an empty map rather
/// than panic or invent a victim.
fn evict_oldest_session(session_store: &mut HashMap<String, SessionContext>) {
    let oldest_entry = session_store
        .iter()
        .min_by_key(|(_, ctx)| ctx.created_at)
        .map(|(token, _)| token.clone());

    if let Some(old_token) = oldest_entry {
        session_store.remove(&old_token);
        tracing::warn!(
            old_token = %mask_token(&old_token),
            "session store full — evicted oldest session by created_at"
        );
    }
}

/// Authenticate a staff member by username and PIN.
///
/// Verbatim port of the `staff_login` command body: uniform credential
/// failure (STAFF-06), layered persistent rate limiting with exponential
/// backoff (STAFF-07), a security event on every exit path, then the
/// short-lived picker ticket bound to the authenticated user.
///
/// Two properties beyond the port are load-bearing here (L3):
///
/// * the refusal is uniform in *cost*, not only in wording — an unknown or
///   deactivated account still runs one argon2id verification, against
///   `DUMMY_PIN_HASH`, so the door cannot be timed to enumerate usernames;
/// * the device id that rate limiting and the audit row use is the server's own
///   answer ([`crate::health::get_device_id`] or an id already registered to
///   this account), never a string the caller chose. A presented id the account
///   has not registered is replaced with a freshly minted one and returned on
///   the result, so clients can persist it.
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for the uniform credential failure and the
/// rate-limit lockout, [`BridgeError::Internal`] for a missing role or an
/// argon2 library failure, and [`BridgeError::Core`] on DB errors.
pub async fn staff_login(
    ctx: &BridgeCtx<'_>,
    args: &StaffLoginArgs,
) -> Result<StaffLoginResult, BridgeError> {
    staff_login_with(ctx, args, &Argon2PinVerifier).await
}

/// The host device identity, or the literal `unknown-device` when it
/// cannot be read. Split out of [`staff_login_with`] because
/// [`crate::health::get_device_id`] answers `Ok` on every path today
/// (its own env fallback is the same literal), so the fault arm is
/// unreachable through the door; the posture it pins is that a failed
/// host read degrades to a server-chosen constant — never to the
/// caller's presented id and never to an empty key the limiter would
/// share across terminals.
fn host_device_or_unknown(result: Result<String, BridgeError>) -> String {
    result.unwrap_or_else(|_| "unknown-device".to_owned())
}

/// [`staff_login`] with the PIN comparison injected.
///
/// The verifier is the only part of the door a test needs to observe: the
/// uniform-failure guarantee is "the same verification ran", which is a property
/// of the code path rather than of any wall-clock measurement.
async fn staff_login_with(
    ctx: &BridgeCtx<'_>,
    args: &StaffLoginArgs,
    verifier: &dyn PinVerifier,
) -> Result<StaffLoginResult, BridgeError> {
    let username = args.username.trim().to_lowercase();
    validate_identity_exact("username", &username)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    // S1: Enforce minimum 4-digit PIN at the server boundary.
    // Prevents brute-force on short PINs and keeps client/server in sync.
    if args.pin.len() < 4 {
        return Err(BridgeError::Invalid("PIN must be at least 4 digits".into()));
    }

    // The caller's id is a claim, not an identity: it is honoured only after the
    // account resolves and its own registry lists the id (see
    // `accept_registered_device`). An empty string is no claim at all.
    let presented_device = args.device_id.as_deref().filter(|d| !d.is_empty());

    // STAFF-07: the fallback device key is the server's own host identity,
    // which no caller can choose. Resolved before the DB lock — this is an
    // `async` call and holding the guard across it would make the future
    // non-`Send`.
    let host_device = host_device_or_unknown(crate::health::get_device_id().await);

    let db = ctx.lock_global().await;
    let store = Store::new(&db);

    // The account resolves BEFORE the limiter: the attempt must be keyed on a
    // device id the server trusts, and only the account's own registry can
    // vouch for a presented one.
    let user = store.get_user_by_username(&username)?;
    let accepted_device = match user.as_ref() {
        Some(u) => accept_registered_device(&db, &u.id, presented_device),
        None => None,
    };
    let attempt_device = accepted_device.clone().unwrap_or(host_device);

    // The four refusal arms below differ only in reason and whether an
    // account resolved; the failure event is built once here so the
    // arms cannot drift on what a refusal records.
    let record_failure = |reason: &'static str, user_id: Option<&str>| {
        record_security_event(
            &store,
            &SecurityEvent::login_failed(&username, reason, user_id, Some(&attempt_device)),
            ctx.debug_upgrade,
        );
    };

    // Check rate limiter (persistent — survives app restarts).
    // Records the attempt — on success (PIN correct) we clear the
    // counter; on failure the attempt stays recorded.
    if let Err(retry_after) = store.record_login_attempt_scoped(
        &username,
        Some(attempt_device.as_str()),
        kasirmu_core::db::staff::LoginLimits {
            max_attempts: 3,         // per-account max
            window_secs: 60,         // window secs
            device_max_attempts: 10, // per-device max
            global_max_attempts: 30, // global max
            max_backoff_secs: 3600,  // max backoff secs
        },
    )? {
        // No device id on this line: every id this door handles was either
        // presented by the caller or minted for it, and neither belongs in a
        // log. The audit row below carries the server-resolved one.
        tracing::warn!(
            username = %username,
            retry_after,
            "staff login rate limit exceeded"
        );
        // A lockout is the strongest brute-force signal the limiter emits, so
        // it is recorded even though no credential was ever compared. No
        // account resolved at this point, hence the None user id.
        record_failure(SECURITY_REASON_RATE_LIMITED, None);
        return Err(BridgeError::Invalid(format!(
            "Too many attempts. Try again in {retry_after}s."
        )));
    }

    // L3: an unknown account must cost what a known one costs, so this arm runs
    // the same verification below. `?` keeps the error mapping identical to the
    // real comparison, so a library fault cannot become a cheaper channel either.
    let Some(user) = user else {
        let _ = verifier.verify(&args.pin, DUMMY_PIN_HASH)?;
        // Recorded against the attempted name: an unknown-account probe
        // is reconnaissance and the only identity here is the username.
        record_failure(SECURITY_REASON_UNKNOWN_USER, None);
        return Err(BridgeError::Invalid("invalid username or PIN".into()));
    };

    // Uniform failure — do not reveal that the account is deactivated.
    if !user.is_active {
        tracing::debug!(
            username = %username,
            "staff login: account inactive (uniform error returned)"
        );
        // Deactivation is a credential failure too, so it pays the same dummy
        // comparison as an unknown account instead of returning early (L3).
        let _ = verifier.verify(&args.pin, DUMMY_PIN_HASH)?;
        // The client still hears the uniform message; the distinction lives
        // only in the audit row, which is where it belongs.
        record_failure(SECURITY_REASON_INACTIVE, Some(&user.id));
        return Err(BridgeError::Invalid("invalid username or PIN".into()));
    }

    // Verify PIN against stored hash.
    // `verify_pin` fails closed (Ok(false)) on malformed/placeholder hashes;
    // the Err arm is retained for future argon2 library errors.
    let valid = verifier.verify(&args.pin, &user.pin_hash)?;

    if !valid {
        tracing::debug!(
            username = %username,
            "staff login: wrong PIN (uniform error returned)"
        );
        record_failure(SECURITY_REASON_BAD_PIN, Some(&user.id));
        return Err(BridgeError::Invalid("invalid username or PIN".into()));
    }

    // PIN correct — clear rate limiter for this user and the device the attempt
    // was actually recorded against.
    store.clear_login_attempts(&username)?;
    store.clear_login_attempts_by_device(&attempt_device)?;

    // Look up role for the session.
    let role = store
        .get_role(&user.role_id)?
        .ok_or_else(|| BridgeError::Internal(format!("role {} not found", user.role_id)))?;

    // Granted keys ride the session so UI gates mirror the backend
    // registry. A trashed role grants nothing, so it carries no keys
    // either; the role row still names the session (identity, not a
    // grant), and a MISSING row above stays an Internal data fault.
    let permissions = if store.role_is_live(&role.id)? {
        role.permission_keys()
    } else {
        vec![]
    };

    // L3: the device identity is issued here, not accepted from the caller. A
    // registered id is echoed back unchanged (existing pairings keep working);
    // anything else is minted and registered against this account, so the
    // response always carries an id the client can persist and re-present.
    let device_id = match accepted_device {
        Some(registered) => registered,
        None => issue_device_id(&db, &user.id),
    };

    // Recorded only once the login is genuinely going to succeed: the role
    // above is the last thing that can fail it. Still inside the DB lock, so
    // the write shares the store the attempt was authenticated against.
    record_security_event(
        &store,
        &SecurityEvent::login_success(&user.id, &user.username, Some(device_id.as_str())),
        ctx.debug_upgrade,
    );

    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Mint the short-lived picker ticket bound to this authenticated
    // user. It is only valid for the pre-session workspace picker;
    // `create_session` hands out the opaque session token afterwards.
    // Fail closed: a pre-epoch clock would mint a ticket whose expiry is
    // meaningless, and `now_ts` also rides the session's `created_at`.
    let now_ts =
        now_or_refuse("system clock is before the UNIX epoch; refusing to mint a session")?;
    let picker_ticket = picker::sign_picker_ticket(
        &ctx.picker_ticket_secret,
        &user.id,
        now_ts + picker::PICKER_TICKET_TTL_SECS,
    );

    Ok(StaffLoginResult {
        session: LoginSession {
            user_id: user.id,
            display_name: user.display_name,
            role_name: role.name,
            role_id: role.id,
            permissions,
        },
        picker_ticket,
        device_id,
    })
}

/// Fixed argon2id PHC string that stands in for a stored hash when there is no
/// account to compare against.
///
/// An unknown username has no hash, so the naive implementation skips the
/// verification entirely and answers measurably faster than the wrong-PIN arm —
/// a username-enumeration oracle. This digest is real (`hash_pin` produced it:
/// argon2id, `m=19456,t=2,p=1`, the parameters every stored hash uses) and it
/// hashes a throwaway PIN that is no account's credential, so verifying against
/// it costs exactly what a real comparison costs and can never authenticate.
///
/// The salt and digest bytes are random-looking on purpose: a placeholder such
/// as `$SALT$HASH` is rejected by the parser before any work happens, which is
/// precisely the hole this closes.
const DUMMY_PIN_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$YA+LdvKvcj0f+BCJWrp1KA$zmf3wkXleUaK1a17SjUm4btcReGnzcxLL/fkVuAtQCs";

/// How many device ids are remembered per account, newest last.
const MAX_REGISTERED_DEVICE_IDS: usize = 8;

/// The one comparison the login door performs against a stored hash.
///
/// Injected so a test can assert the work HAPPENED (one call, against which
/// hash) instead of measuring wall time, which is not a stable assertion in CI.
trait PinVerifier: Send + Sync {
    /// Compare `pin` against the PHC string `phc_hash`; `Ok(false)` on mismatch.
    fn verify(&self, pin: &str, phc_hash: &str) -> Result<bool, BridgeError>;
}

/// The production verifier: argon2id through [`kasirmu_core::auth::verify_pin`].
struct Argon2PinVerifier;

impl PinVerifier for Argon2PinVerifier {
    fn verify(&self, pin: &str, phc_hash: &str) -> Result<bool, BridgeError> {
        pin_verification(kasirmu_core::auth::verify_pin(pin, phc_hash))
    }
}

/// Maps a PIN-verification library result onto the bridge error
/// shape: a library fault is `Internal`, never a mismatch a
/// caller could read as "wrong PIN" and never a pass. Split over
/// the result so the fault arm is reachable in a test — the
/// production verifier answers `Ok(false)` for every malformed
/// hash, so no stored row can drive it today, and the arm must
/// stay pinned against the day the library gains a real failure.
fn pin_verification(
    result: Result<bool, platform_core::PlatformError>,
) -> Result<bool, BridgeError> {
    result.map_err(|e| BridgeError::Internal(format!("PIN verification failed: {e}")))
}

/// Settings key holding one account's registered device ids as a JSON array.
///
/// The key deliberately does not land in the platform's device-identity
/// deny-lists (`platform/core/src/settings/keys.rs`), so a `.kasirpkg` import
/// or a peer sync could carry or plant a row here. That is survivable only
/// because these ids carry no privilege: the rate limiter's device key is the
/// server host id, and a registry entry merely lets a device keep its own name
/// in the audit row. Nothing is authorised from this list.
fn device_registry_key(user_id: &str) -> String {
    format!("auth.device_ids.{user_id}")
}

/// Device ids this account has registered, oldest first.
///
/// An unreadable or malformed value is treated as "nothing registered": the
/// caller then mints and re-registers, which is the safe direction — a device
/// that lost its registration gets a new id, never someone else's.
fn read_registered_device_ids(conn: &rusqlite::Connection, user_id: &str) -> Vec<String> {
    match Settings::get(conn, &device_registry_key(user_id)) {
        Ok(Some(raw)) => serde_json::from_str::<Vec<String>>(&raw).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "registered device ids are unreadable; issuing a new one");
            Vec::new()
        }),
        Ok(None) => Vec::new(),
        Err(e) => {
            tracing::warn!(error = %e, "registered device ids are unreadable; issuing a new one");
            Vec::new()
        }
    }
}

/// The presented id, but only if this account has already registered it.
///
/// This is the whole of "never attach to another user's device row": the
/// registry is read under the account the attempt resolved to, so an id minted
/// for (or registered by) someone else simply is not found here.
fn accept_registered_device(
    conn: &rusqlite::Connection,
    user_id: &str,
    presented: Option<&str>,
) -> Option<String> {
    let presented = presented?;
    read_registered_device_ids(conn, user_id)
        .iter()
        .any(|registered| registered == presented)
        .then(|| presented.to_owned())
}

/// Mint a device id for this account, remember it, and return it.
///
/// Registration is best-effort: if the write fails the login still succeeds with
/// the id minted here (the client persists it and presents it next time, when it
/// is simply not recognised yet and gets replaced). The id is never logged — it
/// is not a secret, but a log line is not where a device identity belongs.
fn issue_device_id(conn: &rusqlite::Connection, user_id: &str) -> String {
    let minted = uuid::Uuid::now_v7().to_string();
    let mut ids = read_registered_device_ids(conn, user_id);
    ids.push(minted.clone());
    if ids.len() > MAX_REGISTERED_DEVICE_IDS {
        let excess = ids.len() - MAX_REGISTERED_DEVICE_IDS;
        ids.drain(0..excess);
    }
    persist_device_registry(conn, user_id, serde_json::to_string(&ids));
    minted
}

/// Persist the device registry, best-effort: an encode fault or a
/// write fault warns and drops, leaving whatever registry was stored
/// before untouched, so the login that issued the id still succeeds.
/// The encoded result is passed in so the encode-fault arm is
/// reachable in a test — a `Vec<String>` cannot fail to serialize,
/// and the arm must stay pinned against a payload that one day can.
fn persist_device_registry(
    conn: &rusqlite::Connection,
    user_id: &str,
    encoded: Result<String, serde_json::Error>,
) {
    match encoded {
        Ok(value) => {
            if let Err(e) = Settings::set_batch(conn, &[(device_registry_key(user_id), value)]) {
                tracing::warn!(error = %e, "could not persist the issued device id");
            }
        }
        Err(e) => tracing::warn!(error = %e, "could not encode the device registry"),
    }
}

/// Create a new session and return an opaque session token.
///
/// Verbatim port of the `create_session` command body (ADR #4 / ADR #7): the
/// picker ticket — not the caller-supplied `user_id` — authenticates the
/// request, then instance access, then the tenant subscription's workspace-type
/// entitlement (ADR #5), then the mint via [[`insert_session`]].
///
/// # Errors
///
/// Returns [`BridgeError::Invalid`] for every fail-closed denial (empty ids,
/// invalid/expired ticket, unknown org, uncovered org, no instance access,
/// unentitled workspace type) and [`BridgeError::Internal`] for a poisoned
/// session map; DB and subscription errors surface as [`BridgeError::Core`].
pub async fn create_session(
    ctx: &BridgeCtx<'_>,
    args: &CreateSessionArgs,
) -> Result<CreateSessionResult, BridgeError> {
    // H-3: Validate required fields BEFORE any side effects. The
    // terminal claim is required too: a blank one used to stand as
    // the session device identity whenever the shell had resolved
    // none, minting a session bound to no terminal at all.
    if args.store_id.is_empty() || args.instance_id.is_empty() || args.user_id.is_empty() {
        return Err(BridgeError::Invalid(
            "store_id, instance_id, and user_id must not be empty".into(),
        ));
    }
    if args.terminal_id.trim().is_empty() {
        return Err(BridgeError::Invalid("terminal_id must not be empty".into()));
    }

    // H-3: Verify the picker ticket to authenticate the caller's identity.
    // The ticket was minted by staff_login/bootstrap_owner and bound to the
    // authenticated user. We derive user_id from the ticket instead of
    // trusting the caller-supplied value.
    // Fail closed, and this site is the sharpest of the three:
    // `verify_picker_ticket` compares the ticket's expiry against this value, so
    // a 0 here satisfies the check for every ticket ever minted — an expired
    // ticket would verify and a session would be minted from it.
    let now_ts =
        now_or_refuse("system clock is before the UNIX epoch; refusing to verify a picker ticket")?;
    let verified_user_id =
        picker::verify_picker_ticket(&ctx.picker_ticket_secret, &args.picker_ticket, now_ts)
            .ok_or_else(|| {
                tracing::warn!(
                    user_id = %args.user_id,
                    "session creation denied — invalid or expired picker ticket"
                );
                BridgeError::Invalid("Invalid or expired picker ticket".into())
            })?;

    // Ensure the caller-supplied user_id matches the ticket-bound identity.
    if verified_user_id != args.user_id {
        tracing::warn!(
            user_id = %args.user_id,
            ticket_user_id = %verified_user_id,
            "session creation denied — user_id mismatch with picker ticket"
        );
        return Err(BridgeError::Invalid(
            "Invalid or expired picker ticket".into(),
        ));
    }

    // SaaS-3 L194: optional Organization (legal entity) scoping.
    //
    // org_id is a routing hint only — fail-closed validation derives the
    // session real authority from the user assignment. The org must be in the
    // device-local enumerated set and the user assignment must cover it.
    let org_label: Option<String> = match args.org_id.as_ref().filter(|o| !o.is_empty()) {
        Some(org_id) => {
            let db = ctx.lock_global().await;
            let store = Store::new(&db);
            let entity = store
                .get_legal_entity("default", org_id)?
                .ok_or_else(|| BridgeError::Invalid("Unknown organization".into()))?;
            let covered = store.assignment_covers_resource(
                &verified_user_id,
                ScopeType::LegalEntity,
                org_id,
            )?;
            if !covered.unwrap_or(false) {
                tracing::warn!(
                    user_id = %verified_user_id,
                    org_id = %org_id,
                    "session creation denied — assignment does not cover organization"
                );
                return Err(BridgeError::Invalid(
                    "User does not have access to this organization".into(),
                ));
            }
            Some(entity.name)
        }
        None => None,
    };

    // Server-side authorization: verify the user has a valid role assignment
    // for the requested workspace instance (ADR #4 / ADR #7), then DERIVE
    // the session scope the caller does not get to choose:
    //
    // - `type_key` is a property of the instance row. Judging the caller's
    //   claim instead let an unentitled instance (kds on Free) mint by
    //   claiming an entitled type — the ADR #5 gate below must judge the
    //   row, and a claim that disagrees with the row is refused outright
    //   rather than silently corrected, so a confused client fails loudly
    //   instead of opening a workspace it did not ask for.
    // - `terminal_id` is the device identity the SHELL resolved
    //   (`ctx.terminal_id`: the mobile get_device_id cache, the desktop
    //   multi-terminal registration), optionally pinned to a store /
    //   instance by the terminal binding. A claim naming a different
    //   terminal than the shell resolved, or a registered terminal bound
    //   to another store/instance, is refused. An unregistered, unbound
    //   claim stands as the device identity (the desktop hostname path —
    //   no row exists to derive from), and a registered claim resolves
    //   to the terminal ROW id the session then carries.
    let shell_terminal_id = ctx.terminal_id().await;
    let (derived_type_key, derived_terminal_id) = {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        // Live roster row via the core seam: trashing sets deleted_at
        // but leaves is_active = 1, and get_user never selects
        // deleted_at, so instance access alone let a trashed ticket
        // holder mint a session. Folded into the same uniform denial
        // below, so a dead account reads identically to no access.
        let live = store.user_is_live(&verified_user_id)?;
        if !live
            || !store.verify_instance_access(
                &args.role_id,
                &args.user_id,
                &args.instance_id,
                &args.store_id,
            )?
        {
            tracing::warn!(
                user_id = %args.user_id,
                role_id = %args.role_id,
                instance_id = %args.instance_id,
                "authorization denied — user has no access to this instance"
            );
            return Err(BridgeError::Invalid(
                "User does not have access to this workspace instance".into(),
            ));
        }

        let instance_type: Option<String> = db
            .query_row(
                "SELECT type_key FROM workspace_instances
                 WHERE id = ?1 AND location_id = ?2 AND status = 'active'",
                rusqlite::params![args.instance_id, args.store_id],
                |row| row.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(kasirmu_core::CoreError::from)?;
        let Some(derived_type_key) = instance_type else {
            // verify_instance_access already required an active instance
            // in this store on every path that returns true; a missing
            // row here means the two reads disagree, so fail closed with
            // the same uniform denial.
            return Err(BridgeError::Invalid(
                "User does not have access to this workspace instance".into(),
            ));
        };
        if derived_type_key != args.type_key {
            tracing::warn!(
                user_id = %args.user_id,
                instance_id = %args.instance_id,
                claimed_type_key = %args.type_key,
                instance_type_key = %derived_type_key,
                "session creation denied — type_key does not match the instance row"
            );
            return Err(BridgeError::Invalid(
                "Workspace type does not match the workspace instance".into(),
            ));
        }

        let resolved_terminal = store.resolve_terminal_row_id("default", &args.terminal_id)?;
        if let Some(row_id) = resolved_terminal.as_deref() {
            if let Some(bound_store) = store.get_terminal_bound_location(row_id)?
                && bound_store != args.store_id
            {
                tracing::warn!(
                    user_id = %args.user_id,
                    terminal_id = %row_id,
                    bound_store_id = %bound_store,
                    store_id = %args.store_id,
                    "session creation denied — terminal is bound to another store"
                );
                return Err(BridgeError::Invalid(
                    "Terminal is bound to another workspace".into(),
                ));
            }
            if let Some((bound_store, bound_instance, _signature)) =
                store.get_terminal_binding(row_id)?
                && (bound_store != args.store_id || bound_instance != args.instance_id)
            {
                tracing::warn!(
                    user_id = %args.user_id,
                    terminal_id = %row_id,
                    bound_store_id = %bound_store,
                    bound_instance_id = %bound_instance,
                    instance_id = %args.instance_id,
                    "session creation denied — terminal is bound to another instance"
                );
                return Err(BridgeError::Invalid(
                    "Terminal is bound to another workspace".into(),
                ));
            }
        }
        if let Some(shell_terminal) = shell_terminal_id.as_deref() {
            // The claim may spell the shell identity directly (mobile:
            // the device id) or resolve to it (desktop: the hostname
            // resolves to the registered row the shell cached). Anything
            // else names a terminal this device is not.
            let shell_row = store.resolve_terminal_row_id("default", shell_terminal)?;
            let claim_matches_shell = args.terminal_id == shell_terminal
                || resolved_terminal.as_deref() == Some(shell_terminal)
                || (resolved_terminal.is_some() && resolved_terminal == shell_row);
            if !claim_matches_shell {
                tracing::warn!(
                    user_id = %args.user_id,
                    claimed_terminal_id = %args.terminal_id,
                    shell_terminal_id = %shell_terminal,
                    "session creation denied — terminal_id is not this device"
                );
                return Err(BridgeError::Invalid(
                    "Terminal does not match this device".into(),
                ));
            }
        }
        let derived_terminal_id = resolved_terminal.unwrap_or_else(|| args.terminal_id.clone());
        (derived_type_key, derived_terminal_id)
    };

    // Uphold the authorization invariant before the session exists: scoped
    // commands authorize the session user in the STORE DB, and the desktop can
    // create one with no users at all — `locations::create_location_profile`
    // calls `db_manager.create_store_db` (`locations.rs:290`, "file-only, zero
    // rows" by its own comment). Measured 2026-10-08: a session bound to such a
    // store answered `PermissionDenied("user not found")` on its first scoped
    // read, the same defect the tablet carried. The identity is already proven
    // above (picker ticket + instance access), so this copies the row the
    // global DB just authenticated and adds no authority.
    {
        // Open the store db BEFORE taking the global lock: on a cache miss
        // `open_store` creates the file and runs migrations.
        let store_conn = ctx
            .db_manager
            .open_store(&args.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let global = ctx.lock_global().await;
        let store_guard = store_conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock poisoned: {e}")))?;
        let replicated = platform_core::database::identity_sync::ensure_session_user_in_store(
            &global,
            &store_guard,
            &args.user_id,
        )
        .map_err(|e| BridgeError::Internal(format!("replicating session user: {e}")))?;
        refuse_if_user_not_replicated(replicated, &args.user_id, &args.store_id)?;

        // F14a: the same seam, for the starter CATALOG.
        //
        // `provision_device` seeds five sample products into the GLOBAL
        // identity DB, but the restaurant POS reads the STORE DB, and nothing
        // copied `products` between them. Measured on the tablet 2026-10-09:
        // global held 5 rows and the store held 0, so a freshly provisioned
        // restaurant terminal rendered an empty menu it could not fill — with
        // no error and no Retry, because an empty catalog is indistinguishable
        // from a legitimately empty one.
        //
        // The seeding CANNOT live in `provision_device`: at that moment the
        // store DB does not exist and its id is not known, because `open_store`
        // (two lines above) is what creates the file. This is therefore the
        // earliest point the store DB exists, which is also why the user
        // replication above lives here.
        //
        // Non-fatal on purpose: a catalogue seed is a convenience for a fresh
        // terminal, and a failure must not cost the operator their session.
        // `ensure_starter_catalog_in_store` is a no-op unless the store is
        // completely empty, so a store whose catalog was ever used is never
        // refilled.
        match platform_core::database::starter_catalog::ensure_starter_catalog_in_store(
            &global,
            &store_guard,
        ) {
            Ok(0) => {}
            Ok(n) => tracing::info!(
                store_id = %args.store_id,
                rows = n,
                "seeded the starter catalog into a fresh store"
            ),
            Err(e) => tracing::warn!(
                store_id = %args.store_id,
                error = %e,
                "failed to seed the starter catalog; the store will render an empty menu"
            ),
        }
        // ADR-69 / F14a, the tax half: `provision_device` step 5c writes the
        // wizard TAX PRESET (`PPN 11%`, the `ppn11_service5` pair, or the 0%
        // Non-PKP row) into the GLOBAL identity DB, but the POS computes tax from
        // the STORE DB (`compute_sale_tax_for_location` -> `get_default_tax_rate`).
        // Measured 2026-12-10: a fresh LOCAL install held 1 global rate and 0
        // store rates, so every completed sale was stamped `tax_total = 0` while
        // the wizard had promised PPN 11% -- the merchant collects tax they owe
        // the state and the receipt says zero.
        //
        // LOCAL mode only. A linked terminal receives the licence snapshot, which
        // upserts the authoritative `tax_rates` by id and never deletes; seeding
        // the preset beside those rows would leave two `is_default = 1` rows, and
        // `get_default_tax_rate` has no ORDER BY, so a sale would pick arbitrarily.
        //
        // Non-fatal on purpose, exactly like the catalog above: a tax seed is not
        // worth the operator session. A no-op unless the store has NO tax rate at
        // all, so a configured store is never reseeded.
        match platform_core::database::starter_tax_rates::ensure_starter_tax_rates_in_store(
            &global,
            &store_guard,
            &derived_terminal_id,
        ) {
            Ok(0) => {}
            Ok(n) => tracing::info!(
                store_id = %args.store_id,
                rows = n,
                "seeded the provisioned tax preset into a fresh store"
            ),
            Err(e) => tracing::warn!(
                store_id = %args.store_id,
                error = %e,
                "failed to seed the provisioned tax preset; the store will sell untaxed"
            ),
        }
        // ADR-69 / F14a, the currency half (CUR-12): the setup wizard writes
        // the merchant DEFAULT CURRENCY into the GLOBAL identity DB, but every
        // store-scoped reader reads the STORE DB -- the General settings card,
        // the receipt digit grouping, the AR/AP aging labels and the POS
        // fallback. A store DB starts with no settings rows, so a fresh install
        // lost the answer: General showed a hardcoded IDR and an IDR merchant's
        // printed receipts lost the dot grouping the preview still drew.
        //
        // EVERY mode, unlike the tax seed above: the licence snapshot carries
        // products, tax rates and users but no settings, so a linked store has
        // exactly the same gap.
        //
        // Non-fatal on purpose, exactly like the two seeds above: a currency
        // copy is not worth the operator session, and a no-op unless the store
        // has no currency at all, so a configured store is never overwritten.
        match platform_core::database::starter_currency::ensure_default_currency_in_store(
            &global,
            &store_guard,
        ) {
            Ok(false) => {}
            Ok(true) => tracing::info!(
                store_id = %args.store_id,
                "seeded the provisioned currency into a fresh store"
            ),
            Err(e) => tracing::warn!(
                store_id = %args.store_id,
                error = %e,
                "failed to seed the provisioned currency; the store will show the hardcoded IDR"
            ),
        }
        // ADR-69 / F14a, the location half (LOC-01): `provision_device` writes
        // the merchant LOCATION (name, currency, timezone) into the GLOBAL
        // identity DB, but every store-scoped reader reads the STORE DB --
        // `Store::tz_modifier` for every report day bucket,
        // `get_primary_location_scoped` for the UI timezone and the Regional
        // card, `list_locations_scoped` for the location list. The store DB is
        // baselined with `Default Store` / `USD` / `UTC` (the column defaults),
        // so a Jakarta install bucketed its business day seven hours off and
        // showed a store name the merchant never typed.
        //
        // EVERY mode, unlike the tax seed above: the licence snapshot carries
        // products, tax rates and users but no locations, so a linked store has
        // exactly the same baseline row and the same wrong business day.
        //
        // Non-fatal on purpose, exactly like the seeds above: a location copy is
        // not worth the operator session, and a no-op whenever the store row is
        // no longer the untouched baseline, so a configured store is never
        // overwritten.
        match platform_core::database::starter_location::ensure_primary_location_in_store(
            &global,
            &store_guard,
            &derived_terminal_id,
        ) {
            Ok(false) => {}
            Ok(true) => tracing::info!(
                store_id = %args.store_id,
                "seeded the provisioned location into a fresh store"
            ),
            Err(e) => tracing::warn!(
                store_id = %args.store_id,
                error = %e,
                "failed to seed the provisioned location; the store will report in UTC"
            ),
        }
    }

    // ADR #5: the tenant subscription gates which workspace types a session
    // may open. Role access (above) and tier entitlement are orthogonal —
    // an owner whose subscription no longer covers the type (e.g. kds after
    // a downgrade) must fail closed here, not after the session exists.
    // The signature is verified before the row's tier/allowed-types are
    // honored, matching create_staff_scoped and every other subscription-
    // trusting command: a tampered row (forged tier, invalid RSA signature)
    // must fail closed, not silently widen session access.
    let (mut sub, workspace_allowed) = {
        let db = ctx.lock_global().await;
        TenantSubscription::validate_clock_rollback(&db)?;
        let sub = TenantSubscription::load(&db, "default")?.unwrap_or_else(|| {
            tracing::warn!("no subscription found for tenant 'default', defaulting to Free tier");
            TenantSubscription::bootstrap_free()
        });
        sub.verify_signature()?;
        // Ledger-time verdict, not wall clock: a rolled-back clock
        // must not re-allow a workspace type past the grace deadline
        // the ledger already proved.
        let allowed = sub.allows_workspace_type_for_connection(&db, &derived_type_key);
        (sub, allowed)
    };
    if !workspace_allowed {
        tracing::warn!(
            user_id = %args.user_id,
            type_key = %derived_type_key,
            "session creation denied — workspace type not entitled by tenant subscription"
        );
        return Err(BridgeError::Invalid(format!(
            "Workspace type '{}' is not entitled by the tenant subscription",
            derived_type_key
        )));
    }

    // ADR #58 §2.3 / §2.5: Pre-expiry re-authentication obligation for paid tenants.
    //
    // A paid tenant must re-authenticate within the last 3 days before expiry.
    // Outside that window it operates locally on its stored signature; Free tenants
    // and perpetual/lifetime licenses owe no check.
    // Inside the window (effective now <= expires_at && effective now >= expires_at - 3 days,
    // where effective now is the later of the wall clock and the ledger floor),
    // an online status check is triggered. Per §2.4, transport failures fail open into
    // grace, so an outage does not brick the till; but a successful check refreshes
    // the lease or returns an authoritative revocation/downgrade verdict.
    // The status check is passed as an unpolled future: it runs only
    // if the window is actually entered, so a Free tenant, a perpetual
    // licence and an outside-window paid tenant never touch the
    // network path at all.
    refresh_subscription_in_pre_expiry_window(
        ctx,
        &mut sub,
        crate::license::check_license_status(ctx),
    )
    .await;

    // ADR #58 §2.5: a REVOKED tenant gets no new session, therefore no app.
    //
    // This is the tenant-level arm, distinct from §2.4a.2's per-DEVICE check
    // above: revoking one tablet must not end a multi-terminal business, and
    // revoking the TENANT must end every one of them.
    //
    // Only this arm locks. §2.3's pre-expiry window deliberately does NOT
    // refuse on a failed check — it continues into §2.2 grace, because
    // refusing there would let our own outage lock every till approaching
    // renewal (§2.4). The window's job is to make the check happen, so a
    // `revoked` verdict reaches the device at all; the verdict is what locks.
    if sub.lifecycle_state() == kasirmu_core::subscription::SubscriptionLifecycleState::Revoked {
        tracing::warn!(
            user_id = %args.user_id,
            terminal_id = %derived_terminal_id,
            "session creation denied — this tenant has been revoked by an administrator"
        );
        return Err(BridgeError::Invalid(
            "This account has been revoked. Contact your administrator.".into(),
        ));
    }

    // ADR #58 §2.4a.2: refuse a session on a device a tenant admin revoked.
    //
    // The verdict is the *cached* server answer (written by
    // `license::check_license_status`), so this is a local read and cannot
    // block on the network — §2.7 forbids a network call that could brick a
    // register. The terminal identity was derived and validated above,
    // so no new plumbing is needed.
    //
    // Fail-open by construction: an absent or unparseable value reads as
    // "not revoked", because a missing cache must never lock a till (§2.4).
    {
        let conn = ctx.lock_global().await;
        let revoked = Settings::get(&conn, keys::DEVICE_REVOKED)?
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if revoked {
            tracing::warn!(
                user_id = %args.user_id,
                terminal_id = %derived_terminal_id,
                "session creation denied — this device has been revoked by an administrator"
            );
            return Err(BridgeError::Invalid(
                "This device has been revoked. Contact your administrator.".into(),
            ));
        }
    }

    let token = insert_session(
        ctx,
        &args.user_id,
        &args.role_id,
        &derived_terminal_id,
        &args.store_id,
        &args.instance_id,
        &derived_type_key,
        now_ts,
    )?;

    tracing::info!(
        user_id = %args.user_id,
        store_id = %args.store_id,
        instance_id = %args.instance_id,
        ttl_seconds = %ctx.session_ttl_seconds,
        "session created"
    );

    Ok(CreateSessionResult {
        session_token: token,
        context: SessionContextDto {
            // args is borrowed (the shim owns it), so the DTO clones the six
            // ids rather than moving them out.
            user_id: args.user_id.clone(),
            role_id: args.role_id.clone(),
            store_id: args.store_id.clone(),
            instance_id: args.instance_id.clone(),
            type_key: derived_type_key,
            terminal_id: derived_terminal_id,
            org_label,
        },
    })
}

/// Refuse session creation when the authenticated user could not be
/// replicated into the store DB because the global row is gone.
/// Split out of [`create_session`] because the arm is unreachable in a
/// single thread through the door — `verify_instance_access` already
/// required the live user row moments earlier — so `false` here means
/// the row was deleted between the two reads, and that race must fail
/// closed with the uniform denial rather than mint a session whose
/// identity no store DB can resolve.
fn refuse_if_user_not_replicated(
    replicated: bool,
    user_id: &str,
    store_id: &str,
) -> Result<(), BridgeError> {
    if replicated {
        return Ok(());
    }
    tracing::error!(
        user_id = %user_id,
        store_id = %store_id,
        "session creation denied — authenticated user vanished from the global DB"
    );
    Err(BridgeError::Invalid(
        "Authenticated user no longer exists".into(),
    ))
}

/// ADR #58 §2.3: refresh `sub` from the licence server when a paid
/// tenant is inside its 3-day pre-expiry window.
///
/// Split out of [`create_session`] with the status check injected as
/// a future, because the arms that matter most are unreachable
/// through the door: `validate_clock_rollback` runs first there and
/// refuses on the same unreadable ledger this window must skip, and
/// a successful online check needs a licence server. The future is
/// polled ONLY inside the window — constructing it at the call site
/// runs nothing — so the no-check cases (Free, perpetual, outside
/// the window, unreadable ledger) are observable as "the check
/// never ran", not merely "the session minted anyway".
///
/// A successful check reloads the row and adopts it only when its
/// signature verifies: the refresh may carry a revocation or
/// downgrade verdict, and the checks that refuse on it sit in the
/// caller, after this returns.
async fn refresh_subscription_in_pre_expiry_window<T, F>(
    ctx: &BridgeCtx<'_>,
    sub: &mut TenantSubscription,
    check: F,
) where
    F: std::future::Future<Output = Result<T, BridgeError>>,
{
    if sub.tier != kasirmu_core::subscription::SubscriptionTier::Free
        && let Some(ref expires_at_str) = sub.expires_at
        && let Ok(expiry_dt) = chrono::DateTime::parse_from_rfc3339(expires_at_str)
    {
        let expiry = expiry_dt.with_timezone(&chrono::Utc);
        // A failed ledger read means the ANTI-ROLLBACK time source is unavailable,
        // which is not the same as "now" — so this does NOT substitute the wall
        // clock. Doing so was the exact bypass MSL-32 closed one layer down:
        // `compute_max_ledger_timestamp` propagates its read errors precisely so a
        // failure is not answered with `Utc::now()` (see its MSL-32 note at
        // `crates/kasirmu-core/src/subscription.rs:599-606`, "the guard would then compare the OS clock
        // against itself and pass"), and every core caller fails CLOSED on that
        // error — `is_within_grace_period_for_connection` -> `false`,
        // `effective_tier_for_connection` -> `Free` (`crates/kasirmu-core/src/subscription.rs:1027`;
        // grace at `:731`).
        // The `.unwrap_or_else(|_| Utc::now())` here undid that at the outermost
        // caller, where a tenant with a rolled-back OS clock would never enter the
        // window and the re-auth verdict would never reach the device.
        //
        // Skipping the window is the conservative direction and removes no lock:
        // §2.3 only makes the status REFRESH happen. The two checks that actually
        // refuse a session are outside it — §2.4a.2's device-revocation read of the
        // cached verdict, and §2.5's tenant revocation — and both still run.
        // The ledger is a floor, not a freeze — the same rule core's
        // grace verdicts use (`effective_now` in subscription.rs):
        // effective now is the LATER of the wall clock and the
        // ledger maximum. The ledger alone froze an idle till at its
        // last sale, so a tenant whose wall clock had honestly
        // entered the window never ran the check and a revocation
        // verdict never reached it; the wall clock alone would
        // reopen the rollback bypass. An unreadable ledger still
        // skips (above), never substitutes the wall clock alone.
        let effective_now = {
            let db = ctx.lock_global().await;
            match TenantSubscription::compute_max_ledger_timestamp(&db) {
                Ok(ts) => match chrono::DateTime::parse_from_rfc3339(&ts) {
                    Ok(dt) => Some(dt.with_timezone(&chrono::Utc).max(chrono::Utc::now())),
                    Err(e) => {
                        tracing::warn!(
                            tenant_id = %sub.tenant_id,
                            error = %e,
                            "ledger timestamp is unparseable; skipping the pre-expiry re-auth window"
                        );
                        None
                    }
                },
                Err(e) => {
                    tracing::warn!(
                        tenant_id = %sub.tenant_id,
                        error = %e,
                        "ledger clock unreadable; skipping the pre-expiry re-auth window"
                    );
                    None
                }
            }
        };
        // Inclusive at expiry: the window runs through the expiry instant.
        let in_window = effective_now.is_some_and(|now| {
            window_verdict(now, expiry - chrono::Duration::days(3), expiry, Inclusive).is_inside()
        });
        if in_window {
            tracing::info!(
                tenant_id = %sub.tenant_id,
                "tenant is within 3-day pre-expiry window — executing re-auth status check (ADR #58 §2.3)"
            );
            // Best-effort check: if online, updates cache/CRL and sweeps sessions on revocation.
            // If network fails, fails open into grace per §2.4.
            if check.await.is_ok() {
                let db = ctx.lock_global().await;
                if let Ok(Some(fresh_sub)) = TenantSubscription::load(&db, &sub.tenant_id)
                    && fresh_sub.verify_signature().is_ok()
                {
                    *sub = fresh_sub;
                }
            }
        }
    }
}

/// Record one session-door PIN attempt in the shared per-account
/// limiter bucket (keyed by username, the bucket `staff_login` uses),
/// refusing once it is armed. Every door that compares a session
/// user's PIN must record through here BEFORE the comparison:
/// `verify_pin` and `switch_organization` are both PIN-guessing
/// doors, and a door that skips the bucket (or keys its own) hands
/// a live token an extra, independent guess allowance.
fn record_session_pin_attempt(store: &Store<'_>, username: &str) -> Result<(), BridgeError> {
    if let Err(retry_after) = store.record_login_attempt_scoped(
        username,
        None,
        kasirmu_core::db::staff::LoginLimits {
            max_attempts: 5,
            window_secs: 60,
            device_max_attempts: 10,
            global_max_attempts: 60,
            max_backoff_secs: 3600,
        },
    )? {
        tracing::warn!(username = %username, retry_after, "session PIN rate limit exceeded");
        return Err(BridgeError::Invalid(format!(
            "Too many attempts. Try again in {retry_after}s."
        )));
    }
    Ok(())
}

/// Verify the current session user's PIN through the same persistent
/// per-account limiter as `staff_login` (5/60s, global 60/60s): recorded
/// before the comparison, cleared by a correct PIN, `Ok(false)` on a bad
/// one. The account is re-read live (not trashed, still active) because
/// `resolve_session`'s revalidation is windowed — a dead account's token
/// must not verify or clear the limiter. Dead = missing, as in
/// `switch_organization`. Errors: `InvalidSession` (unknown/expired
/// token), `Invalid` (lockout, missing/dead account), `Internal` (argon2),
/// `Core` (DB).
pub async fn verify_pin(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    pin: &str,
) -> Result<bool, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    // Wave 5: key the limiter by username (the staff_login bucket); keying
    // by user_id gave this door a second, independent PIN-guess allowance.
    // Dead = missing, through the core liveness seam, checked before
    // the credential row is read so a dead account's hash is never
    // loaded and the limiter is never recorded against it.
    if !Store::new(&db).user_is_live(&session.user_id)? {
        return Err(BridgeError::Invalid("user not found".into()));
    }
    let (username, hash): (String, String) = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT username, pin_hash FROM users WHERE id = ?1",
        rusqlite::params![session.user_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ))?
    .ok_or_else(|| BridgeError::Invalid("user not found".into()))?;

    record_session_pin_attempt(&Store::new(&db), &username)?;

    let valid = pin_verification(kasirmu_core::auth::verify_pin(pin, &hash))?;
    if valid {
        Store::new(&db).clear_login_attempts(&username)?;
    }
    Ok(valid)
}

/// Is `user_id` still on the live roster (not trashed, still active)?
///
/// The direct row read the sync session doors need: `resolve_session`'s
/// revalidation is windowed and skips a token's first resolve, so minting
/// or extending on the token alone launders a dead account's session.
/// `try_lock` only; a busy/failing DB fails OPEN (backstop posture).
fn account_is_live(ctx: &BridgeCtx<'_>, user_id: &str) -> bool {
    let Ok(db) = ctx.db.try_lock() else {
        return true;
    };
    let live = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1 AND deleted_at IS NULL AND is_active = 1)",
            rusqlite::params![user_id],
            |row| crate::ctx::exact_bool_row("account_is_live", row, 0),
        )
        .unwrap_or(true);
    if !live {
        tracing::warn!(user_id = %user_id, "account is no longer on the live roster");
    }
    live
}

/// Mint a fresh picker ticket for a caller who already holds a valid session token.
///
/// Verbatim port of the `refresh_picker_ticket` command body. Used when the UI
/// returns to the workspace picker (e.g. Back button from KDS) and needs to
/// re-call `create_session` without going through `staff_login` again. The
/// picker ticket has a short TTL (5 minutes) so if the user was browsing the
/// workspace picker for longer than that, the original ticket from login has
/// expired.
///
/// Security: re-minting is safe because it requires a valid, non-expired
/// session token — proving the caller has already authenticated. The new
/// ticket is bound to the session's `user_id`, so identity is preserved.
///
/// It is SYNC, and that is the whole reason it needs its own account check
/// rather than trusting the token. `resolve_session` would verify the account
/// is still live, but it also takes the identity-DB lock, which a sync fn
/// cannot `await`; the port therefore dropped the check and kept only the
/// in-memory lookup. A session minted before a manager DEACTIVATED the account
/// stays in the map until its TTL (up to 24h) or the 30s revalidation window
/// happens to be crossed by some OTHER command — so this call laundered a dead
/// account's token into a fresh 5-minute picker ticket, and the ticket is a
/// bearer credential for the pre-session workspace picker. The ticket itself
/// carries no account state, so nothing downstream can re-check it.
///
/// The grant is a *downgrade* of an existing session, not an authentication,
/// so a busy identity DB must not become a new failure mode: failing open
/// (see [`account_is_live`]) is not a hole, as the ticket only reaches the
/// picker and `create_session` re-derives live authority on the next step.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token, and
/// the same error for an account that is no longer on the live roster
/// (trashed or deactivated) — identical to `resolve_session`, so a dead
/// account cannot tell the two apart.
pub fn refresh_picker_ticket(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<RefreshPickerTicketResult, BridgeError> {
    // Verify the existing session token — this proves the caller is already
    // authenticated (STAFF-01 / ADR #4).
    let session = ctx.resolve_session(session_token)?;

    // resolve_session's account check is skipped on the first resolve of a
    // token (it only starts the window) and is a 30s-cached backstop after
    // that, so confirm liveness against the row itself.
    if !account_is_live(ctx, &session.user_id) {
        return Err(BridgeError::InvalidSession);
    }

    let now_ts = now_or_refuse("cannot read the system clock; refusing to mint a picker ticket")?;

    let picker_ticket = picker::sign_picker_ticket(
        &ctx.picker_ticket_secret,
        &session.user_id,
        now_ts + picker::PICKER_TICKET_TTL_SECS,
    );

    tracing::debug!(
        user_id = %session.user_id,
        "picker ticket refreshed via session token"
    );

    Ok(RefreshPickerTicketResult { picker_ticket })
}

// ── Remaining session / pre-auth command bodies (B4b) ───────────────
pub mod session;
pub use session::{
    CheckUsernameArgs, CheckUsernameResult, HasUsersResult, IMPERSONATION_SESSION_TTL_SECONDS,
    OrganizationSummary, SessionKeepaliveResult, check_username, destroy_session, has_users,
    impersonate_user_scoped, invalidate_all_sessions, list_organizations, session_keepalive,
    switch_organization,
};

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "security_scoped_integration_tests.rs"]
mod security_integration_tests;
