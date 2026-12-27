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
//! exception is `grants_json`: roles.permissions is stored as a JSON array and
//! `serde_json` is not an `kasirmu-bridge` dependency, so the shell still encodes it
//! and passes the string in (the encoder cannot fail for a `Vec<String>`).

use kasirmu_core::auth::hash_pin;
use kasirmu_core::availability::UsageCounts;
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::{Assignment, AssignmentSpec, ScopeMode, ScopeType};
use kasirmu_core::db::audit_security::{
    SECURITY_ACTION_USER_CREATE, SECURITY_ACTION_USER_UPDATE, SECURITY_REASON_ACCOUNT_CREATED,
    SECURITY_REASON_ASSIGNMENT_CHANGED, SECURITY_REASON_PIN_ROTATED,
    SECURITY_REASON_PROFILE_CHANGED, SecurityEvent,
};
use kasirmu_core::db::profile::{SensitiveWritePolicy, UserProfile, mask_last4};
use kasirmu_core::entitlements::Entitlements;
use kasirmu_core::permissions;
use kasirmu_core::subscription::TenantSubscription;
use kasirmu_core::{AuditEntry, CoreError, Role, User};
use kasirmu_security::mask::mask_token;
use rusqlite::{Connection, OptionalExtension};

use foundation::{validate_min_length, validate_not_empty};

use crate::auth::record_security_event;
use crate::ctx::{BridgeCtx, map_gate_error};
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

/// Verify a permission for one user against a [`Store`] already bound to the
/// global identity DB. Port of `authz::require_permission_for_user`.
fn require_permission_for_user(
    store: &Store<'_>,
    user_id: &str,
    required: &str,
) -> Result<(), BridgeError> {
    store
        .require_permission(user_id, required)
        .map_err(map_gate_error)
}

/// Build the wire DTO for one staff member with a pre-resolved role name.
pub fn to_staff_dto_with_role_name(
    user: &User,
    role_name: String,
    profile: Option<&UserProfile>,
    assignment: Option<&Assignment>,
) -> StaffMemberDto {
    StaffMemberDto {
        id: user.id.clone(),
        staff_code: None,
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        avatar: profile.and_then(|p| p.avatar.clone()),
        phone: profile.and_then(|p| p.phone.clone()),
        // The live paths never produce a trashed row; the trash read stamps
        // this after the fact.
        deleted_at: None,
        role_id: user.role_id.clone(),
        role_name,
        is_active: user.is_active,
        national_id_masked: profile
            .and_then(|p| p.national_id.as_deref())
            .map(mask_last4)
            .unwrap_or_else(|| "****".to_string()),
        is_profile_complete: profile.is_some_and(|p| p.is_complete()),
        assignment: assignment_dto(assignment),
        created_at: if user.created_at.is_empty() {
            None
        } else {
            Some(user.created_at.clone())
        },
    }
}

/// Build the wire DTO for one staff member from its role list, profile and
/// assignment. Exposed for the shell re-export and the sibling test modules.
pub fn to_staff_dto(
    user: &User,
    roles: &[Role],
    profile: Option<&UserProfile>,
    assignment: Option<&Assignment>,
) -> StaffMemberDto {
    let role_name = roles
        .iter()
        .find(|r| r.id == user.role_id)
        .map(|r| r.name.clone())
        .unwrap_or_default();
    to_staff_dto_with_role_name(user, role_name, profile, assignment)
}

/// Render an assignment for the wire. Legacy users without an assignment
/// row (pre-0048 databases) resolve as global all/all — the same effective
/// semantics as `users.role_id` alone.
pub fn assignment_dto(assignment: Option<&Assignment>) -> AssignmentDto {
    match assignment {
        Some(a) => AssignmentDto {
            scope_mode: a.scope_mode.as_str().to_string(),
            branches_all: a.branches_all,
            branch_ids: a.branches.clone(),
            workspaces_all: a.workspaces_all,
            workspace_keys: a.workspaces.clone(),
            scope_type: a
                .scope_type
                .map_or("organization", ScopeType::as_str)
                .to_string(),
            scope_id: a.scope_id.clone(),
        },
        None => AssignmentDto {
            scope_mode: ScopeMode::Global.as_str().to_string(),
            branches_all: true,
            branch_ids: vec![],
            workspaces_all: true,
            workspace_keys: vec![],
            scope_type: "organization".to_string(),
            scope_id: None,
        },
    }
}

/// Render an assignment the gates will REFUSE (unreadable scope columns).
///
/// Deliberately not `global`: the wire value is what an admin reads before deciding, and
/// showing the widest scope for a row that grants nothing is how a corrupt row looks like
/// a promotion. Every list is empty and both `*_all` flags are false, so nothing here
/// renders as wider than it is.
pub fn assignment_dto_unreadable() -> AssignmentDto {
    AssignmentDto {
        scope_mode: "unreadable".to_string(),
        branches_all: false,
        branch_ids: vec![],
        workspaces_all: false,
        workspace_keys: vec![],
        scope_type: "unreadable".to_string(),
        scope_id: None,
    }
}

/// Parse the wire `scope_mode` string, rejecting anything else.
pub fn parse_scope_mode(s: &str) -> Result<ScopeMode, BridgeError> {
    ScopeMode::parse(s).ok_or_else(|| BridgeError::Invalid(format!("invalid scope_mode: {s}")))
}

/// Map the wire args to an kasirmu-core assignment spec.
pub fn assignment_spec(args: &AssignmentArgs) -> Result<AssignmentSpec, BridgeError> {
    // ADR #47 resource axis: absent/empty is the org-wide default so
    // pre-ADR-47 callers are unchanged; anything else must parse and carry
    // a valid (type, id) pair — the same rule the SQL pair triggers
    // enforce, checked here for a typed error.
    let scope_type = match args.scope_type.as_deref() {
        None | Some("") => ScopeType::Organization,
        Some(s) => ScopeType::parse(s)
            .ok_or_else(|| BridgeError::Invalid(format!("invalid scope_type: {s}")))?,
    };
    let scope_id = args
        .scope_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    match (scope_type, scope_id.as_deref()) {
        (ScopeType::Organization, None) => {}
        (ScopeType::Organization, Some(_)) => {
            return Err(BridgeError::Invalid(
                "organization scope must not carry a scope_id".into(),
            ));
        }
        (_, None) => {
            return Err(BridgeError::Invalid(format!(
                "{} scope requires a scope_id",
                scope_type.as_str()
            )));
        }
        (_, Some(_)) => {}
    }
    Ok(AssignmentSpec {
        scope_mode: parse_scope_mode(&args.scope_mode)?,
        branches_all: args.branches_all,
        branches: args.branch_ids.clone(),
        workspaces_all: args.workspaces_all,
        workspaces: args.workspace_keys.clone(),
        scope_type,
        scope_id,
    })
}

/// Build the authoring DTO from a domain role, adding the two facts the
/// surface needs in order to decide what it may offer.
pub fn role_dto(store: &Store<'_>, role: Role) -> Result<RoleDto, BridgeError> {
    // Everything borrowed from `role` is read before its fields move into
    // the DTO; `permission_keys` takes &self and `name`/`description` move.
    let permissions = role.permission_keys();
    let is_builtin = kasirmu_core::db::roles::is_builtin_role_id(&role.id);
    let refs = store.role_reference_counts(&role.id)?;
    let reference_count = refs.iter().map(|(_, count)| count).sum();
    // Split rather than summed, because the kinds answer different questions:
    // a workspace-type row blocks deletion while no account holds the role
    // through it. Folding both into one number and printing "Used by N
    // accounts" stated a fact about people never computed from people.
    let grant_count = refs
        .iter()
        .filter(|(table, _)| matches!(*table, "role_workspace_types" | "role_workspaces"))
        .map(|(_, count)| count)
        .sum();
    // Its own query, not `reference_count - grant_count`: an account whose
    // assignment names a different role is a referrer of THIS one without
    // being a holder of it, so no arithmetic over rows recovers the set. That
    // is also why `reference_count` above is kept rather than derived.
    let holder_count = store.role_holder_count(&role.id)?;
    Ok(RoleDto {
        id: role.id,
        name: role.name,
        description: role.description,
        permissions,
        deleted_at: None,
        is_builtin,
        reference_count,
        holder_count,
        grant_count,
    })
}

/// The role authorization resolves for `user`: the assignment row when
/// one exists, `users.role_id` for a legacy row without one — the same
/// resolution `Store::require_permission` uses. An unreadable assignment
/// loads as `None` here; the caller of the policy handles that arm
/// separately (see [`enforce_role_assignment_policy`]).
fn effective_role_id(store: &Store<'_>, user: &User) -> Result<String, BridgeError> {
    Ok(store
        .assignment_for_user(&user.id)?
        .map_or_else(|| user.role_id.clone(), |a| a.role_id))
}

/// Whether every grant of `role_id` is already held by `caller_role`.
///
/// Each target grant is judged through the caller's own RBAC resolver
/// (`Role::has_permission`), so wildcards compose the way authorization
/// composes them: a `*` target grant is a subset only of a `*` caller, a
/// `<domain>:*` target grant only of `*` or the same domain wildcard,
/// and an exact grant of `*`, its domain wildcard, or itself. That is
/// what makes authored roles safe to judge by grant set rather than by
/// id. An unresolvable target role is NOT a subset — its grants cannot
/// be proven to be within the caller's, so the assignment needs
/// `staff:manage_roles` and the downstream write still reports the
/// missing role for a caller who holds it.
fn role_grants_subset_of_caller(
    store: &Store<'_>,
    caller_role: Option<&Role>,
    role_id: &str,
) -> Result<bool, BridgeError> {
    let Some(role) = store.get_role(role_id)? else {
        return Ok(false);
    };
    let grants = role.permission_keys();
    Ok(match caller_role {
        Some(caller) => grants.iter().all(|grant| caller.has_permission(grant)),
        None => grants.is_empty(),
    })
}

/// The refusal for an authored role whose grant set is wider than its author's
/// (M5).
///
/// One message covers every missing key, and it names at most the FIRST one the
/// caller asked for — a key the caller typed, so naming it discloses nothing.
/// It never enumerates the caller's own grants: that list is their authorization
/// surface, not a hint.
pub const ROLE_GRANT_REFUSAL: &str = "a role may only grant permissions its author holds";

/// The requested grant keys, parsed the way [`Role::permission_keys`] parses a
/// stored policy.
///
/// Malformed JSON yields an empty list — a list, never "everything". The write
/// itself re-validates the same string core-side (`validate_permission_grants`)
/// and refuses it, so a broken body cannot slip a grant past the subset check;
/// at worst it reaches that validator with nothing to add.
fn requested_role_grants(grants_json: &str) -> Vec<String> {
    serde_json::from_str(grants_json).unwrap_or_default()
}

/// The caller's effective role, resolved exactly as authorization resolves it:
/// the assignment row first, `users.role_id` as the legacy fallback (see
/// [`effective_role_id`]).
fn effective_caller_role(
    store: &Store<'_>,
    caller_user_id: &str,
) -> Result<Option<Role>, BridgeError> {
    let Some(user) = store.get_user(caller_user_id)? else {
        return Ok(None);
    };
    let role_id = effective_role_id(store, &user)?;
    Ok(store.get_role(&role_id)?)
}

/// Enforce the role-authoring grant ceiling (M5).
///
/// `staff:manage_roles` answers "may this caller author roles at all". It never
/// answered "may this caller author a role that outranks the caller" — so before
/// this check a branch manager holding that one key could mint a role carrying
/// `sales:refund` (or `staff:manage_roles` itself) and hand it to an accomplice:
/// a privilege escalation one write deep. The rule below is the one the
/// assignment gate already applies to the role a USER may be given
/// (`role_grants_subset_of_caller`): write only what you hold.
///
/// The comparison is against the REQUESTED final set, never against what the
/// role currently carries, so removing a key is always allowed — including a key
/// the author does not hold. Adding one the author lacks refuses the whole
/// write: the grant set is stored and replaced wholesale, so there is no partial
/// save to make.
///
/// The builtin Owner is exempt: it is the one org-global role whose seed is `*`,
/// derived from `builtin_roles::OWNER` — the same constant the last-owner guard
/// and `is_org_global_caller` already read, never a new name list. Admin is
/// deliberately NOT exempt: its grant list is finite, and the ceiling is
/// "what the author holds", not "what an org-global caller is". An unresolvable
/// caller holds nothing, so every non-empty request is refused (fail closed).
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] carrying [`ROLE_GRANT_REFUSAL`] and the
/// first missing key; [`BridgeError::Core`] on store errors.
pub fn enforce_role_authoring_grants(
    store: &Store<'_>,
    caller_user_id: &str,
    requested: &[String],
) -> Result<(), BridgeError> {
    let caller = effective_caller_role(store, caller_user_id)?;
    if caller
        .as_ref()
        .is_some_and(|role| role.id == kasirmu_core::builtin_roles::OWNER)
    {
        return Ok(());
    }
    for key in requested {
        if !caller.as_ref().is_some_and(|role| role.has_permission(key)) {
            return Err(BridgeError::PermissionDenied(format!(
                "{ROLE_GRANT_REFUSAL}; missing '{key}'"
            )));
        }
    }
    Ok(())
}

/// Enforce role-assignment policy (STAFF-02).
///
/// - Assigning a role whose grant set is not a subset of the caller's
///   own grants requires `staff:manage_roles`. The Owner role (`*`) is
///   the extreme case — a subset only of another `*` caller — and the
///   Admin preset is the everyday one: a Manager (who holds
///   `staff:create`/`staff:update` but not `staff:manage_roles`) may
///   not create an Admin account with a caller-chosen PIN, nor promote
///   a confederate to Admin, nor assign an authored role carrying keys
///   the Manager lacks.
/// - Editing an account whose CURRENT role already exceeds the
///   caller's grants likewise requires `staff:manage_roles`, even when
///   the target role is unchanged: resetting that account's PIN is
///   taking over every grant it holds.
/// - A caller may not change their own role (no self-promotion).
/// - The last active Owner may not be deactivated, demoted, or edited away.
pub fn enforce_role_assignment_policy(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    target_role_id: &str,
    target_is_active: bool,
) -> Result<(), BridgeError> {
    // The caller's effective role, resolved as authorization resolves
    // it. Both command bodies gate on `staff:create`/`staff:update`
    // before calling here, and that gate refuses an unreadable caller
    // assignment outright, so the `users.role_id` fallback in
    // `effective_role_id` only ever means a legacy row with no
    // assignment. The unreadable check below keeps this function
    // fail-closed even for a future caller that forgets the gate.
    let caller_role = match store.get_user(caller_user_id)? {
        Some(caller) => {
            let role_id = effective_role_id(store, &caller)?;
            store.get_role(&role_id)?
        }
        None => None,
    };
    let caller_role = caller_role.as_ref();

    let mut needs_manage_roles = !role_grants_subset_of_caller(store, caller_role, target_role_id)?;

    if let Some(target_id) = target_user_id
        && let Some(target) = store.get_user(target_id)?
    {
        // Both spellings of the target's current role: the assignment
        // authorization reads, and `users.role_id`. The writes keep
        // them in sync, so a divergence is a corrupt-ish row — and a
        // PIN reset on an account either spelling calls Admin is not
        // a Manager's to make.
        let mut current_role_ids = vec![target.role_id.clone()];
        if let Some(assignment) = store.assignment_for_user(target_id)?
            && assignment.role_id != target.role_id
        {
            current_role_ids.push(assignment.role_id);
        }
        for role_id in &current_role_ids {
            if !role_grants_subset_of_caller(store, caller_role, role_id)? {
                needs_manage_roles = true;
            }
        }
    }

    // An unreadable assignment row for either party cannot be proven
    // to sit within the caller's grants (or to BE the caller's grants),
    // so it takes the same `staff:manage_roles` arm; for the caller
    // that check then denies on the corrupt row itself.
    let (_, unreadable) = store.list_assignments_map_with_corrupt()?;
    if unreadable.iter().any(|id| id == caller_user_id)
        || target_user_id.is_some_and(|id| unreadable.iter().any(|u| u == id))
    {
        needs_manage_roles = true;
    }

    if needs_manage_roles {
        require_permission_for_user(store, caller_user_id, permissions::STAFF_MANAGE_ROLES)?;
    }

    if let Some(target_id) = target_user_id {
        // No self-promotion / self-deactivation: a user cannot change their
        // own role and cannot deactivate their own account (STAFF-10).
        if target_id == caller_user_id {
            let caller = store
                .get_user(caller_user_id)?
                .ok_or_else(|| BridgeError::PermissionDenied("user not found".into()))?;
            if caller.role_id != target_role_id {
                return Err(BridgeError::PermissionDenied(
                    "you cannot change your own role".into(),
                ));
            }
            if !target_is_active {
                return Err(BridgeError::PermissionDenied(
                    "you cannot deactivate your own account".into(),
                ));
            }
        }

        // Last-owner protection: cannot deactivate/demote the last active Owner.
        if let Some(target) = store.get_user(target_id)?
            && target.role_id == kasirmu_core::builtin_roles::OWNER
            && (target_role_id != kasirmu_core::builtin_roles::OWNER || !target_is_active)
        {
            let active_owners = store.count_active_owners()?;
            if active_owners <= 1 {
                return Err(BridgeError::PermissionDenied(
                    "cannot deactivate or demote the last active Owner".into(),
                ));
            }
        }
    }

    Ok(())
}

/// The single refusal for "that account is outside your reach, or the reach
/// you asked for exceeds your own" (H3).
///
/// ONE message covers three situations on purpose — the target is out of scope,
/// the target does not exist, and the requested assignment is wider than the
/// caller's own — so a refused caller cannot use the wording as an oracle for
/// whether an out-of-scope account exists. It is also distinct from the gate's
/// generic permission text, so a log reader can tell "wrong scope" from
/// "missing `staff:update`" without the message naming the target.
pub const STAFF_SCOPE_REFUSAL: &str =
    "staff changes are limited to your own branch, store and permission scope";

/// [`STAFF_SCOPE_REFUSAL`] as the error the staff writes return.
fn staff_scope_refusal() -> BridgeError {
    BridgeError::PermissionDenied(STAFF_SCOPE_REFUSAL.to_string())
}

/// Whether the caller administers staff org-wide: their effective role is the
/// builtin Owner or Admin preset.
///
/// Derived from the presets rather than invented: Owner holds `*`, and Admin's
/// own description is "Global scope — everything except ownership transfer,
/// billing, and irreversible org actions" (its grant list carries
/// `staff:manage_roles`). MANAGER is deliberately NOT here even though
/// `role_bypasses_workspace_assignment` lists it: that helper is documented as
/// "sees every workspace IN ITS STORE" (MSL-21) — a store-level bypass, which
/// is exactly the caller H3 must hold inside its own store and branch list.
fn is_org_global_caller(store: &Store<'_>, user_id: &str) -> Result<bool, BridgeError> {
    let Some(user) = store.get_user(user_id)? else {
        return Ok(false);
    };
    let role_id = effective_role_id(store, &user)?;
    Ok(role_id == kasirmu_core::builtin_roles::OWNER
        || role_id == kasirmu_core::builtin_roles::ADMIN)
}

/// The caller's staff reach: `Some(assignment)` restricts reads and writes
/// alike to accounts that assignment covers, and `None` — meaning
/// "unrestricted" — is reserved for an org-global Owner/Admin.
///
/// A caller with no assignment row is DENIED. It used to be the widest reach
/// the schema could express (spec 0048 ruling 5), which made the accounts the
/// RBAC model knew least about the ones able to rewrite anyone's staff record;
/// `20261227_staff_assignment_backfill.sql` now gives every existing user the
/// org-wide row that reading implied, so an absent row can only mean a user
/// this database does not know, and it fails closed. A corrupt caller row also
/// refuses — never reads as unrestricted.
pub(crate) fn caller_staff_reach(
    store: &Store<'_>,
    caller_user_id: &str,
) -> Result<Option<Assignment>, BridgeError> {
    if is_org_global_caller(store, caller_user_id)? {
        return Ok(None);
    }
    match store.assignment_for_scope_verdict(caller_user_id) {
        Ok(Some(reach)) => Ok(Some(reach)),
        // Deny-by-default (H3 residual, 2026-12-26): no row is not "no limits".
        // The backfill migration gives every migrated user the org-wide row the
        // absent row used to imply, so this arm can only fire for a user the
        // database does not know — and that caller must not administer staff.
        Ok(None) | Err(CoreError::PermissionDenied(_)) => Err(staff_scope_refusal()),
        Err(other) => Err(other.into()),
    }
}

/// Whether `target_user_id` is inside `reach` (see [`caller_staff_reach`]).
/// A target with no readable assignment is covered by nobody restricted —
/// the same verdict the write policy gives it.
pub(crate) fn staff_within_reach(
    store: &Store<'_>,
    reach: &Option<Assignment>,
    target_user_id: &str,
) -> Result<bool, BridgeError> {
    match reach {
        None => Ok(true),
        Some(caller) => Ok(store.assignment_covers_assignment(caller, target_user_id)?),
    }
}

/// Enforce staff-change reach (H3): the caller's own assignment must COVER the
/// target's current assignment, and every assignment the caller asks for must be
/// a SUBSET of the caller's own reach.
///
/// This is the half [`enforce_role_assignment_policy`] cannot answer. That
/// function compares GRANT SETS — which permission keys a role carries — and
/// never the caller's REACH: which branches, workspaces, store and resources the
/// caller is scoped to. Without this check a branch manager holding
/// `staff:update` could rewrite a user in another branch, hand out
/// `branches_all`, or author a scope wider than their own.
///
/// Arms, in order:
/// - **org-global caller** (Owner/Admin, `is_org_global_caller`) → allowed;
///   this is the path every existing legit flow takes.
/// - **caller with no assignment row** → REFUSED (deny-by-default, H3
///   residual closed 2026-12-26). The backfill migration
///   (`20261227_staff_assignment_backfill.sql`) gives every migrated user the
///   org-wide row the absent row used to imply, so an absent row now means a
///   user this database does not know. A corrupt row is refused too, never
///   read as "no assignment".
/// - **`target_user_id` given** → the target's assignment must be covered
///   ([`Store::assignment_covers_assignment`]). A target row that is missing or
///   unreadable is not covered, and a NONEXISTENT target returns the same
///   refusal as an out-of-scope one — existence is never disclosed.
/// - **`requested` given** → [`Assignment::grants`] for the branch/workspace
///   dimensions plus the ADR #47 resource axis through
///   [`Store::assignment_covers_resource`]. A requested `global` mode reads as
///   all/all, so only a caller who already holds it can grant it.
/// - **`requested` absent on a create** (`target_user_id` also absent) → refused
///   for a restricted caller: the row `create_user_in_tx` writes when no spec is
///   supplied is the schema default `global`/all/all, wider than every
///   restricted caller. On an update the absent spec means "leave the scope",
///   and the target's current scope was just proven to be within reach.
///
/// # Errors
///
/// [`BridgeError::PermissionDenied`] carrying [`STAFF_SCOPE_REFUSAL`] for every
/// refusal above, and [`BridgeError::Core`] on store errors.
pub fn enforce_staff_scope_policy(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    requested: Option<&AssignmentSpec>,
) -> Result<(), BridgeError> {
    let Some(caller) = caller_staff_reach(store, caller_user_id)? else {
        return Ok(());
    };
    if let Some(target_id) = target_user_id
        && !store.assignment_covers_assignment(&caller, target_id)?
    {
        return Err(staff_scope_refusal());
    }
    let Some(spec) = requested else {
        return if target_user_id.is_some() {
            Ok(())
        } else {
            Err(staff_scope_refusal())
        };
    };
    if !caller.grants(spec) {
        return Err(staff_scope_refusal());
    }
    let resource_covered = store.assignment_covers_resource(
        caller_user_id,
        spec.scope_type,
        spec.scope_id.as_deref().unwrap_or_default(),
    )?;
    if resource_covered != Some(true) {
        return Err(staff_scope_refusal());
    }
    Ok(())
}

/// Whether `requested`'s scope differs from `current` on any field the write
/// actually persists.
///
/// Compared on the EFFECTIVE dimension flags, with the id lists sorted and only
/// where that dimension is a list, because `write_assignment_scope_on` DELETEs
/// and re-INSERTs the dimension rows: the row order is not part of the grant, so
/// `[a, b]` and `[b, a]` are the same scope and must not manufacture an audit
/// event. Re-saving an unchanged scope therefore adds no row.
fn assignment_changed(current: Option<&Assignment>, requested: &AssignmentSpec) -> bool {
    let Some(current) = current else {
        // No row to compare against: writing one IS a change.
        return true;
    };
    if current.scope_mode != requested.scope_mode
        || current.scope_type != Some(requested.scope_type)
        || current.scope_id != requested.scope_id
    {
        return true;
    }
    let (current_branches_all, current_workspaces_all) = current.dimension_flags();
    let (requested_branches_all, requested_workspaces_all) = match requested.scope_mode {
        ScopeMode::Global => (true, true),
        ScopeMode::Scoped => (requested.branches_all, requested.workspaces_all),
    };
    if current_branches_all != requested_branches_all
        || current_workspaces_all != requested_workspaces_all
    {
        return true;
    }
    let sorted = |ids: &[String]| {
        let mut ids = ids.to_vec();
        ids.sort();
        ids
    };
    let branches_changed =
        !current_branches_all && sorted(&current.branches) != sorted(&requested.branches);
    let workspaces_changed =
        !current_workspaces_all && sorted(&current.workspaces) != sorted(&requested.workspaces);
    branches_changed || workspaces_changed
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

    validate_not_empty("username", &username).map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_not_empty("display_name", display_name)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_min_length("pin", &args.pin, 4).map_err(|e| BridgeError::Invalid(e.to_string()))?;
    validate_not_empty("role_id", &args.role_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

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
                    |row| row.get::<_, bool>(0),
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

    validate_not_empty("username", &username).map_err(|e| BridgeError::Invalid(e.to_string()))?;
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
