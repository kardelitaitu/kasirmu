//! Staff policy and DTO mapping: the authorization rules and wire
//! shapes behind the session-scoped staff doors.
//!
//! Extracted from `kasirmu_bridge::staff` (bridge ceiling bank,
//! 2026-12-28): the staff/assignment/role DTO mappers, the
//! role-authoring grant ceiling (M5), role-assignment policy
//! (STAFF-02), staff-change reach (H3) and the permission gate they
//! share are staff-domain logic, so they live in the staff module.
//! The bridge keeps the session-scoped command bodies (session
//! resolution, lock order, audit/security-event placement), re-exports
//! the pure mappers and refusal constants so shell imports are
//! unchanged, and delegates the fallible bodies through thin wrappers.
//!
//! Error contract: [`StaffPolicyError`] preserves the exact arms the
//! bridge bodies produced — [`StaffPolicyError::PermissionDenied`]
//! for authorization refusals, [`StaffPolicyError::Invalid`] for
//! caller-named input refusals, and [`StaffPolicyError::Core`]
//! wrapping the untouched `kasirmu_core::CoreError` for store faults.
//! The bridge maps it arm-for-arm onto `BridgeError` in its `error`
//! module, so the wire error never moves. One asymmetry is load
//! bearing: the permission gate ([`require_permission_for_user`])
//! turns a core `PermissionDenied` into the policy
//! `PermissionDenied` arm, while every other core error — including
//! a `PermissionDenied` raised by a store read elsewhere — stays in
//! the `Core` arm, exactly as the bridge's `map_gate_error` split it.

use foundation::profile::{UserProfile, mask_last4};
use foundation::staff_dto::{AssignmentArgs, AssignmentDto, RoleDto, StaffMemberDto};
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::{Assignment, AssignmentSpec, ScopeMode, ScopeType};
use kasirmu_core::permissions;
use kasirmu_core::{CoreError, Role, User};

/// Error type for the staff policy bodies in this module.
///
/// Mirrors the `BridgeError` arms the bodies produced before the move
/// (see the module doc): the bridge converts it arm-for-arm, so
/// messages and variants on the wire are unchanged.
#[derive(Debug, thiserror::Error)]
pub enum StaffPolicyError {
    /// Authorization denial (mirrors `BridgeError::PermissionDenied`).
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    /// Invalid request/argument (mirrors `BridgeError::Invalid`).
    #[error("invalid request: {0}")]
    Invalid(String),
    /// A store fault, carried untouched (mirrors `BridgeError::Core`,
    /// whose discriminator and message derive from this error).
    #[error("core error: {0}")]
    Core(#[from] CoreError),
}

/// Verify a permission for one user against a [`Store`] already bound to the
/// global identity DB. Port of `authz::require_permission_for_user`.
pub fn require_permission_for_user(
    store: &Store<'_>,
    user_id: &str,
    required: &str,
) -> Result<(), StaffPolicyError> {
    store
        .require_permission(user_id, required)
        .map_err(|e| match e {
            // Gate semantics (the bridge's old `map_gate_error`): a denial
            // stays a denial, every other core fault stays a core fault.
            CoreError::PermissionDenied(message) => StaffPolicyError::PermissionDenied(message),
            other => StaffPolicyError::Core(other),
        })
}

/// Build the wire DTO for one staff member with a pre-resolved role name.
///
/// `role_id` is the EFFECTIVE role — the assignment row when one
/// exists, `users.role_id` for a legacy row without one — the same
/// resolution authorization and every staff guard use
/// (`effective_role_id`). Rendering the users spelling alone showed
/// a divergent account authorization treats as Owner as Lite (and an
/// assignment-demoted account as still Owner), and an edit saved
/// from that DTO re-wrote the displayed spelling over the effective
/// role. A caller pre-resolving `role_name` must resolve it for this
/// same effective id.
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
        role_id: assignment.map_or_else(|| user.role_id.clone(), |a| a.role_id.clone()),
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
    let effective_role_id = assignment.map_or(user.role_id.as_str(), |a| a.role_id.as_str());
    let role_name = roles
        .iter()
        .find(|r| r.id == effective_role_id)
        .map(|r| r.name.clone())
        .unwrap_or_default();
    to_staff_dto_with_role_name(user, role_name, profile, assignment)
}

/// Render an assignment for the wire. Legacy users without an assignment
/// row (pre-0048 databases) resolve as global all/all — the same effective
/// semantics as `users.role_id` alone.
pub fn assignment_dto(assignment: Option<&Assignment>) -> AssignmentDto {
    match assignment {
        // Render the EFFECTIVE scope (`dimension_flags`), never the
        // raw columns: a `global` row grants every branch/workspace
        // whatever its stored flags and lists say, so rendering the
        // raw list showed a restricted account that holds all/all.
        // A stale list under an explicit `all` is likewise not part
        // of the grant and must not render as held (or round-trip
        // back into a later scoped save).
        Some(a) => {
            let (branches_all, workspaces_all) = a.dimension_flags();
            AssignmentDto {
                scope_mode: a.scope_mode.as_str().to_string(),
                branches_all,
                branch_ids: if branches_all {
                    Vec::new()
                } else {
                    a.branches.clone()
                },
                workspaces_all,
                workspace_keys: if workspaces_all {
                    Vec::new()
                } else {
                    a.workspaces.clone()
                },
                scope_type: a
                    .scope_type
                    .map_or("organization", ScopeType::as_str)
                    .to_string(),
                scope_id: a.scope_id.clone(),
            }
        }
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
pub fn parse_scope_mode(s: &str) -> Result<ScopeMode, StaffPolicyError> {
    ScopeMode::parse(s).ok_or_else(|| StaffPolicyError::Invalid(format!("invalid scope_mode: {s}")))
}

/// Map the wire args to an kasirmu-core assignment spec.
pub fn assignment_spec(args: &AssignmentArgs) -> Result<AssignmentSpec, StaffPolicyError> {
    // ADR #47 resource axis: absent/empty is the org-wide default so
    // pre-ADR-47 callers are unchanged; anything else must parse and carry
    // a valid (type, id) pair — the same rule the SQL pair triggers
    // enforce, checked here for a typed error.
    let scope_type = match args.scope_type.as_deref() {
        None | Some("") => ScopeType::Organization,
        Some(s) => ScopeType::parse(s)
            .ok_or_else(|| StaffPolicyError::Invalid(format!("invalid scope_type: {s}")))?,
    };
    let scope_id = args
        .scope_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    // Trim removes edge whitespace only: a scope_id carrying an
    // edge control (ESC suffix/prefix) or an invisible format
    // character survives it and binds the assignment to a phantom
    // location/entity -- covers_resource compares byte-exactly, so
    // it covers nothing while the DTO renders the id as held, and
    // an invisible-only id renders blank instead of reading absent
    // like a blank one. Refuse the garbled spelling; never strip
    // it into the identity it almost names (the bearing-core rule).
    if scope_id.as_deref().is_some_and(|id| {
        id.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{00ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
                )
        })
    }) {
        return Err(StaffPolicyError::Invalid(
            "scope_id must not contain control or invisible characters".into(),
        ));
    }
    match (scope_type, scope_id.as_deref()) {
        (ScopeType::Organization, None) => {}
        (ScopeType::Organization, Some(_)) => {
            return Err(StaffPolicyError::Invalid(
                "organization scope must not carry a scope_id".into(),
            ));
        }
        (_, None) => {
            return Err(StaffPolicyError::Invalid(format!(
                "{} scope requires a scope_id",
                scope_type.as_str()
            )));
        }
        (_, Some(_)) => {}
    }
    // `global` ignores both dimensions at every gate, so it is
    // all/all here too: carrying list flags/ids verbatim persisted
    // a row that grants everything while rendering as restricted,
    // with stale dimension rows ready to resurrect on a later
    // scoped save. An explicit `all` on a scoped dimension drops
    // its list for the same reason; only a list dimension keeps
    // its (normalized) ids.
    let scope_mode = parse_scope_mode(&args.scope_mode)?;
    let (branches_all, workspaces_all) = match scope_mode {
        ScopeMode::Global => (true, true),
        ScopeMode::Scoped => (args.branches_all, args.workspaces_all),
    };
    Ok(AssignmentSpec {
        scope_mode,
        branches_all,
        branches: if branches_all {
            Vec::new()
        } else {
            normalize_dimension_ids(&args.branch_ids, "branch_ids")?
        },
        workspaces_all,
        workspaces: if workspaces_all {
            Vec::new()
        } else {
            normalize_dimension_ids(&args.workspace_keys, "workspace_keys")?
        },
        scope_type,
        scope_id,
    })
}

/// Dimension ids as the scope gates judge them: trimmed, blank
/// entries absent, duplicates collapsed in first-seen order — the
/// same reading `scope_id` gets above. Verbatim lists stored a
/// padded/blank id as a scope row granting nothing (the DTO still
/// rendered it as held), and a duplicate id aborted the staff write
/// on the dimension tables' composite PK as a Db fault. A garbled
/// spelling — a control character trim cannot remove, or an
/// invisible format character — refuses the whole spec instead of
/// joining that phantom-row class: dropping it silently would
/// narrow the grant the admin asked for without saying so, and
/// stripping it would mint the identity it almost names.
fn normalize_dimension_ids(
    ids: &[String],
    field: &'static str,
) -> Result<Vec<String>, StaffPolicyError> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        if id.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{00ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
                )
        }) {
            return Err(StaffPolicyError::Invalid(format!(
                "{field} must not contain control or invisible characters"
            )));
        }
        if !out.iter().any(|held| held == id) {
            out.push(id.to_string());
        }
    }
    Ok(out)
}

/// Build the authoring DTO from a domain role, adding the two facts the
/// surface needs in order to decide what it may offer.
pub fn role_dto(store: &Store<'_>, role: Role) -> Result<RoleDto, StaffPolicyError> {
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
fn effective_role_id(store: &Store<'_>, user: &User) -> Result<String, StaffPolicyError> {
    Ok(store
        .assignment_for_user(&user.id)?
        .map_or_else(|| user.role_id.clone(), |a| a.role_id))
}

/// Every `users.role_id` spelling carried by rows with `user_id`:
/// the row `get_user` surfaces (trashed included) plus every live
/// row `list_users` carries under the id, deduplicated.
///
/// `get_user` returns the first row a scan happens to surface, so
/// judging that spelling alone let a Lite first row hide an Admin
/// or Owner second row under the same id in a rebuilt/restored
/// users table without the primary key — the repository doors
/// refuse such duplicates as an ambiguous identity and the
/// last-owner count refuses to count them, but the target-side
/// arms read the id as Lite: a cashier could PIN-reset and demote
/// it, and an Admin could demote or branch-scope the owner-spelled
/// recovery id while zero effective Owners remained. Every write
/// lands by id, on all rows at once, so the id is judged by every
/// spelling it carries — the duplicate-role widest-row verdict on
/// the user side.
fn user_role_spellings(store: &Store<'_>, user_id: &str) -> Result<Vec<String>, StaffPolicyError> {
    let mut spellings: Vec<String> = Vec::new();
    if let Some(user) = store.get_user(user_id)? {
        spellings.push(user.role_id);
    }
    for user in store.list_users()? {
        if user.id == user_id && !spellings.iter().any(|held| held == &user.role_id) {
            spellings.push(user.role_id);
        }
    }
    Ok(spellings)
}

/// Whether `user_id` has an assignment row that cannot be read.
///
/// [`Store::assignment_for_user`] collapses a corrupt row to `None`,
/// so [`effective_role_id`] falls back to `users.role_id` for it —
/// resurrecting a privileged spelling (Owner/Admin) the assignment
/// row had superseded, for exactly the account whose scope
/// authorization cannot read. Callers that turn the effective role
/// into grants or reach must ask this first and fail closed; a
/// corrupt row proves no role, whatever `users.role_id` spells. An
/// absent row is not unreadable: the legacy fallback still applies.
fn assignment_unreadable(store: &Store<'_>, user_id: &str) -> Result<bool, StaffPolicyError> {
    match store.assignment_for_scope_verdict(user_id) {
        Ok(_) => Ok(false),
        Err(CoreError::PermissionDenied(_)) => Ok(true),
        Err(other) => Err(other.into()),
    }
}

/// Whether the CALLER's user id is carried by more than one row, or
/// by rows spelling different roles: the caller-side twin of the
/// duplicate target verdict (`user_role_spellings`) and the
/// repository doors' ambiguous-identity refusal. `get_user` returns
/// the first row a scan surfaces and `user_is_live` is an EXISTS
/// over every row, so an Owner first row (or a trashed Owner row
/// beside a live Lite one) hid the Lite spelling under the same id
/// in a rebuilt/restored users table without the primary key — the
/// ceiling read the caller as exempt, the assignment door let it
/// mint an Owner, and staff reach read it as org-global. An
/// ambiguous caller proves no grants and no reach.
fn caller_user_ambiguous(store: &Store<'_>, user_id: &str) -> Result<bool, StaffPolicyError> {
    if store
        .list_users()?
        .iter()
        .filter(|user| user.id == user_id)
        .count()
        > 1
    {
        return Ok(true);
    }
    Ok(user_role_spellings(store, user_id)?.len() > 1)
}

/// Whether the caller's effective role id is carried by more than
/// one live row: the caller-side twin of the duplicate target-role
/// verdict (`judged_role_grants_for_id`), inverted — a target role
/// is judged by its widest row, a caller by no row at all when the
/// rows disagree about who the caller is. `get_live_role` returns
/// the first live row a scan surfaces, so a `*` first row hid an
/// empty second row under the caller's role id and every
/// grant-deciding door read the caller as full access.
fn caller_role_ambiguous(store: &Store<'_>, role_id: &str) -> Result<bool, StaffPolicyError> {
    Ok(store
        .list_roles()?
        .iter()
        .filter(|role| role.id == role_id)
        .count()
        > 1)
}

/// Every readable assignment spelling carried by `user_id`, plus
/// whether the id is ambiguous: more than one distinct spelling,
/// or a readable row beside an unreadable one.
///
/// `assignment_for_user` returns the first row a scan surfaces
/// while `list_assignments_map_with_corrupt` keeps the last, so
/// in a rebuilt/restored assignments table without the primary
/// key a scoped Lite first row hid a global Owner second row
/// under the same user id — the target arms read a branch-scoped
/// Lite a cashier could PIN-reset, the map-based effective-Owner
/// count read a second org-global Owner, and as a caller the id
/// held its first row's reach outright. Comparing the two reads
/// is the staff-side verdict available through the store API:
/// disagreement proves duplicate rows, and a readable row beside
/// a corrupt one is the same ambiguity (a lone corrupt row stays
/// merely unreadable, judged by the existing arms). Identical
/// duplicate rows read identically through both doors and are
/// indistinguishable here; every write lands by user_id on all
/// rows at once, so they carry no second spelling to hide.
fn assignment_spellings(
    store: &Store<'_>,
    user_id: &str,
) -> Result<(Vec<Assignment>, bool), StaffPolicyError> {
    let mut rows: Vec<Assignment> = Vec::new();
    if let Some(first) = store.assignment_for_user(user_id)? {
        rows.push(first);
    }
    let (map, corrupt) = store.list_assignments_map_with_corrupt()?;
    if let Some(mapped) = map.get(user_id)
        && !rows.iter().any(|held| held == mapped)
    {
        rows.push(mapped.clone());
    }
    let ambiguous = rows.len() > 1 || (!rows.is_empty() && corrupt.iter().any(|id| id == user_id));
    Ok((rows, ambiguous))
}

/// Whether `user_id` carries duplicate assignment rows that
/// disagree (see [`assignment_spellings`]): an ambiguous caller
/// proves no grants and no reach, and an ambiguous target is
/// covered by nobody restricted.
fn assignment_ambiguous(store: &Store<'_>, user_id: &str) -> Result<bool, StaffPolicyError> {
    Ok(assignment_spellings(store, user_id)?.1)
}

/// A role's stored grants, or `None` when they cannot be read.
///
/// [`Role::permission_keys`] collapses malformed JSON to the empty
/// list — right for rendering and for authorization (a role whose
/// grants cannot be parsed authorizes nothing), wrong for a subset
/// verdict, where the empty list is a proof the stored row never
/// gave. Grant-deciding policy reads through here so an unreadable
/// row is judged unprovable, never empty.
fn stored_role_grants(role: &Role) -> Option<Vec<String>> {
    serde_json::from_str(&role.permissions).ok()
}

/// The grants a role must be JUDGED by on an assignment door: its
/// stored grants, plus — for a builtin preset id — the preset grants
/// the seeder will restore. Preset rows are seeder-owned:
/// `seed_default_roles` upserts every preset id and overwrites its
/// grants on startup (and from the UI), so a stored Owner/Admin row
/// narrowed to `[]` (crafted, sync-applied or restored) is a delayed
/// grant, not an empty one. Judging the stored row alone let a
/// `staff:manage_roles` holder mint an Owner account while the
/// preset read empty — the next seed handed it `*` — and let a
/// grant-limited caller assign, or PIN-reset a holder of, a narrowed
/// Admin preset the seeder then refilled: the same revival the
/// trashed-role and unreadable-grants arms already refuse. The union
/// keeps a stored row WIDER than its preset judged by what it
/// actually grants today. `None` stays the unreadable verdict.
fn judged_role_grants(role: &Role) -> Option<Vec<String>> {
    let mut grants = stored_role_grants(role)?;
    if let Some(preset) = platform_core::rbac::ROLE_PRESETS
        .iter()
        .find(|preset| preset.id == role.id)
    {
        for grant in preset.permissions {
            if !grants.iter().any(|held| held == grant) {
                grants.push((*grant).to_string());
            }
        }
    }
    Some(grants)
}

/// The judged grants of EVERY row carrying `role_id`, live or
/// trashed: the union over duplicate rows, unreadable if any row
/// is. The outer `None` is a missing id; the inner `None` is an
/// id whose grants cannot be proven.
///
/// `Store::get_role` returns the first row a scan happens to
/// surface, so judging that row alone let an empty first row hide
/// a `*` (or unreadable) second row under the same id in a
/// rebuilt/restored roles table without the primary key — the
/// repository doors refuse such duplicates as an ambiguous
/// identity and the last-owner count refuses to count them, but
/// the assignment doors read the id as empty: a grant-limited
/// caller could assign it, a `staff:manage_roles` holder could
/// mint it past the Owner-only full-access arm, and its holder
/// could be PIN-reset as if they held nothing. Every write lands
/// by id, on all rows at once, and whichever row a later
/// restore/rebuild surfaces first is the grant the holder ends
/// up with, so the id is judged by the widest row it carries —
/// the same delayed-grant verdict `judged_role_grants` gives a
/// narrowed preset. A trashed row past the restorable window is
/// in neither list; `get_role` still finds it, so it is judged
/// alone rather than read as missing.
fn judged_role_grants_for_id(
    store: &Store<'_>,
    role_id: &str,
) -> Result<Option<Option<Vec<String>>>, StaffPolicyError> {
    let mut rows: Vec<Role> = store
        .list_roles()?
        .into_iter()
        .filter(|role| role.id == role_id)
        .collect();
    rows.extend(
        store
            .list_trashed_roles()?
            .into_iter()
            .map(|trashed| trashed.role)
            .filter(|role| role.id == role_id),
    );
    if rows.is_empty() {
        return Ok(store
            .get_role(role_id)?
            .map(|role| judged_role_grants(&role)));
    }
    let mut grants: Vec<String> = Vec::new();
    for role in &rows {
        let Some(row_grants) = judged_role_grants(role) else {
            return Ok(Some(None));
        };
        for grant in row_grants {
            if !grants.iter().any(|held| held == &grant) {
                grants.push(grant);
            }
        }
    }
    Ok(Some(Some(grants)))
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
/// missing role for a caller who holds it. A role whose stored grants
/// cannot be parsed is unresolvable in the same way: it grants
/// nothing today (`permission_keys` collapses malformed JSON to the
/// empty set), but it revives whole when the stored grants are
/// repaired, so reading it as the empty set let a grant-limited
/// caller hand it out — or reset its holder's PIN — with no
/// `staff:manage_roles` at all. The role delete/restore doors
/// already refuse unreadable grants as unprovable; this is the same
/// verdict on the assignment door.
pub fn role_grants_subset_of_caller(
    store: &Store<'_>,
    caller_role: Option<&Role>,
    role_id: &str,
) -> Result<bool, StaffPolicyError> {
    // Target side deliberately unfiltered: a trashed target role
    // grants nothing today but revives whole on restore, so handing
    // it out (or resetting its holder's PIN) still needs the same
    // authority as handing out its grants. Duplicate rows under
    // one id are judged by their union for the same reason (see
    // `judged_role_grants_for_id`).
    let Some(grants) = judged_role_grants_for_id(store, role_id)? else {
        return Ok(false);
    };
    let Some(grants) = grants else {
        return Ok(false);
    };
    // An ambiguous caller role (duplicate live rows under its id)
    // holds nothing here either: the passed row is whichever one a
    // scan surfaced first, not a proven grant set.
    let caller_role = match caller_role {
        Some(caller) if caller_role_ambiguous(store, &caller.id)? => None,
        other => other,
    };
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
pub fn requested_role_grants(grants_json: &str) -> Vec<String> {
    serde_json::from_str(grants_json).unwrap_or_default()
}

/// The caller's effective role, resolved exactly as authorization resolves it:
/// the assignment row first, `users.role_id` as the legacy fallback (see
/// [`effective_role_id`]). Read LIVE: a trashed role grants nothing, so
/// its holder is an unresolvable caller here — including the Owner
/// exemption, which is a role grant like any other. A dead HOLDER
/// (inactive, or trashed-but-active) likewise holds nothing: the core
/// gate denies such a holder, and the ceiling must not hand its
/// grants back to a caller that forgot the gate.
fn effective_caller_role(
    store: &Store<'_>,
    caller_user_id: &str,
) -> Result<Option<Role>, StaffPolicyError> {
    let Some(user) = store.get_user(caller_user_id)? else {
        return Ok(None);
    };
    if !store.user_is_live(caller_user_id)? {
        return Ok(None);
    }
    if assignment_unreadable(store, caller_user_id)? {
        return Ok(None);
    }
    let role_id = effective_role_id(store, &user)?;
    if caller_user_ambiguous(store, caller_user_id)?
        || caller_role_ambiguous(store, &role_id)?
        || assignment_ambiguous(store, caller_user_id)?
    {
        return Ok(None);
    }
    Ok(store.get_live_role(&role_id)?)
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
/// and `is_org_global_caller` already read, never a new name list. The id
/// alone does not carry the exemption, though: a stored Owner row whose
/// grants cannot be read, or no longer carry `*`, authorizes nothing at
/// the gate, so it is judged by the grants it actually holds like every
/// other caller — the same grant-based verdict the assignment door's
/// full-access arm already gives. Admin is
/// deliberately NOT exempt: its grant list is finite, and the ceiling is
/// "what the author holds", not "what an org-global caller is". An unresolvable
/// caller holds nothing, so every non-empty request is refused (fail closed).
///
/// # Errors
///
/// [`StaffPolicyError::PermissionDenied`] carrying [`ROLE_GRANT_REFUSAL`] and the
/// first missing key; [`StaffPolicyError::Core`] on store errors.
pub fn enforce_role_authoring_grants(
    store: &Store<'_>,
    caller_user_id: &str,
    requested: &[String],
) -> Result<(), StaffPolicyError> {
    let caller = effective_caller_role(store, caller_user_id)?;
    if caller.as_ref().is_some_and(|role| {
        role.id == kasirmu_core::builtin_roles::OWNER && role.has_permission("*")
    }) {
        return Ok(());
    }
    for key in requested {
        if !caller.as_ref().is_some_and(|role| role.has_permission(key)) {
            return Err(StaffPolicyError::PermissionDenied(format!(
                "{ROLE_GRANT_REFUSAL}; missing '{key}'"
            )));
        }
    }
    Ok(())
}

/// The caller's effective role for [`enforce_role_assignment_policy`],
/// extracted for RS-R1000 complexity.
fn assignment_caller_role(
    store: &Store<'_>,
    caller_user_id: &str,
) -> Result<Option<Role>, StaffPolicyError> {
    // The caller's effective role, resolved as authorization resolves
    // it. Both command bodies gate on `staff:create`/`staff:update`
    // before calling here, and that gate refuses an unreadable caller
    // assignment outright, so the `users.role_id` fallback in
    // `effective_role_id` only ever means a legacy row with no
    // assignment. The unreadable check below keeps this function
    // fail-closed even for a future caller that forgets the gate.
    Ok(match store.get_user(caller_user_id)? {
        // A dead holder (inactive or trashed) holds no grants here
        // either: every grant-bearing assignment then takes the
        // `staff:manage_roles` arm, whose gate denies the holder.
        Some(caller) if store.user_is_live(caller_user_id)? => {
            let role_id = effective_role_id(store, &caller)?;
            // An ambiguous caller identity refuses outright rather
            // than merely holding nothing: holding nothing still
            // takes the `staff:manage_roles` arm, whose core gate
            // reads the same first row and would wave the write
            // through on the hidden spelling's grants.
            if caller_user_ambiguous(store, caller_user_id)?
                || caller_role_ambiguous(store, &role_id)?
                || assignment_ambiguous(store, caller_user_id)?
            {
                return Err(StaffPolicyError::PermissionDenied(
                    "caller identity is ambiguous; refusing staff change".into(),
                ));
            }
            store.get_live_role(&role_id)?
        }
        _ => None,
    })
}

/// Whether the assignment takes the `staff:manage_roles` arm of
/// [`enforce_role_assignment_policy`], extracted for RS-R1000
/// complexity.
fn assignment_needs_manage_roles(
    store: &Store<'_>,
    caller_role: Option<&Role>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    target_role_id: &str,
) -> Result<bool, StaffPolicyError> {
    let mut needs_manage_roles = !role_grants_subset_of_caller(store, caller_role, target_role_id)?;

    if let Some(target_id) = target_user_id {
        // Every spelling of the target's current role: the
        // assignment authorization reads, and each `users.role_id`
        // row carrying the id (see `user_role_spellings`). The
        // writes keep them in sync, so a divergence is a corrupt-ish
        // row — and a PIN reset on an account any spelling calls
        // Admin is not a Manager's to make.
        let mut current_role_ids = user_role_spellings(store, target_id)?;
        for assignment in assignment_spellings(store, target_id)?.0 {
            if !current_role_ids
                .iter()
                .any(|held| held == &assignment.role_id)
            {
                current_role_ids.push(assignment.role_id);
            }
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

    Ok(needs_manage_roles)
}

/// The self-change and last-Owner guards of
/// [`enforce_role_assignment_policy`], extracted for RS-R1000
/// complexity.
fn refuse_self_or_last_owner_change(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    target_role_id: &str,
    target_is_active: bool,
) -> Result<(), StaffPolicyError> {
    if let Some(target_id) = target_user_id {
        // No self-promotion / self-deactivation: a user cannot change their
        // own role and cannot deactivate their own account (STAFF-10).
        if target_id == caller_user_id {
            let caller = store
                .get_user(caller_user_id)?
                .ok_or_else(|| StaffPolicyError::PermissionDenied("user not found".into()))?;
            // Judged against the EFFECTIVE role (assignment row
            // first, as authorization resolves it), not
            // users.role_id alone: naming the users.role_id
            // spelling of a divergent account changed its
            // effective role — self-demotion, or self-promotion
            // back to a stale Owner spelling — while reading as
            // "unchanged" here. Re-saving the effective role is
            // the idempotent replay and stays allowed.
            if effective_role_id(store, &caller)? != target_role_id {
                return Err(StaffPolicyError::PermissionDenied(
                    "you cannot change your own role".into(),
                ));
            }
            if !target_is_active {
                return Err(StaffPolicyError::PermissionDenied(
                    "you cannot deactivate your own account".into(),
                ));
            }
        }

        // Last-owner protection: cannot deactivate/demote the last active Owner.
        // Both spellings of the target role count, as in the
        // manage-roles arm above: an account authorization resolves
        // as Owner through its assignment row is an Owner for this
        // guard even when users.role_id says otherwise.
        if target_role_id != kasirmu_core::builtin_roles::OWNER || !target_is_active {
            let assignment_owner = assignment_spellings(store, target_id)?
                .0
                .iter()
                .any(|a| a.role_id == kasirmu_core::builtin_roles::OWNER);
            // Every users-row spelling counts, not just the first
            // row `get_user` surfaces: a Lite first row hid an
            // Owner second row from this guard exactly as it hid
            // an Admin one from the current-role arm above.
            let owner_spelled = assignment_owner
                || user_role_spellings(store, target_id)?
                    .iter()
                    .any(|role_id| role_id == kasirmu_core::builtin_roles::OWNER);
            if owner_spelled {
                let effective_owners = effective_active_owner_ids(store)?;
                // Block when this write would leave zero effective
                // Owners: the target is the sole one, or there is
                // none already and the target is an owner-spelled
                // recovery account. Removing a non-effective
                // owner spelling (scoped, phantom) while an
                // effective Owner remains is not frozen.
                if effective_owners.is_empty()
                    || (effective_owners.len() == 1
                        && effective_owners.iter().any(|id| id == target_id))
                {
                    return Err(StaffPolicyError::PermissionDenied(
                        "cannot deactivate or demote the last active Owner".into(),
                    ));
                }
            }
        }
    }

    Ok(())
}

/// The Owner-only full-access assignment guard of
/// [`enforce_role_assignment_policy`], extracted for RS-R1000
/// complexity.
fn refuse_full_access_assignment(
    store: &Store<'_>,
    caller_role: Option<&Role>,
    target_user_id: Option<&str>,
    target_role_id: &str,
) -> Result<(), StaffPolicyError> {
    // Full-access assignment is Owner-only (see the doc bullet above).
    // Judged on the target role id's grants over every row carrying
    // it, trashed or not (see `judged_role_grants_for_id`) — a
    // trashed `*` role revives whole on restore — and skipped when the
    // target already holds that exact role under the spelling
    // authorization reads, because an in-place edit mints no new grant.
    // A missing target role proves no `*` and falls through to the
    // downstream write's missing-role refusal, as the subset arm does.
    let caller_holds_full_access = caller_role.is_some_and(|role| role.has_permission("*"));
    if !caller_holds_full_access
        && let Some(grants) = judged_role_grants_for_id(store, target_role_id)?
        && grants
            .as_ref()
            .is_none_or(|grants| grants.iter().any(|grant| grant == "*"))
    {
        let already_holds = match target_user_id {
            // An unreadable assignment proves no current grant either:
            // the users.role_id fallback would call a corrupt row an
            // in-place edit while the write re-mints the role whole.
            Some(target_id) if !assignment_unreadable(store, target_id)? => {
                match store.get_user(target_id)? {
                    Some(target) => effective_role_id(store, &target)? == target_role_id,
                    None => false,
                }
            }
            Some(_) => false,
            None => false,
        };
        if !already_holds {
            // The refusal names which unprovable case fired: a
            // readable `*` grant, or grants that cannot be read at
            // all (and so cannot be proven short of `*`).
            let message = if grants.is_none() {
                "only an Owner may assign a role whose grants cannot be read"
            } else {
                "only an Owner may assign a role with full access"
            };
            return Err(StaffPolicyError::PermissionDenied(message.into()));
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
/// - A full-access (`*`) role may only be ASSIGNED by a caller who
///   already holds `*`: `staff:manage_roles` lets an Admin assign roles
///   beyond their own grants, but minting a new Owner is ownership
///   transfer — the one thing the Admin preset excludes — and the
///   authoring ceiling already refuses a non-Owner a `*` grant, so
///   assignment must not be the way around it. A role whose stored
///   grants cannot be read is judged the same way — a mixed array
///   can hide a literal `*` behind the parse failure, so its grants
///   cannot be proven short of full access — and so is a preset row
///   narrowed below its preset: the seeder re-syncs preset grants,
///   so the Owner preset is full access however empty its stored
///   row currently reads (`judged_role_grants`). Editing an account that
///   already holds the role mints nothing and stays on the
///   manage-roles arm above.
pub fn enforce_role_assignment_policy(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    target_role_id: &str,
    target_is_active: bool,
) -> Result<(), StaffPolicyError> {
    let caller_role_owned = assignment_caller_role(store, caller_user_id)?;
    let caller_role = caller_role_owned.as_ref();

    let needs_manage_roles = assignment_needs_manage_roles(
        store,
        caller_role,
        caller_user_id,
        target_user_id,
        target_role_id,
    )?;

    if needs_manage_roles {
        require_permission_for_user(store, caller_user_id, permissions::STAFF_MANAGE_ROLES)?;
    }

    refuse_self_or_last_owner_change(
        store,
        caller_user_id,
        target_user_id,
        target_role_id,
        target_is_active,
    )?;

    refuse_full_access_assignment(store, caller_role, target_user_id, target_role_id)
}

/// Active Owners who actually hold org-global full access: the
/// same bar `is_org_global_caller` applies to the Owner preset.
/// The live Owner role must still carry `*` (a narrowed,
/// unreadable or trashed preset row authorizes no full access
/// for anyone), and the holder's assignment must be org-wide or
/// the absent legacy row — a branch-scoped Owner is a restricted
/// holder, not a second org-global Owner. `users.role_id` alone
/// never counts when an assignment row exists (phantom Owners
/// inflated the guard past the sole effective Owner), an
/// unreadable assignment proves no Owner, trashed accounts are
/// excluded by `list_users`, inactive ones by the `is_active`
/// read. An id carried by more than one live row proves no Owner
/// either: duplicates mean the table was rebuilt/restored outside
/// the writers (the repository doors refuse the same rows as an
/// ambiguous identity), and counting rows instead of accounts let
/// a duplicated sole Owner inflate the guard past itself — the
/// demote/deactivate write updates by id, both rows at once. An
/// empty result is meaningful to the caller: with no
/// effective Owner left, owner-spelled accounts are the recovery
/// path and stay protected. A duplicated live Owner ROLE id
/// proves no Owner either: `get_live_role` surfaces the first
/// row, so a `*` first row hid an empty second row the count
/// read as full access, while every grant-deciding door judges
/// that caller ambiguous and holding nothing — the counted
/// Owner could not administer staff, yet its count let an Admin
/// demote or narrow the recovery account.
fn effective_active_owner_ids(store: &Store<'_>) -> Result<Vec<String>, StaffPolicyError> {
    let Some(owner_role) = store.get_live_role(kasirmu_core::builtin_roles::OWNER)? else {
        return Ok(Vec::new());
    };
    if !owner_role.has_permission("*")
        || caller_role_ambiguous(store, kasirmu_core::builtin_roles::OWNER)?
    {
        return Ok(Vec::new());
    }
    let (assignments, unreadable) = store.list_assignments_map_with_corrupt()?;
    let users = store.list_users()?;
    let ambiguous_ids: std::collections::HashSet<String> = {
        let mut rows_per_id: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        for user in &users {
            *rows_per_id.entry(user.id.as_str()).or_default() += 1;
        }
        rows_per_id
            .into_iter()
            .filter(|(_, rows)| *rows > 1)
            .map(|(id, _)| id.to_string())
            .collect()
    };
    let mut ids = Vec::new();
    for user in users {
        if !user.is_active
            || ambiguous_ids.contains(&user.id)
            || unreadable.iter().any(|id| id == &user.id)
            // Duplicate assignment rows prove no Owner either:
            // the map keeps the last row while authorization
            // resolves the first, so a global Owner second row
            // behind a scoped Lite first row inflated this count
            // past the sole authorized Owner. A corrupt row
            // beside a readable one is already skipped above.
            || store.assignment_for_user(&user.id)?.as_ref() != assignments.get(&user.id)
        {
            continue;
        }
        let effective = match assignments.get(&user.id) {
            Some(assignment) => {
                assignment.role_id == kasirmu_core::builtin_roles::OWNER && assignment.is_org_wide()
            }
            None => user.role_id == kasirmu_core::builtin_roles::OWNER,
        };
        if effective {
            ids.push(user.id);
        }
    }
    Ok(ids)
}

/// Refuse a requested scope that would narrow the sole effective
/// Owner below org-wide.
///
/// The last-owner guard in [`enforce_role_assignment_policy`]
/// counts EFFECTIVE org-global Owners and refuses demoting or
/// deactivating the last one — but it never sees the requested
/// scope, so re-scoping that same account to one branch (or
/// binding it to one location under a `global` mode) took the
/// effective count from one to zero with the Owner role spelling
/// intact and no demotion to refuse. The requested spec is
/// org-wide exactly when `Assignment::is_org_wide` would say so
/// of the row it writes: `global` mode over the organization.
/// Narrowing one of two effective Owners, a non-Owner, or an
/// already-scoped owner-spelled account stays allowed. With ZERO
/// effective Owners (narrowed, unreadable or trashed Owner preset,
/// or the sole Owner inactive) an org-wide owner-spelled account is
/// the recovery path the demote guard already preserves, so
/// stripping its org-wide scope refuses too: once the preset is
/// re-seeded/restored or the account reactivated it would hold `*`
/// inside one branch, with nobody org-global.
fn refuse_narrowing_sole_effective_owner(
    store: &Store<'_>,
    target_user_id: Option<&str>,
    requested: Option<&AssignmentSpec>,
) -> Result<(), StaffPolicyError> {
    let (Some(target_id), Some(spec)) = (target_user_id, requested) else {
        return Ok(());
    };
    if spec.scope_mode == ScopeMode::Global && spec.scope_type == ScopeType::Organization {
        return Ok(());
    }
    let effective_owners = effective_active_owner_ids(store)?;
    if effective_owners.len() == 1 && effective_owners.iter().any(|id| id == target_id) {
        return Err(StaffPolicyError::PermissionDenied(
            "cannot narrow the last active Owner below org-global scope".into(),
        ));
    }
    if effective_owners.is_empty() {
        // Zero-effective arm, the demote guard's twin: every role
        // spelling counts (each users row carrying the id, plus
        // the assignment), and only an account currently org-wide
        // (org-wide row, or the absent legacy row) has recovery
        // scope to strip — an already-scoped owner-spelled account
        // holds none, so its scope stays editable.
        let (assignment_rows, _) = assignment_spellings(store, target_id)?;
        let owner_spelled = assignment_rows
            .iter()
            .any(|a| a.role_id == kasirmu_core::builtin_roles::OWNER)
            || user_role_spellings(store, target_id)?
                .iter()
                .any(|role_id| role_id == kasirmu_core::builtin_roles::OWNER);
        let currently_org_wide =
            assignment_rows.is_empty() || assignment_rows.iter().any(|a| a.is_org_wide());
        if owner_spelled && currently_org_wide {
            return Err(StaffPolicyError::PermissionDenied(
                "cannot narrow the last active Owner below org-global scope".into(),
            ));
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
fn staff_scope_refusal() -> StaffPolicyError {
    StaffPolicyError::PermissionDenied(STAFF_SCOPE_REFUSAL.to_string())
}

/// Whether the caller administers staff org-wide: their effective role is the
/// builtin Owner or Admin preset AND their assignment does not narrow them
/// (org-wide row, or the legacy absent row).
///
/// Derived from the presets rather than invented: Owner holds `*`, and Admin's
/// own description is "Global scope — everything except ownership transfer,
/// billing, and irreversible org actions" (its grant list carries
/// `staff:manage_roles`). MANAGER is deliberately NOT here even though
/// `role_bypasses_workspace_assignment` lists it: that helper is documented as
/// "sees every workspace IN ITS STORE" (MSL-21) — a store-level bypass, which
/// is exactly the caller H3 must hold inside its own store and branch list.
fn is_org_global_caller(store: &Store<'_>, user_id: &str) -> Result<bool, StaffPolicyError> {
    let Some(user) = store.get_user(user_id)? else {
        return Ok(false);
    };
    if assignment_unreadable(store, user_id)? {
        return Ok(false);
    }
    let role_id = effective_role_id(store, &user)?;
    if role_id != kasirmu_core::builtin_roles::OWNER
        && role_id != kasirmu_core::builtin_roles::ADMIN
    {
        return Ok(false);
    }
    if caller_user_ambiguous(store, user_id)? || caller_role_ambiguous(store, &role_id)? {
        return Ok(false);
    }
    // A trashed role grants nothing at the authorize root, so it
    // confers no org-global reach either: the id alone is not the
    // grant, the live role is. The live role must also still
    // CARRY the grant the exemption is derived from — `*` for
    // Owner (the authoring ceiling's verdict), `staff:manage_roles`
    // for Admin: a preset row narrowed away from that key, or
    // whose grants cannot be read, authorizes nothing like the
    // preset at the gate, so it confers no unrestricted reach
    // either; its holder falls back to their assignment's
    // restricted reach (or the absent-row refusal).
    let Some(role) = store.get_live_role(&role_id)? else {
        return Ok(false);
    };
    let holds_exemption_grant = if role_id == kasirmu_core::builtin_roles::OWNER {
        role.has_permission("*")
    } else {
        role.has_permission(permissions::STAFF_MANAGE_ROLES)
    };
    if !holds_exemption_grant {
        return Ok(false);
    }
    // The preset id alone is not the reach either: an Owner/Admin
    // whose assignment row scopes them to a branch list, or binds
    // them to one location/entity on the resource axis, was
    // narrowed on purpose by whoever wrote that row — the write
    // doors accept such a spec for any target role — and the
    // exemption handed the narrowing straight back (unrestricted
    // roster, PIN resets and global grants outside the assigned
    // scope). `Assignment::is_org_wide` is the exemption bar; the
    // absent legacy row keeps the preset's org-global reading, and
    // a narrower row becomes the caller's restricted reach in
    // `caller_staff_reach` instead of refusing outright.
    match store.assignment_for_scope_verdict(user_id) {
        Ok(None) => Ok(true),
        Ok(Some(assignment)) => Ok(assignment.is_org_wide()),
        Err(CoreError::PermissionDenied(_)) => Ok(false),
        Err(other) => Err(other.into()),
    }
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
pub fn caller_staff_reach(
    store: &Store<'_>,
    caller_user_id: &str,
) -> Result<Option<Assignment>, StaffPolicyError> {
    // A dead holder (inactive, or trashed-but-active) has no reach
    // at all — not the unrestricted org-global reach its role id
    // would otherwise confer, and not its assignment's restricted
    // reach either. An unknown caller keeps the verdict path below,
    // whose fault arm a missing assignment table must still reach.
    if store.get_user(caller_user_id)?.is_some() && !store.user_is_live(caller_user_id)? {
        return Err(staff_scope_refusal());
    }
    // An ambiguous caller identity holds no reach either — not the
    // org-global reach its first row spells, and not the restricted
    // reach its assignment row carries. A ghost caller is not
    // ambiguous and keeps the verdict path below, whose fault arm a
    // missing assignment table must still reach.
    if store.get_user(caller_user_id)?.is_some() && caller_user_ambiguous(store, caller_user_id)? {
        return Err(staff_scope_refusal());
    }
    // Duplicate assignment rows hold no reach either: the first
    // row's restricted reach and the org-global reach a global
    // first row spells both rest on a spelling another row
    // contradicts. A ghost caller is not ambiguous and keeps the
    // verdict path below, whose fault arm a missing assignment
    // table must still reach.
    if store.get_user(caller_user_id)?.is_some() && assignment_ambiguous(store, caller_user_id)? {
        return Err(staff_scope_refusal());
    }
    if is_org_global_caller(store, caller_user_id)? {
        return Ok(None);
    }
    match store.assignment_for_scope_verdict(caller_user_id) {
        Ok(Some(reach)) => {
            // The assignment alone is not reach: its holder must be a
            // known user and its role — the caller's effective role —
            // must be live with readable grants. A trashed or missing
            // role grants nothing at the authorize root, and the
            // ceiling, assignment policy and org-global exemption
            // already read it through the live door; restricted reach
            // returning the row anyway left the scope policy
            // administering accounts for a caller holding no grants
            // at all. A live role whose stored grants cannot be read
            // is the same unprovable caller — it authorizes nothing
            // today and revives whole when the row is repaired, so
            // every other grant-deciding door refuses it rather than
            // reading it as empty. A readable empty grant set is
            // proven empty and keeps its reach; the permission gate
            // decides what its holder may do. An assignment naming
            // no user proves no holder either. Checked after the
            // verdict so a faulted assignment table still surfaces
            // as Core for an unknown caller, never as out-of-scope.
            let role_provable = !caller_role_ambiguous(store, &reach.role_id)?
                && store
                    .get_live_role(&reach.role_id)?
                    .is_some_and(|role| stored_role_grants(&role).is_some());
            if store.get_user(caller_user_id)?.is_none() || !role_provable {
                return Err(staff_scope_refusal());
            }
            Ok(Some(reach))
        }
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
pub fn staff_within_reach(
    store: &Store<'_>,
    reach: &Option<Assignment>,
    target_user_id: &str,
) -> Result<bool, StaffPolicyError> {
    match reach {
        None => Ok(true),
        // A duplicated target assignment is covered by nobody
        // restricted: the cover check reads the first row, so a
        // scoped first row hid a global second row from it.
        Some(caller) => Ok(!assignment_ambiguous(store, target_user_id)?
            && store.assignment_covers_assignment(caller, target_user_id)?),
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
/// - **org-global caller** (Owner/Admin on an org-wide or absent
///   assignment, `is_org_global_caller`) → allowed;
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
/// - **narrowing the sole effective Owner** → REFUSED on both arms:
///   a requested scope that is not org-wide (`global` over the
///   organization) may not take the effective Owner count from one
///   to zero, nor strip org-wide scope from the owner-spelled
///   recovery account while the count is already zero — the
///   scope-door twin of the last-owner demote guard.
/// - **`requested` absent on a create** (`target_user_id` also absent) → refused
///   for a restricted caller: the row `create_user_in_tx` writes when no spec is
///   supplied is the schema default `global`/all/all, wider than every
///   restricted caller. On an update the absent spec means "leave the scope",
///   and the target's current scope was just proven to be within reach.
///
/// # Errors
///
/// [`StaffPolicyError::PermissionDenied`] carrying [`STAFF_SCOPE_REFUSAL`] for every
/// refusal above, and [`StaffPolicyError::Core`] on store errors.
pub fn enforce_staff_scope_policy(
    store: &Store<'_>,
    caller_user_id: &str,
    target_user_id: Option<&str>,
    requested: Option<&AssignmentSpec>,
) -> Result<(), StaffPolicyError> {
    let Some(caller) = caller_staff_reach(store, caller_user_id)? else {
        // Org-global reach grants any scope — except the one write
        // that removes the last effective Owner without demoting
        // them (see `refuse_narrowing_sole_effective_owner`).
        return refuse_narrowing_sole_effective_owner(store, target_user_id, requested);
    };
    if let Some(target_id) = target_user_id
        && (assignment_ambiguous(store, target_id)?
            || !store.assignment_covers_assignment(&caller, target_id)?)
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
    // Org-wide is a status, not just all/all dimensions: a scoped
    // all/all caller covers every branch and workspace, so the
    // dimension test above waves a `global`/organization request
    // through, yet that caller does not hold org-wide reach
    // (`Assignment::is_org_wide` requires `global` mode) — and
    // org-wide is what makes an Owner/Admin org-global, an Owner
    // effective, and a reach cover accounts with no assignment
    // row. Only a caller whose own assignment is already org-wide
    // may grant it; a scoped caller manufacturing it (on themself
    // or on a create) takes back the narrowing their assignment
    // deliberately carries.
    if spec.scope_mode == ScopeMode::Global
        && spec.scope_type == ScopeType::Organization
        && !caller.is_org_wide()
    {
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
    // Judged last on the restricted arm, after the target is
    // proven within reach, so the distinct refusal is no oracle
    // for an out-of-scope account.
    refuse_narrowing_sole_effective_owner(store, target_user_id, Some(spec))
}

/// Whether `requested`'s scope differs from `current` on any field the write
/// actually persists.
///
/// Compared on the EFFECTIVE dimension flags, with the id lists sorted and only
/// where that dimension is a list, because `write_assignment_scope_on` DELETEs
/// and re-INSERTs the dimension rows: the row order is not part of the grant, so
/// `[a, b]` and `[b, a]` are the same scope and must not manufacture an audit
/// event. Re-saving an unchanged scope therefore adds no row.
pub fn assignment_changed(current: Option<&Assignment>, requested: &AssignmentSpec) -> bool {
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

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
