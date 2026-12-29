//! Staff command bodies (Wave B / B5) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/staff.rs`.
//!
//! Key functions: the session-scoped staff reads/writes ([`list_staff_scoped`](crate::staff::list_staff_scoped),
//! [`get_staff_profile_scoped`](crate::staff::get_staff_profile_scoped), [`create_staff_scoped`](crate::staff::create_staff_scoped),
//! [`update_staff_scoped`](crate::staff::update_staff_scoped)), the role-authoring surface ([`list_roles_scoped`](crate::staff::list_roles_scoped),
//! [`list_permission_keys_scoped`](crate::staff::list_permission_keys_scoped), [`create_role_scoped`](crate::staff::create_role_scoped),
//! [`update_role_scoped`](crate::staff::update_role_scoped), [`delete_role_scoped`](crate::staff::delete_role_scoped), [`list_role_holders_scoped`](crate::staff::list_role_holders_scoped))
//! and the ungated first-run [`bootstrap_owner`](crate::staff::bootstrap_owner) over its pure
//! [`run_bootstrap_owner`](crate::staff::run_bootstrap_owner) `&Connection` body. The three legacy unscoped
//! commands are denial tombstones and stay in the shell — they carry no
//! business logic to move.
//!
//! Users, roles and assignments are GLOBAL identity records (ADR #4 / #7), so
//! every gate and every write here runs on [`BridgeCtx::lock_global`](crate::ctx::BridgeCtx::lock_global). Gate
//! order, transaction boundaries, security-event placement and error paths are
//! verbatim ports: a shim builds the context, calls one function here, and maps
//! [`BridgeError`](crate::error::BridgeError) back to `AppError` so the wire shape never moves. The one
//! The staff policy and DTO-mapping bodies (grant ceiling, role-assignment
//! policy, staff reach, permission gate, DTO mappers) live in
//! `modules_staff::policy` (bridge ceiling bank, 2026-12-28) and are
//! re-exported / delegated to below, so shell imports and wire shapes are
//! unchanged. The one exception is `grants_json`: roles.permissions is stored as a JSON array and
//! `serde_json` is not an `kasirmu-bridge` dependency, so the shell still encodes it
//! and passes the string in (the encoder cannot fail for a `Vec<String>`).

use kasirmu_core::auth::hash_pin;
use kasirmu_core::availability::UsageCounts;
use kasirmu_core::db::Store;
#[cfg(test)]
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::db::assignments::{Assignment, AssignmentSpec, ScopeMode};
use kasirmu_core::db::audit_security::{
    SECURITY_ACTION_USER_CREATE, SECURITY_ACTION_USER_UPDATE, SECURITY_REASON_ACCOUNT_CREATED,
    SECURITY_REASON_ASSIGNMENT_CHANGED, SECURITY_REASON_PIN_ROTATED,
    SECURITY_REASON_PROFILE_CHANGED, SecurityEvent,
};
use kasirmu_core::db::profile::SensitiveWritePolicy;
use kasirmu_core::entitlements::Entitlements;
use kasirmu_core::permissions;
use kasirmu_core::subscription::TenantSubscription;
use kasirmu_core::{AuditEntry, Role};
use kasirmu_security::mask::mask_token;
use rusqlite::{Connection, OptionalExtension};

use foundation::{validate_identity, validate_identity_exact};
use foundation::{validate_min_length, validate_not_empty};

use crate::auth::record_security_event;
use crate::ctx::BridgeCtx;
use crate::error::BridgeError;
use crate::picker::{PICKER_TICKET_TTL_SECS, sign_picker_ticket};

// ── Staff member DTOs ───────────────────────────────────────────────
// The `pub use` both re-exports to consumers (`crate::staff::<Dto>`, and the
// shells' `kasirmu_bridge::staff::...`) and brings the names into this module's
// scope for the command bodies below, so no second `use` is needed.
pub mod dto;
pub use dto::{
    AssignmentArgs, AssignmentDto, BootstrapOwnerArgs, BootstrapOwnerResult, CreateRoleArgs,
    CreateStaffArgs, CreateStaffScopedArgs, PermissionKeyDto, ProfileArgs, ProfileViewDto, RoleDto,
    RoleHolderDto, RoleHoldersDto, StaffMemberDto, UpdateRoleArgs, UpdateStaffArgs,
    UpdateStaffScopedArgs,
};

// ── Shared helpers ──────────────────────────────────────────────────

/// Hash a staff PIN for storage, mapping a hasher fault to the
/// one `Internal` shape every staff door returns. Create, update
/// (rotation) and bootstrap each carried their own copy of this
/// mapping; one body means the three doors cannot drift apart on
/// what a hashing failure looks like on the wire.
fn hash_staff_pin(pin: &str) -> Result<String, BridgeError> {
    hash_staff_pin_with(pin, hash_pin)
}

/// [`hash_staff_pin`] with the hasher supplied, so the fault arm
/// is reachable from a test: the production hasher only fails on
/// an argon2 internal fault no fixture can schedule.
fn hash_staff_pin_with<E: std::fmt::Display>(
    pin: &str,
    hash: impl Fn(&str) -> Result<String, E>,
) -> Result<String, BridgeError> {
    hash(pin).map_err(|e| BridgeError::Internal(format!("hashing PIN: {e}")))
}

// ── Staff policy (delegated) ────────────────────────────────────────
//
// The DTO mappers, grant ceiling, role-assignment policy, staff
// reach and permission gate live in `modules_staff::policy` (bridge
// ceiling bank, 2026-12-28); these re-exports and wrappers keep the
// bridge paths the shells, `staff::trash`, `workspaces` and the
// sibling tests call, and map `StaffPolicyError` arm-for-arm onto
// the exact `BridgeError` variants the bodies produced before the
// move (see `crate::error`).

/// Pure DTO mappers and refusal constants, re-exported from
/// `modules_staff::policy` so shell imports are unchanged.
pub use modules_staff::policy::{
    ROLE_GRANT_REFUSAL, STAFF_SCOPE_REFUSAL, assignment_dto, assignment_dto_unreadable,
    to_staff_dto, to_staff_dto_with_role_name,
};

pub(crate) use modules_staff::policy::assignment_changed;
use modules_staff::policy::requested_role_grants;

/// Verify a permission for one user against a [`Store`] already bound
/// to the global identity DB. Delegates to
/// [`modules_staff::policy::require_permission_for_user`].
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] when the gate denies;
/// [`BridgeError::Core`] on store errors.
fn require_permission_for_user(
    store: &Store<'_>,
    user_id: &str,
    required: &str,
) -> Result<(), BridgeError> {
    Ok(modules_staff::policy::require_permission_for_user(
        store, user_id, required,
    )?)
}

/// Parse the wire `scope_mode` string, rejecting anything else.
/// Delegates to [`modules_staff::policy::parse_scope_mode`].
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an unrecognised scope mode.
pub fn parse_scope_mode(s: &str) -> Result<ScopeMode, BridgeError> {
    Ok(modules_staff::policy::parse_scope_mode(s)?)
}

/// Map the wire args to a kasirmu-core assignment spec. Delegates to
/// [`modules_staff::policy::assignment_spec`].
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an unrecognised scope mode/type or a
/// mismatched resource-scope pair.
pub fn assignment_spec(args: &AssignmentArgs) -> Result<AssignmentSpec, BridgeError> {
    Ok(modules_staff::policy::assignment_spec(args)?)
}

/// Build the authoring DTO from a domain role. Delegates to
/// [`modules_staff::policy::role_dto`].
///
/// # Errors
///
/// [`BridgeError::Core`] on store errors.
pub fn role_dto(store: &Store<'_>, role: Role) -> Result<RoleDto, BridgeError> {
    Ok(modules_staff::policy::role_dto(store, role)?)
}

/// Whether every grant of `role_id` is already held by `caller_role`.
/// Delegates to [`modules_staff::policy::role_grants_subset_of_caller`].
/// Test-only in the bridge: production callers are inside the policy
/// module itself, and the sibling tests pin this bridge-shaped arm.
///
/// # Errors
///
/// [`BridgeError::Core`] on store errors.
#[cfg(test)]
fn role_grants_subset_of_caller(
    store: &Store<'_>,
    caller_role: Option<&Role>,
    role_id: &str,
) -> Result<bool, BridgeError> {
    Ok(modules_staff::policy::role_grants_subset_of_caller(
        store,
        caller_role,
        role_id,
    )?)
}

/// Enforce the role-authoring grant ceiling (M5). Delegates to
/// [`modules_staff::policy::enforce_role_authoring_grants`].
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] carrying [`ROLE_GRANT_REFUSAL`]
/// and the first missing key; [`BridgeError::Core`] on store errors.
pub fn enforce_role_authoring_grants(
    store: &Store<'_>,
    caller_user_id: &str,
    requested: &[String],
) -> Result<(), BridgeError> {
    Ok(modules_staff::policy::enforce_role_authoring_grants(
        store,
        caller_user_id,
        requested,
    )?)
}

/// Enforce role-assignment policy (STAFF-02). Delegates to
/// [`modules_staff::policy::enforce_role_assignment_policy`].
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] for a policy refusal;
/// [`BridgeError::Core`] on store errors.
pub fn enforce_role_assignment_policy(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    target_role_id: &str,
    target_is_active: bool,
) -> Result<(), BridgeError> {
    Ok(modules_staff::policy::enforce_role_assignment_policy(
        store,
        caller_user_id,
        target_user_id,
        target_role_id,
        target_is_active,
    )?)
}

/// The caller's staff reach. Delegates to
/// [`modules_staff::policy::caller_staff_reach`].
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] carrying [`STAFF_SCOPE_REFUSAL`]
/// for a caller with no readable assignment; [`BridgeError::Core`]
/// on store errors.
pub(crate) fn caller_staff_reach(
    store: &Store<'_>,
    caller_user_id: &str,
) -> Result<Option<Assignment>, BridgeError> {
    Ok(modules_staff::policy::caller_staff_reach(
        store,
        caller_user_id,
    )?)
}

/// Whether `target_user_id` is inside `reach`. Delegates to
/// [`modules_staff::policy::staff_within_reach`].
///
/// # Errors
///
/// [`BridgeError::Core`] on store errors.
pub(crate) fn staff_within_reach(
    store: &Store<'_>,
    reach: &Option<Assignment>,
    target_user_id: &str,
) -> Result<bool, BridgeError> {
    Ok(modules_staff::policy::staff_within_reach(
        store,
        reach,
        target_user_id,
    )?)
}

/// Enforce staff-change reach (H3). Delegates to
/// [`modules_staff::policy::enforce_staff_scope_policy`].
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] carrying [`STAFF_SCOPE_REFUSAL`]
/// for every reach refusal; [`BridgeError::Core`] on store errors.
pub fn enforce_staff_scope_policy(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    requested: Option<&AssignmentSpec>,
) -> Result<(), BridgeError> {
    Ok(modules_staff::policy::enforce_staff_scope_policy(
        store,
        caller_user_id,
        target_user_id,
        requested,
    )?)
}

/// Sweep every session belonging to `user_id` except `keep_token` (STAFF-03),
/// logging `reason` so a PIN rotation and an account deletion share one path.
///
/// Verbatim port of `AppState::invalidate_user_sessions_except`, including the
/// poisoned-lock warn-and-return-0 behaviour and the masked log line: the
/// bridge holds the SAME `Arc` session map as the shell (see [`crate::auth`]),
/// so this is the same eviction, not a second copy of the state.
fn invalidate_user_sessions_except(
    ctx: &BridgeCtx<'_>,
    user_id: &str,
    keep_token: &str,
    reason: &str,
) {
    let mut store = match ctx.sessions.write() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("session store lock poisoned during invalidation: {e}");
            return;
        }
    };
    let before = store.len();
    store.retain(|token, ctx| {
        ctx.user_id != user_id || (!keep_token.is_empty() && token == keep_token)
    });
    let removed = before - store.len();
    if removed > 0 {
        tracing::info!(
            user_id = %user_id,
            removed = %removed,
            keep_token = %mask_token(keep_token),
            reason = %reason,
            "sessions invalidated"
        );
    }
}

// ── Session-scoped staff commands (ADR #7 · audit-open-findings STAFF-01) ──

/// List staff members. Caller identity is resolved from the session token.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:read`;
/// [`BridgeError::Core`] on store errors.
pub async fn list_staff_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<StaffMemberDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_READ)?;
    // Read reach mirrors write reach (owner ruling 2026-12-26): a scoped
    // caller sees only accounts their assignment covers.
    let reach = caller_staff_reach(&store, &session.user_id)?;
    let users = store.list_users()?;
    let roles = store.list_roles()?;
    let role_map: std::collections::HashMap<&str, &str> = roles
        .iter()
        .map(|r| (r.id.as_str(), r.name.as_str()))
        .collect();
    // O-H05: load all profiles, assignments, and badge codes in three batched queries
    // instead of 3N queries in a per-user loop while holding the global lock.
    let mut profiles = store.list_user_profiles_map()?;
    let (mut assignments, unreadable) = store.list_assignments_map_with_corrupt()?;
    let mut staff_codes = store.list_staff_codes_map()?;

    let mut dtos = Vec::with_capacity(users.len());
    for u in &users {
        if !staff_within_reach(&store, &reach, &u.id)? {
            continue;
        }
        let profile = profiles.remove(&u.id);
        let assignment = assignments.remove(&u.id);
        let role_name = role_map
            .get(u.role_id.as_str())
            .copied()
            .unwrap_or_default()
            .to_string();
        let mut dto =
            to_staff_dto_with_role_name(u, role_name, profile.as_ref(), assignment.as_ref());
        // ASSIGNMENT-CORRUPT-RENDERS-AS-GLOBAL-01: the map drops unreadable rows, and
        // `assignment_dto(None)` renders a missing row as global all/all — the widest
        // scope there is. For a row the gates DENY that is the opposite of the truth, so
        // say so on the wire instead of showing a promotion.
        if unreadable.contains(&u.id) {
            dto.assignment = assignment_dto_unreadable();
        }
        dto.staff_code = staff_codes.remove(&u.id);
        dtos.push(dto);
    }
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(dtos)
}

/// Load a staff member full profile as the session user sees it (ADR #35
/// D6). Sensitive fields are withheld or masked unless the caller holds
/// `staff:read_identity` / `staff:read_payroll`, and every sensitive read is
/// audited — see [`Store`].
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:read`;
/// [`BridgeError::Invalid`] when the target user does not exist;
/// [`BridgeError::Core`] on store errors.
pub async fn get_staff_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    user_id: &str,
) -> Result<ProfileViewDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_READ)?;
    // Out-of-reach reads answer exactly like a missing account: no oracle.
    let reach = caller_staff_reach(&store, &session.user_id)?;
    if !staff_within_reach(&store, &reach, user_id)? {
        return Err(BridgeError::Invalid(format!("no such user: {user_id}")));
    }
    let view = store
        .get_user_profile_viewed_by(&session.user_id, user_id)?
        .ok_or_else(|| BridgeError::Invalid(format!("no such user: {user_id}")))?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let mut dto: ProfileViewDto = view.into();
    dto.user_id = user_id.to_string();
    Ok(dto)
}

/// List roles. Caller identity is resolved from the session token.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:read`;
/// [`BridgeError::Core`] on store errors.
pub async fn list_roles_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<RoleDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_READ)?;
    let roles = store.list_roles()?;
    let (refs_map, holders_map) = store.all_role_counts_map()?;
    let empty_refs = Vec::new();
    let dtos = roles
        .into_iter()
        .map(|r| {
            let permissions = r.permission_keys();
            let is_builtin = kasirmu_core::db::roles::is_builtin_role_id(&r.id);
            let refs = refs_map.get(&r.id).unwrap_or(&empty_refs);
            let reference_count = refs.iter().map(|(_, count)| count).sum();
            let grant_count = refs
                .iter()
                .filter(|(table, _)| matches!(*table, "role_workspace_types" | "role_workspaces"))
                .map(|(_, count)| count)
                .sum();
            let holder_count = holders_map.get(&r.id).copied().unwrap_or(0);
            RoleDto {
                id: r.id,
                name: r.name,
                description: r.description,
                permissions,
                deleted_at: None,
                is_builtin,
                reference_count,
                grant_count,
                holder_count,
            }
        })
        .collect();
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(dtos)
}

/// List the registered permission keys.
///
/// Without this the authoring UI would have to hardcode the vocabulary, which
/// is what ADR #35 forbids: the registry is the single source of truth, and a
/// picker fed from a copy of it drifts from the keys the gate actually
/// honors. Gated on 'staff:read' rather than 'staff:manage_roles' — knowing
/// which keys exist is not the power to grant them.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:read`.
pub async fn list_permission_keys_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<PermissionKeyDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_READ)
        .await?;
    Ok(kasirmu_core::permission_registry::REGISTRY
        .iter()
        .map(|entry| PermissionKeyDto {
            key: entry.key.to_string(),
            family: entry.family.to_string(),
            sensitive: entry.sensitive,
            description: entry.description.to_string(),
        })
        .collect())
}

/// Audit action recorded when an authored role is created (M5).
pub const ROLE_AUDIT_CREATE: &str = "role.create";

/// Audit action recorded when an authored role is rewritten (M5).
pub const ROLE_AUDIT_UPDATE: &str = "role.update";

/// The `details` payload for a role-authoring audit row: the role's name, the
/// permission delta this write applied, and the resulting grant set.
fn role_authoring_details(role: &Role, previous: &[String], requested: &[String]) -> String {
    let added: Vec<&String> = requested
        .iter()
        .filter(|key| !previous.contains(*key))
        .collect();
    let removed: Vec<&String> = previous
        .iter()
        .filter(|key| !requested.contains(*key))
        .collect();
    serde_json::json!({
        "role": role.name,
        "added": added,
        "removed": removed,
        "permissions": role.permission_keys(),
    })
    .to_string()
}

/// Record one successful role-authoring write on the existing audit trail.
///
/// The actor lands in `user_id`, the role in `target_id` (`target_type` =
/// "role"), and the delta in `details` — role writes had no audit row AT ALL
/// before M5, so a role that appeared or changed could not be traced to who
/// wrote it. This rides [`Store::log_audit`], the same append-only path every
/// other admin write uses; it introduces no new event class or subsystem, and
/// deliberately leaves the security-event action allow-list untouched.
///
/// A failed audit INSERT is logged and swallowed, matching
/// [`crate::auth::record_security_event`]: the role write has already committed
/// its own transaction, so returning an error here would tell the caller the
/// opposite of what happened to the role.
fn record_role_authoring_audit(
    store: &Store<'_>,
    actor_user_id: &str,
    action: &str,
    role: &Role,
    previous: &[String],
    requested: &[String],
) {
    let entry = AuditEntry::new(
        actor_user_id.to_string(),
        action,
        Some("role"),
        Some(role.id.clone()),
        Some(role_authoring_details(role, previous, requested)),
        "success",
    );
    if let Err(e) = store.log_audit(&entry) {
        tracing::warn!(
            error = %e,
            action,
            role_id = %role.id,
            "role authoring audit write failed — the role change stands"
        );
    }
}

/// Create a custom role: a named key-set row in the same vocabulary
/// enforcement already speaks (ADR #47 ruling 4).
///
/// The id is generated here and never accepted from the wire. A row whose id
/// the preset seeder owns is rewritten by the next seed_default_roles_scoped,
/// so letting a caller choose ids would put them one typo away from authoring
/// something they cannot keep; a generated `role-<uuidv7>` is outside
/// ROLE_PRESETS by construction.
///
/// `grants_json` is the caller-encoded JSON array of permission keys (see the
/// module header: the encoder stays in the shell because `serde_json` is not
/// an `kasirmu-bridge` dependency).
///
/// M5: the requested key set must be a SUBSET of the caller's own effective
/// grants ([`enforce_role_authoring_grants`]); the builtin Owner is exempt.
/// `staff:manage_roles` alone no longer lets a branch manager mint a role
/// carrying a permission the manager does not hold. A successful write emits a
/// `role.create` audit row naming the actor, the role and the delta.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:manage_roles`, or when the
/// requested grant set is not a subset of the caller's own
/// ([`ROLE_GRANT_REFUSAL`]);
/// [`BridgeError::Invalid`] for an empty name; [`BridgeError::Core`] on store
/// errors.
pub async fn create_role_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &CreateRoleArgs,
    grants_json: &str,
) -> Result<RoleDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_MANAGE_ROLES)
        .await?;
    validate_not_empty("name", &args.name).map_err(|e| BridgeError::Invalid(e.to_string()))?;
    let requested = requested_role_grants(grants_json);
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    // M5: `staff:manage_roles` says the caller may author A role; it never said
    // the caller may author one that outranks the caller. Refused before the
    // insert, so a refusal writes no row at all.
    enforce_role_authoring_grants(&store, &session.user_id, &requested)?;
    let role = store.create_role(
        &format!("role-{}", uuid::Uuid::now_v7()),
        &args.name,
        &args.description,
        grants_json,
    )?;
    record_role_authoring_audit(
        &store,
        &session.user_id,
        ROLE_AUDIT_CREATE,
        &role,
        &[],
        &requested,
    );
    role_dto(&store, role)
}

/// Re-name, re-describe, or re-grant an authored role.
///
/// Editing re-points every holder, so the grant set is validated against the
/// registry core-side and preset ids are refused there too — the rule lives in
/// one place, so this command cannot become the way around it.
///
/// M5: the comparison is against the REQUESTED final set
/// ([`enforce_role_authoring_grants`]), so dropping permissions is always
/// allowed — including a key the caller does not hold — while adding one the
/// caller lacks refuses the whole write. The builtin Owner is exempt. A
/// successful write emits a `role.update` audit row naming the actor, the role
/// and the permission delta (added / removed).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:manage_roles`, or when the
/// requested grant set adds a key the caller does not hold
/// ([`ROLE_GRANT_REFUSAL`]);
/// [`BridgeError::Core`] on store errors.
pub async fn update_role_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &UpdateRoleArgs,
    grants_json: &str,
) -> Result<RoleDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_MANAGE_ROLES)
        .await?;
    let requested = requested_role_grants(grants_json);
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    // M5: judged against the final set, so a removal always passes and an
    // addition the caller does not hold refuses before the UPDATE runs — no
    // row is touched, and no audit row is written for a refusal.
    enforce_role_authoring_grants(&store, &session.user_id, &requested)?;
    let previous = store
        .get_role(&args.id)?
        .map_or_else(Vec::new, |role| role.permission_keys());
    let role = store.update_role(&args.id, &args.name, &args.description, grants_json)?;
    record_role_authoring_audit(
        &store,
        &session.user_id,
        ROLE_AUDIT_UPDATE,
        &role,
        &previous,
        &requested,
    );
    role_dto(&store, role)
}

/// Delete an authored role.
///
/// Refused for preset ids and for any role still referenced. The second guard
/// matters more here than a usual FK: authorize_with fails closed on an
/// unresolvable role, so dropping one out from under a holder would be a
/// silent loss of access rather than an error.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:manage_roles`, or when
/// the role carries grants the caller lacks ([`ROLE_GRANT_REFUSAL`]);
/// [`BridgeError::Core`] on store errors.
pub async fn delete_role_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_MANAGE_ROLES)
        .await?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    // Deleting is destructive authoring: the same ceiling as create/update/
    // restore — a caller may not trash a role carrying grants they lack
    // (Owner exempt inside the check). Unreadable grants cannot be proven
    // a subset and refuse, mirroring restore. A missing role falls through
    // to soft_delete_role's error unchanged.
    if let Some(role) = store.get_role(id)? {
        let grants: Vec<String> = serde_json::from_str(&role.permissions).map_err(|_| {
            BridgeError::PermissionDenied("role grants cannot be read; delete refused".into())
        })?;
        enforce_role_authoring_grants(&store, &session.user_id, &grants)?;
    }
    store.soft_delete_role(id)?;
    Ok(())
}

/// List the accounts that hold one role, within the caller's staff reach.
///
/// No store filter, deliberately: `users`, `assignments` and `roles` are
/// tenant-global identity records (ADR #4 / #7) and a store-scoped database
/// holds none of them, so "who holds this role" has exactly one honest
/// answer for the whole organization. Gated on `staff:read`, the same gate
/// [`list_staff_scoped`] uses, because that command already discloses these
/// accounts and their role — asking for `staff:manage_roles` here would
/// imply this reveals something the staff list does not.
///
/// The predicate lives in core (`Store::role_holders`) and resolves a role
/// the way authorization does — assignment first, `users.role_id` as the
/// fallback. A holder list that disagreed with what a user can actually do
/// would be worse than no list, because this is the surface an admin reads
/// before revoking something.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:read`;
/// [`BridgeError::Core`] on store errors.
pub async fn list_role_holders_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<RoleHoldersDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_READ)?;
    let (holders, total) = store.role_holders(id, kasirmu_core::db::roles::ROLE_HOLDERS_MAX)?;
    // Same read reach as the roster: a scoped caller sees only in-reach
    // holders, and the total counts only those (no out-of-scope count leak).
    // Filtering runs over the capped window core returns.
    let reach = caller_staff_reach(&store, &session.user_id)?;
    let (holders, total) = if reach.is_none() {
        (holders, total)
    } else {
        let mut visible = Vec::new();
        for holder in holders {
            if staff_within_reach(&store, &reach, &holder.user_id)? {
                visible.push(holder);
            }
        }
        let total = visible.len() as i64;
        (visible, total)
    };
    Ok(RoleHoldersDto {
        holders: holders.into_iter().map(RoleHolderDto::from).collect(),
        total,
        cap: kasirmu_core::db::roles::ROLE_HOLDERS_MAX,
    })
}

/// Create a staff member. Caller identity is resolved from the session token.
///
/// STAFF-02: enforces the role-assignment hierarchy (assigning a role
/// above the caller's own grants requires `staff:manage_roles`).
///
/// H3: the caller's own assignment must cover the account being changed and
/// every branch/workspace/resource the requested assignment grants; a caller
/// outside that reach is refused with [`STAFF_SCOPE_REFUSAL`].
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::Invalid`] for a blank/short field;
/// [`BridgeError::PermissionDenied`] without `staff:create` (or
/// `staff:manage_roles` when assigning a role above the caller's grants);
/// [`BridgeError::Internal`] when the tenant subscription row is missing;
/// [`BridgeError::Core`] on store or quota errors.
pub async fn create_staff_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &CreateStaffScopedArgs,
) -> Result<StaffMemberDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let username = args.username.trim().to_lowercase();
    let display_name = args.display_name.trim();

    validate_identity_exact("username", &username)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_not_empty("display_name", display_name)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_min_length("pin", &args.pin, 4).map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_identity("role_id", &args.role_id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let pin_hash = hash_staff_pin(&args.pin)?;

    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    // Parsed once, BEFORE the gates: the reach check needs the requested scope
    // and the create below reuses this value instead of parsing it again.
    let assignment = args.assignment.as_ref().map(assignment_spec).transpose()?;
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_CREATE)?;
    enforce_role_assignment_policy(&store, &session.user_id, None, &args.role_id, true)?;
    // H3: the GRANT-SET policy above answers "may this caller hand out this
    // role"; this answers "may this caller act on this account, and hand out
    // this SCOPE" — the branch/store/resource reach the role policy never sees.
    enforce_staff_scope_policy(&store, &session.user_id, None, assignment.as_ref())?;
    // C1.1: enforce the subscription tier staff-user limit (Free 1 / Plus 5 /
    // Pro 20) before creating — the count runs against the global identity DB
    // that also holds the tenant_subscription row.
    let sub = TenantSubscription::load(&db, "default")?
        .ok_or_else(|| BridgeError::Internal("default tenant subscription not found".into()))?;
    sub.verify_signature()?;
    // MSL-36: ledger-aware (see `Entitlements::from_subscription_for_connection`).
    // This door grants a capability and nothing on its path validates the clock,
    // so the wall-clock reader would over-credit a rolled-back install.
    store.enforce_staff_quota(
        &Entitlements::from_subscription_for_connection(&sub, &db, UsageCounts::default()).tier,
    )?;
    let profile = args.profile.clone().into_profile();
    let user = store.create_user_with_profile(
        &username,
        &pin_hash,
        display_name,
        &args.role_id,
        &profile,
        assignment.as_ref(),
    )?;
    let roles = store.list_roles()?;
    let assignment = store.assignment_for_user(&user.id)?;
    // Creating a staff account is a security event: it is how an attacker
    // with a stolen admin session installs persistence. Actor goes in
    // `user_id`, the new account in `target_id` — the same split
    // `staff.identity.read` already uses. `create_user_with_profile` commits
    // its own transaction, so this row is written just after the account
    // exists rather than inside it; a failure here loses the event but can
    // never strand the account.
    record_security_event(
        &store,
        &SecurityEvent::staff_change(
            &session.user_id,
            &user.id,
            &user.username,
            SECURITY_ACTION_USER_CREATE,
            SECURITY_REASON_ACCOUNT_CREATED,
        ),
        ctx.debug_upgrade,
    );
    let staff_code = store.get_staff_code(&user.id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let mut dto = to_staff_dto(&user, &roles, Some(&profile), assignment.as_ref());
    dto.staff_code = staff_code;
    Ok(dto)
}

/// Update a staff member. Caller identity is resolved from the session token.
///
/// STAFF-02: enforces the role-assignment hierarchy (promotion above
/// the caller's grants and editing an account already above them both
/// require `staff:manage_roles`; no self-promotion; last-owner protection).
/// H3: editing, PIN resetting or re-scoping an account the caller cannot
/// reach is refused with [`STAFF_SCOPE_REFUSAL`], and a requested assignment
/// must be a subset of the caller's own — `branches_all` included.
/// STAFF-03: optionally rotates the PIN when `args.pin` is a non-empty value.
/// STAFF-05: the profile update, PIN rotation, and (optional) assignment
/// scope run as one command inside a single global-DB transaction — any
/// failure rolls the whole update back atomically. The legacy store-scoped
/// `workspace_keys` write path (which needed cross-DB compensation) is
/// retired; assignments ride the same transaction as the profile.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:update`, or on any
/// role-hierarchy refusal (self-promotion, self-deactivation, last Owner);
/// [`BridgeError::Invalid`] for a short new PIN;
/// [`BridgeError::Internal`] on a PIN-hash failure or if the updated user
/// row vanishes; [`BridgeError::Core`] on store errors.
pub async fn update_staff_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &UpdateStaffScopedArgs,
) -> Result<StaffMemberDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    // Classify the username as create/bootstrap/login do: this door
    // classified nothing, so a rename to blank/control stranded the
    // account. The core writer re-checks the stored spelling.
    validate_identity_exact("username", &args.username.trim().to_lowercase())
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    let db = ctx.lock_global().await;
    // Parsed once: the reach gate below judges the requested scope and the
    // transaction reuses this value instead of parsing it a second time.
    let requested = args.assignment.as_ref().map(assignment_spec).transpose()?;

    // Permission + role-hierarchy checks run against the global identity DB.
    // The `Store` borrows the (non-Sync) `Connection`, so it must be scoped in
    // a block and dropped BEFORE any further `.await` — otherwise the command
    // future is not `Send` and Tauri rejects it at compile time.
    {
        let store = Store::new(&db);
        require_permission_for_user(&store, &session.user_id, permissions::STAFF_UPDATE)?;
        enforce_role_assignment_policy(
            &store,
            &session.user_id,
            Some(&args.id),
            &args.role_id,
            args.is_active,
        )?;
        // H3: reach, not just grants — the target's current assignment must be
        // within the caller's own, and a requested scope must be a subset of it
        // (`branches_all` and any wider binding included).
        enforce_staff_scope_policy(&store, &session.user_id, Some(&args.id), requested.as_ref())?;
    }

    // STAFF-05 compensation: snapshot the profile BEFORE the update so we can
    // restore it if the store-scoped workspace write fails afterwards.
    // H3: the role/scope audit event below reports what MOVED, so both the
    // previous role and the previous assignment are captured before the
    // transaction writes over them.
    let (previous_profile, previous_role_id, previous_assignment) = {
        let store = Store::new(&db);
        let user = store.get_user(&args.id)?;
        let profile = store.get_user_profile(&args.id)?;
        let assignment = store.assignment_for_user(&args.id)?;
        let role_id = user.as_ref().map(|u| u.role_id.clone());
        (
            user.map(|u| {
                (
                    u.username,
                    u.display_name,
                    u.role_id,
                    u.is_active,
                    u.pin_hash,
                    profile,
                )
            }),
            role_id,
            assignment,
        )
    };

    // STAFF-03: profile + PIN rotate atomically inside one transaction so a
    // failed PIN hash never leaves the profile half-updated (STAFF-05). The
    // transaction also borrows the non-Sync Connection, so it stays scoped in
    // its own block too.
    let (user, roles, pin_rotated) = {
        let tx = db.unchecked_transaction()?;
        let store = Store::new(&tx);
        // ADR #35 D6 incomplete-profile semantics: assigning a role that
        // grants sensitive permissions requires a complete profile.
        store.require_role_assignable(&args.id, &args.role_id)?;
        // C1.1 / W7-B: the reactivation door of the staff limit. Creating a
        // member is gated in `create_staff_scoped` and vetoed in-tx by
        // `create_user`; switching a member back ON adds exactly the same row
        // to the same count, so it walks the same gate — otherwise
        // deactivate -> create -> reactivate exceeds the cap while every
        // individual step is allowed.
        //
        // Only the INACTIVE -> ACTIVE transition is gated: that is the one that
        // grows the counted set, and a plan at its cap must still let an
        // operator edit an active member or deactivate one. The current state
        // is read HERE, inside the transaction and with the same
        // `deleted_at IS NULL` guard the write below uses, so a trashed or
        // absent id answers NotFound from `update_user_in_tx` rather than
        // being misreported as a quota failure.
        let reactivating = args.is_active
            && tx
                .query_row(
                    "SELECT is_active FROM users WHERE id = ?1 AND deleted_at IS NULL",
                    rusqlite::params![args.id],
                    |row| row.get::<_, i64>(0).map(|v| v == 1),
                )
                .optional()?
                .is_some_and(|active| !active);
        if reactivating {
            // Arms the in-tx veto on the SAME Store that performs the write, so
            // the verdict and the UPDATE commit or roll back together (the
            // pre-tx form alone leaves a WAL-snapshot TOCTOU where two
            // concurrent reactivations both pass).
            let tier = store.resolve_tier_fail_closed()?;
            store.enforce_staff_quota(&tier)?;
        }
        store.update_user_in_tx(
            &args.id,
            &args.username,
            &args.display_name,
            &args.role_id,
            args.is_active,
        )?;
        // ADR #35 D6: the profile columns (validated, encrypted at rest by
        // kasirmu-core) follow the same atomic update. Single-statement write,
        // safe inside this transaction.
        //
        // The write is caller-aware, and both halves of the policy matter:
        //
        // * an editor WITHOUT `staff:read_identity` was shown an empty national
        //   id and tax id because the read withheld them, not because they are
        //   unset. The write must therefore keep the stored ones: requiring
        //   them leaves no way to save except inventing a value for a document
        //   the editor cannot see, and clearing them destroys the real one.
        // * this screen does not manage payroll — the pay field belongs to its
        //   own surface — so an update from here never moves the stored amount.
        //   `keep_pay` is what makes that true; without it, omitting the field
        //   would clear it, and requiring it would force a blank edit.
        if let Some(profile) = &args.profile {
            let policy = SensitiveWritePolicy {
                keep_identity_record: !store
                    .holds_permission(&session.user_id, permissions::STAFF_READ_IDENTITY)?,
                keep_pay: true,
            };
            store.write_user_profile_with(policy, &args.id, &profile.clone().into_profile())?;
        }

        // ADR #35 D5 (spec 0048): the assignment scope rides the same
        // transaction — in-tx writer, no nested BEGIN. `update_user` above
        // already synced the assignment role; this replaces only the scope.
        if let Some(spec) = &requested {
            store.write_assignment_scope(&args.id, &args.role_id, spec)?;
        }

        // Hash server-side; never accept plaintext beyond the command boundary.
        let pin_rotated = if let Some(pin) = args.pin.as_deref().filter(|p| !p.is_empty()) {
            validate_min_length("pin", pin, 4).map_err(|e| BridgeError::Invalid(e.to_string()))?;
            let pin_hash = hash_staff_pin(pin)?;
            store.update_user_pin(&args.id, &pin_hash)?;
            // A successful rotation also clears any accumulated failed-login
            // lockout for this account (atomic with the rotation).
            store.clear_login_attempts(&args.username.trim().to_lowercase())?;
            true
        } else {
            false
        };

        let user = store
            .get_user(&args.id)?
            .ok_or_else(|| BridgeError::Internal(format!("updated user {} vanished", args.id)))?;
        let roles = store.list_roles()?;
        // Recorded INSIDE the transaction, so the audit row commits with the
        // change it describes: a rolled-back edit leaves no phantom event, and
        // a committed one can never be missing its trail.
        record_security_event(
            &store,
            &SecurityEvent::staff_change(
                &session.user_id,
                &args.id,
                &user.username,
                SECURITY_ACTION_USER_UPDATE,
                SECURITY_REASON_PROFILE_CHANGED,
            ),
            ctx.debug_upgrade,
        );
        // H3: a ROLE or SCOPE change is its own fact, recorded only when
        // something really moved — a display-name edit must not add a row,
        // because the pinned counts in `staff_security_events_tests.rs` assert
        // exactly one event for that edit. It reuses the catalogued
        // `user.update` action with its own classifier, the way `pin_rotated`
        // does, so no new action (and no stranded Fluent label) is needed.
        let role_changed = previous_role_id.as_deref() != Some(user.role_id.as_str());
        let scope_changed = requested
            .as_ref()
            .is_some_and(|spec| assignment_changed(previous_assignment.as_ref(), spec));
        if role_changed || scope_changed {
            record_security_event(
                &store,
                &SecurityEvent::staff_change(
                    &session.user_id,
                    &args.id,
                    &user.username,
                    SECURITY_ACTION_USER_UPDATE,
                    SECURITY_REASON_ASSIGNMENT_CHANGED,
                ),
                ctx.debug_upgrade,
            );
        }
        // A PIN rotation is a SECOND, distinct fact — it dropped every other
        // session for the account (STAFF-03). It reuses the catalogued
        // `user.update` action with its own classifier rather than inventing
        // `user.pin_change`, which has no Fluent label and would strand one.
        if pin_rotated {
            record_security_event(
                &store,
                &SecurityEvent::staff_change(
                    &session.user_id,
                    &args.id,
                    &user.username,
                    SECURITY_ACTION_USER_UPDATE,
                    SECURITY_REASON_PIN_ROTATED,
                ),
                ctx.debug_upgrade,
            );
        }
        tx.commit()?;
        (user, roles, pin_rotated)
    };
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    if pin_rotated {
        // STAFF-03: a rotated PIN invalidates every OTHER session issued
        // under the old PIN. The caller own session is preserved — they
        // authenticated moments ago and the UI reloads with the same token.
        invalidate_user_sessions_except(ctx, &args.id, session_token, SECURITY_REASON_PIN_ROTATED);
    }

    let profile = match &args.profile {
        Some(p) => Some(p.clone().into_profile()),
        None => previous_profile.and_then(|(.., p)| p),
    };
    let (assignment, staff_code) = {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        (
            store.assignment_for_user(&args.id)?,
            store.get_staff_code(&args.id)?,
        )
    };
    let mut dto = to_staff_dto(&user, &roles, profile.as_ref(), assignment.as_ref());
    dto.staff_code = staff_code;
    Ok(dto)
}

// ── Bootstrap first owner (no authentication required) ────────────────

/// Business logic for [`bootstrap_owner`] (extracted for testing).
///
/// # Errors
///
/// [`BridgeError::Invalid`] when staff accounts already exist or validation
/// fails (empty username, short PIN); [`BridgeError::Internal`] when the
/// Owner role is missing after seeding or the PIN cannot be hashed;
/// [`BridgeError::Core`] on store errors.
pub fn run_bootstrap_owner(
    conn: &Connection,
    args: &BootstrapOwnerArgs,
) -> Result<BootstrapOwnerResult, BridgeError> {
    let username = args.username.trim().to_lowercase();
    let display_name = args.display_name.trim();

    validate_identity_exact("username", &username)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_not_empty("display_name", display_name)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_min_length("pin", &args.pin, 4).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let pin_hash = hash_staff_pin(&args.pin)?;

    let store = Store::new(conn);

    // Guard: refuse to bootstrap if users already exist.
    let existing = store.list_users()?;
    if !existing.is_empty() {
        return Err(BridgeError::Invalid(
            "cannot bootstrap: staff accounts already exist".into(),
        ));
    }

    // Seed roles first so role-owner exists.
    store.seed_default_roles()?;

    let user = store.create_user(
        &username,
        &pin_hash,
        display_name,
        kasirmu_core::builtin_roles::OWNER,
    )?;
    let role = store
        .get_role(kasirmu_core::builtin_roles::OWNER)?
        .ok_or_else(|| BridgeError::Internal("owner role not found after seeding".into()))?;

    tracing::info!(username = %username, "owner account bootstrapped");

    let permissions = role.permission_keys();

    Ok(BootstrapOwnerResult {
        session: kasirmu_core::auth::LoginSession {
            user_id: user.id,
            display_name: user.display_name,
            role_name: role.name,
            role_id: role.id,
            permissions,
        },
        // The command wrapper attaches the picker ticket after the pure
        // function returns (it needs the per-process secret).
        picker_ticket: String::default(),
    })
}

/// Create the first owner user in a fresh installation.
///
/// This is the only command that does NOT require an existing session,
/// because there are no users yet. It seeds the default roles first,
/// then creates a user with the `role-owner` role.
///
/// # Errors
///
/// [`BridgeError::Invalid`] if any users already exist, preventing accidental
/// re-bootstrapping after staff accounts have been created, or if validation
/// fails (empty username, short PIN, etc.).
pub async fn bootstrap_owner(
    ctx: &BridgeCtx<'_>,
    args: &BootstrapOwnerArgs,
) -> Result<BootstrapOwnerResult, BridgeError> {
    bootstrap_owner_at(ctx, args, crate::auth::now_unix_secs()).await
}

/// [`bootstrap_owner`] with the clock reading supplied, so the
/// no-clock refusal arm is reachable from a test (the same seam
/// shape `auth::unix_secs_from` uses for the reading itself).
async fn bootstrap_owner_at(
    ctx: &BridgeCtx<'_>,
    args: &BootstrapOwnerArgs,
    now: Option<i64>,
) -> Result<BootstrapOwnerResult, BridgeError> {
    // The clock is read BEFORE the owner is created: refusing after
    // the create would strand an owner account with no session, and
    // the retry would then refuse because staff already exist.
    let Some(now_ts) = now else {
        return Err(BridgeError::Internal(
            "cannot read the system clock; refusing to mint a picker ticket".into(),
        ));
    };
    let db = ctx.lock_global().await;
    let mut result = run_bootstrap_owner(&db, args)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Mint the short-lived picker ticket bound to the new owner. It is
    // only valid for the pre-session workspace picker; `create_session`
    // hands out the opaque session token afterwards.
    result.picker_ticket = sign_picker_ticket(
        &ctx.picker_ticket_secret,
        &result.session.user_id,
        now_ts + PICKER_TICKET_TTL_SECS,
    );
    Ok(result)
}

// ── Trash: soft-deleted staff and roles ───────────────────────────────
pub mod trash;
pub use trash::{
    delete_staff_scoped, list_role_trash_scoped, list_staff_trash_scoped, restore_role_scoped,
    restore_staff_scoped,
};

#[cfg(test)]
#[path = "staff_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "staff_security_events_tests.rs"]
mod security_events_tests;

#[cfg(test)]
#[path = "staff_role_holders_tests.rs"]
mod role_holders_tests;

#[cfg(test)]
#[path = "staff_scope_tests.rs"]
mod scope_tests;
