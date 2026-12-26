//! The staff and role trash: soft delete, restore, and the two listing reads.
//!
//! All five commands are owner-gated and operate on the global identity DB.
//!
//! Invariant: the 90-day retention window closes on schedule, not on
//! inspection. The shells' retention daemon runs
//! `Store::purge_expired_trash` on startup and then hourly; each trash read
//! ALSO re-runs its own half before it lists (idempotent), so a row past its
//! deadline can never be read or restored as if it still had time left even
//! between daemon ticks. Both clocks read `TRASH_RETENTION_DAYS` in core.

use kasirmu_core::db::Store;
use kasirmu_core::db::audit_security::{
    SECURITY_ACTION_USER_UPDATE, SECURITY_REASON_ACCOUNT_DELETED, SECURITY_REASON_ACCOUNT_RESTORED,
    SecurityEvent,
};
use kasirmu_core::permissions;

use crate::auth::record_security_event;
use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

use super::{
    RoleDto, StaffMemberDto, caller_staff_reach, enforce_role_authoring_grants,
    enforce_staff_scope_policy, invalidate_user_sessions_except, require_permission_for_user,
    role_dto, staff_within_reach, to_staff_dto,
};

/// Move a staff member to the trash (the soft delete, 90-day window).
///
/// Deletion is owner-only (`staff:delete`) and requires an account that is
/// already INACTIVE — `Store::soft_delete_user` enforces that itself, so the
/// rule holds for every caller and not only this one. A member cannot delete
/// themselves in passing either: the sweep refuses active rows and a caller
/// holding a session is active by definition.
///
/// Every in-memory session of the member is dropped. This closes the gap to
/// zero on THIS host: `BridgeCtx::resolve_session` also re-reads the account,
/// but only once per its 30s revalidation window, so revalidation alone would
/// leave a member working for up to that window. The eviction ends their access
/// here at once; the window is what covers the other hosts sharing this
/// identity DB.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:delete`;
/// [`BridgeError::Core`] on an unknown id as well as on store errors,
/// including the active-account and already-trashed refusals — there is no
/// `BridgeError::NotFound` variant, so the core error surfaces as `Core`.
pub async fn delete_staff_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_DELETE)?;
    // H3 reach: staff:delete via an authored role must not let a
    // branch-scoped caller trash accounts outside their own scope.
    enforce_staff_scope_policy(&store, &session.user_id, Some(id), None)?;
    let user = store.soft_delete_user(id)?;
    // Recorded after the row is trashed, exactly as `create_staff_scoped`
    // records its event after the account exists: `soft_delete_user` commits
    // its own transaction, so there is no outer transaction to join. A failure
    // here can lose the trail but can never resurrect the member.
    record_security_event(
        &store,
        &SecurityEvent::staff_change(
            &session.user_id,
            &user.id,
            &user.username,
            SECURITY_ACTION_USER_UPDATE,
            SECURITY_REASON_ACCOUNT_DELETED,
        ),
        ctx.debug_upgrade,
    );
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Keep no token: the point of the eviction is that NOBODY stays logged in
    // as the deleted member.
    invalidate_user_sessions_except(ctx, &user.id, "", SECURITY_REASON_ACCOUNT_DELETED);
    Ok(())
}

/// Take a staff member back out of the trash.
///
/// They come back INACTIVE, exactly as the delete found them (core owns that
/// invariant), so a restore is not a back door to re-granting access —
/// reactivating is the separate, audited step.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:delete`;
/// [`BridgeError::Core`] when no such member sits in the trash (a purged
/// tombstone included) and on other store errors — the core error surfaces as
/// `Core`, since there is no `BridgeError::NotFound` variant.
pub async fn restore_staff_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<StaffMemberDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_DELETE)?;
    // H3 reach, same as delete: restoring is a staff write on that account.
    enforce_staff_scope_policy(&store, &session.user_id, Some(id), None)?;
    let user = store.restore_user(id)?;
    record_security_event(
        &store,
        &SecurityEvent::staff_change(
            &session.user_id,
            &user.id,
            &user.username,
            SECURITY_ACTION_USER_UPDATE,
            SECURITY_REASON_ACCOUNT_RESTORED,
        ),
        ctx.debug_upgrade,
    );
    // Propagates rather than degrading to a blank profile: see the same three
    // reads in `list_staff_scoped` for why (`staff.rs`).
    let roles = store.list_roles()?;
    let profile = store.get_user_profile(&user.id)?;
    let assignment = store.assignment_for_user(&user.id)?;
    let mut dto = to_staff_dto(&user, &roles, profile.as_ref(), assignment.as_ref());
    dto.staff_code = store.get_staff_code(&user.id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(dto)
}

/// The staff trash, newest first.
///
/// Gated on `staff:delete` rather than `staff:read`, unlike the roster: a deleted
/// identity is still an identity, and a manager who cannot delete anyone has no
/// business reading the names of the people who were. Owner-only by preset, so
/// the same key that admits a delete admits its undo.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:delete`;
/// [`BridgeError::Core`] on store errors.
pub async fn list_staff_trash_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<StaffMemberDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    require_permission_for_user(&store, &session.user_id, permissions::STAFF_DELETE)?;
    // The daemon sweep closes expired windows on schedule; re-running this
    // half before listing (idempotent) means a stale row is never listed as
    // restorable after its deadline, even between daemon ticks.
    store.purge_expired_users()?;
    // Same three reads as the roster, and the same rule: a trash entry that
    // cannot be read is an error, not a name with a blank profile.
    let roles = store.list_roles()?;
    let trashed = store.list_trashed_users()?;
    // Read reach mirrors write reach: scoped callers see only in-reach trash.
    let reach = caller_staff_reach(&store, &session.user_id)?;
    let mut dtos = Vec::with_capacity(trashed.len());
    for entry in &trashed {
        if !staff_within_reach(&store, &reach, &entry.user.id)? {
            continue;
        }
        let profile = store.get_user_profile(&entry.user.id)?;
        let assignment = store.assignment_for_user(&entry.user.id)?;
        let mut dto = to_staff_dto(&entry.user, &roles, profile.as_ref(), assignment.as_ref());
        dto.staff_code = store.get_staff_code(&entry.user.id)?;
        dto.deleted_at = Some(entry.deleted_at.clone());
        dtos.push(dto);
    }
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(dtos)
}

/// Take a custom role back out of the trash.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:manage_roles`;
/// [`BridgeError::Core`] when no such role sits in the trash, and on other
/// store errors — there is no `BridgeError::NotFound` variant.
pub async fn restore_role_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<RoleDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_MANAGE_ROLES)
        .await?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    // Restoring resurrects the role grant set wholesale, so it takes the
    // same ceiling as authoring it: write only what you hold. A missing
    // trash row falls through to restore_role NotFound unchanged.
    if let Some(trashed) = store
        .list_trashed_roles()?
        .into_iter()
        .find(|entry| entry.role.id == id)
    {
        // An unreadable grant set cannot be proven a subset: refuse.
        let grants: Vec<String> =
            serde_json::from_str(&trashed.role.permissions).map_err(|_| {
                BridgeError::PermissionDenied(
                    "trashed role grants cannot be read; restore refused".into(),
                )
            })?;
        enforce_role_authoring_grants(&store, &session.user_id, &grants)?;
    }
    let role = store.restore_role(id)?;
    let dto = role_dto(&store, role)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(dto)
}

/// The role trash, newest first.
///
/// Unlike the staff half this window really deletes at the end of it, which is
/// safe for a role and only for a role: it carries no personal data, and core
/// trashed it only after proving nothing references it (`purge_expired_roles`
/// re-checks inside its own transaction).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `staff:manage_roles`;
/// [`BridgeError::Core`] on store errors.
pub async fn list_role_trash_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<RoleDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_MANAGE_ROLES)
        .await?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    store.purge_expired_roles()?;
    let dtos = store
        .list_trashed_roles()?
        .iter()
        .map(|entry| {
            let mut dto = role_dto(&store, entry.role.clone())?;
            dto.deleted_at = Some(entry.deleted_at.clone());
            Ok(dto)
        })
        .collect::<Result<Vec<_>, BridgeError>>()?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(dtos)
}
