/*
last audited 25-07-26 by RSA-Agent (mobile-tauri slice A: auth verified)
crate: kasirmu-mobile | status: SAFE | lint: CLEAN
findings: auth surface mirrors desktop-tauri: STAFF-06 uniform pre-auth, STAFF-07 layered persistent rate limiting via record_login_attempt_scoped, picker-ticket identity binding; NO verify_pin command here (DC-3 does not exist on tablet). Coverage note: risk-ranked sampling
next: none | perf: N/A
*/
//! Staff authentication commands — login, logout, session verification.
//!
//! These commands are the IPC surface for `ui/src/features/auth/`. Every
//! body except `create_session` is a thin shim over
//! `kasirmu_bridge::auth` (the one shared implementation, same as the
//! desktop shell); the per-client `debug_upgrade` audit policy rides
//! `BridgeCtx` (tablet injects `false`). `create_session` stays
//! tablet-native pending the ADR-58 ruling (slice 6): it carries the
//! store-DB identity/catalog/tax/currency/location replication the
//! bridge twin does not.

use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{State, command};

#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::auth::LoginSession;
#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::db::audit_security::SecurityEvent;
#[allow(unused_imports)] // sibling *_tests.rs depends on it
use kasirmu_core::permissions;
use kasirmu_core::session::SessionContext;
use kasirmu_core::subscription::TenantSubscription;
use kasirmu_security::mask::mask_token;

#[allow(unused_imports)] // sibling *_tests.rs depends on it
use crate::commands::authz::require_permission_for_session;
use crate::commands::picker_ticket;
use crate::error::AppError;
use crate::state::AppState;

/// The current Unix time in seconds, or `None` when the clock cannot be read.
///
/// A pre-epoch system clock must not silently become the timestamp `0` on this
/// surface, because `0` is not neutral in either direction it is used here:
///
/// * `verify_picker_ticket` tests `expiry_ts < now_ts`, so `now_ts = 0` satisfies
///   it for EVERY ticket ever minted — an expired picker ticket then verifies and
///   `create_session` mints a session from it. The HMAC is still required, so this
///   is not forgery, but staleness stops mattering entirely.
/// * the session/impersonation/keepalive mints compute `now_ts + ttl`, so `0` dates
///   every session to 1970 and it is born expired.
/// * the STAFF-06 timing mask computes `50 + nanos % 151`, so `0` yields a CONSTANT
///   50 ms delay and defeats the randomisation it exists to provide.
///
/// Callers refuse rather than substitute a default. Same rule as the bridge's
/// `now_unix_secs` (`kasirmu-bridge/src/auth.rs`) and `now_ts`
/// (`kasirmu-bridge/src/auth/session.rs`), which this shell's copies predate —
/// the bodies were duplicated per ADR-49 and the fix landed on one side only.
fn now_unix_secs() -> Option<i64> {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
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
#[command]
pub async fn create_session(
    args: CreateSessionArgs,
    state: State<'_, AppState>,
) -> Result<CreateSessionResult, AppError> {
    // Validate required fields BEFORE any side effects.
    if args.store_id.is_empty() || args.instance_id.is_empty() || args.user_id.is_empty() {
        return Err(AppError::Invalid(
            "store_id, instance_id, and user_id must not be empty".into(),
        ));
    }

    // H-3: Verify the picker ticket to authenticate the caller's identity —
    // the same gate the desktop/bridge twin has always run. The ticket was
    // minted by staff_login/bootstrap_owner and bound to the authenticated
    // user; we derive user_id from the ticket instead of trusting the
    // caller-supplied value. The tablet DTO silently dropped this field
    // until Phase 3.3 T5, so this shell minted sessions with no ticket
    // verification — restored field-for-field against the bridge gate.
    let Some(now_ts) = now_unix_secs() else {
        return Err(AppError::Internal(
            "cannot read the system clock; refusing to verify a picker ticket".into(),
        ));
    };
    let verified_user_id = picker_ticket::verify_picker_ticket(
        &state.picker_ticket_secret,
        &args.picker_ticket,
        now_ts,
    )
    .ok_or_else(|| {
        tracing::warn!(
            user_id = %args.user_id,
            "session creation denied — invalid or expired picker ticket"
        );
        AppError::Invalid("Invalid or expired picker ticket".into())
    })?;

    // Ensure the caller-supplied user_id matches the ticket-bound identity.
    if verified_user_id != args.user_id {
        tracing::warn!(
            user_id = %args.user_id,
            ticket_user_id = %verified_user_id,
            "session creation denied — user_id mismatch with picker ticket"
        );
        return Err(AppError::Invalid("Invalid or expired picker ticket".into()));
    }

    // SaaS-3 L194 & Server-side authorization (O-M31):
    // Validate organization scoping (if specified) and verify workspace instance
    // access under a single database lock.
    let org_label: Option<String> = {
        let db = state.db.lock().await;
        let store = kasirmu_core::db::Store::new(&db);

        let label = match args.org_id.as_ref().filter(|o| !o.is_empty()) {
            Some(org_id) => {
                let entity = store
                    .get_legal_entity("default", org_id)?
                    .ok_or_else(|| AppError::Invalid("Unknown organization".into()))?;
                let covered = store.assignment_covers_resource(
                    &args.user_id,
                    ScopeType::LegalEntity,
                    org_id,
                )?;
                if !covered.unwrap_or(false) {
                    tracing::warn!(
                        user_id = %args.user_id,
                        org_id = %org_id,
                        "session creation denied — assignment does not cover organization"
                    );
                    return Err(AppError::Invalid(
                        "User does not have access to this organization".into(),
                    ));
                }
                Some(entity.name)
            }
            None => None,
        };

        if !store.verify_instance_access(
            &args.role_id,
            &args.user_id,
            &args.instance_id,
            &args.store_id,
        )? {
            tracing::warn!(
                user_id = %args.user_id,
                role_id = %args.role_id,
                instance_id = %args.instance_id,
                "authorization denied — user has no access to this instance"
            );
            return Err(AppError::Invalid(
                "User does not have access to this workspace instance".into(),
            ));
        }

        label
    };

    // Uphold the authorization invariant before the session exists: every
    // scoped command authorizes the session user in the STORE DB, and a store
    // DB created by provisioning has an empty users table — the tablet
    // rejected `list_currencies_scoped` with `PermissionDenied("user not
    // found")` on exactly this gap (walk-diag 2026-10-07). The identity is
    // already proven above (picker ticket + instance access), so the
    // replication carries no new authority: it only copies the row the
    // global DB just authenticated.
    {
        // Open the store db BEFORE taking the global lock: on a cache miss
        // `open_store` creates the file and runs migrations, and every other
        // command goes through the global db lock — holding it across that
        // work would stall the shell. No await follows the store lock, so
        // the std guard never spans a suspension point.
        let store_conn = state
            .db_manager
            .open_store(&args.store_id)
            .map_err(|e| AppError::Internal(format!("opening store db: {e}")))?;
        let global = state.db.lock().await;
        let store_guard = store_conn
            .lock()
            .map_err(|e| AppError::Internal(format!("store db lock poisoned: {e}")))?;
        let replicated = platform_core::database::identity_sync::ensure_session_user_in_store(
            &global,
            &store_guard,
            &args.user_id,
        )
        .map_err(|e| AppError::Internal(format!("replicating session user: {e}")))?;
        if !replicated {
            tracing::error!(
                user_id = %args.user_id,
                store_id = %args.store_id,
                "session creation denied — authenticated user vanished from the global DB"
            );
            return Err(AppError::Invalid(
                "Authenticated user no longer exists".into(),
            ));
        }

        // F14a: the same seam, for the starter CATALOG.
        //
        // `provision_device` seeds five sample products into the GLOBAL
        // identity DB, but the restaurant POS reads the STORE DB, and nothing
        // copied `products` between them. Measured on this tablet 2026-10-09:
        // global held 5 rows and the store held 0, so a freshly provisioned
        // restaurant terminal rendered an empty menu it could not fill — with
        // no error and no Retry, because an empty catalog is indistinguishable
        // from a legitimately empty one.
        //
        // The seeding CANNOT live in `provision_device`: at that moment the
        // store DB does not exist and its id is not known, because the
        // `open_store` above is what creates the file. This is the earliest
        // point the store DB exists, which is also why the user replication
        // above lives here.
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
            &args.terminal_id,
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
            &args.terminal_id,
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
    let sub = {
        let db = state.db.lock().await;
        TenantSubscription::validate_clock_rollback(&db)?;
        let sub = TenantSubscription::load(&db, "default")?.unwrap_or_else(|| {
            tracing::warn!("no subscription found for tenant 'default', defaulting to Free tier");
            TenantSubscription::bootstrap_free()
        });
        sub.verify_signature()?;
        sub
    };
    if !sub.allows_workspace_type(&args.type_key) {
        tracing::warn!(
            user_id = %args.user_id,
            type_key = %args.type_key,
            "session creation denied — workspace type not entitled by tenant subscription"
        );
        return Err(AppError::Invalid(format!(
            "Workspace type '{}' is not entitled by the tenant subscription",
            args.type_key
        )));
    }

    let token = uuid::Uuid::now_v7().to_string();

    // Snapshot the current time once for both expiry and creation timestamp.
    let Some(now_ts) = now_unix_secs() else {
        return Err(AppError::Internal(
            "cannot read the system clock; refusing to mint a session".into(),
        ));
    };

    // Compute session expiry from the cached TTL setting.
    let expires_at = if state.session_ttl_seconds > 0 {
        Some(now_ts + state.session_ttl_seconds)
    } else {
        None
    };

    {
        let mut session_store = state
            .session_store
            .write()
            .map_err(|e| AppError::Internal(format!("session store lock poisoned: {e}")))?;

        // Lazy prune: sweep expired sessions when the store is near capacity.
        if session_store.len() >= 200 {
            let before = session_store.len();
            session_store.retain(|_, ctx| !ctx.is_expired());
            let pruned = before - session_store.len();
            if pruned > 0 {
                tracing::info!("lazy prune removed {pruned} expired session(s)");
            }
        }

        if session_store.contains_key(&token) {
            tracing::warn!(token = %mask_token(&token), "session token collision detected — overwriting");
        }

        // Deterministic LRU eviction: find the oldest session by created_at.
        const MAX_SESSIONS: usize = 256;
        if session_store.len() >= MAX_SESSIONS {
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

        let context = SessionContext::new(
            args.user_id.clone(),
            args.role_id.clone(),
            args.terminal_id.clone(),
            args.store_id.clone(),
            args.instance_id.clone(),
            args.type_key.clone(),
            expires_at,
            now_ts,
        );
        session_store.insert(token.clone(), context.clone());
    }

    // Invalidate the location cache — a new session means either a fresh
    // login or a workspace switch, so cached location bindings from the
    // previous session should not carry over.
    kasirmu_core::location_resolver::invalidate_location_cache();

    tracing::info!(
        user_id = %args.user_id,
        store_id = %args.store_id,
        ttl_seconds = %state.session_ttl_seconds,
        "session created"
    );

    Ok(CreateSessionResult {
        session_token: token,
        context: SessionContextDto {
            user_id: args.user_id,
            role_id: args.role_id,
            store_id: args.store_id,
            instance_id: args.instance_id,
            type_key: args.type_key,
            terminal_id: args.terminal_id,
            org_label,
        },
    })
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
