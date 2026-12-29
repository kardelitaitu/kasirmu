//! Workspaces bridge: headless command bodies for workspace listing,
//! navigation screens, per-user workspace assignment, quota remediation and
//! boot resolution (Wave E / E2).
//!
//! Verbatim port of the command bodies from
//! `apps/desktop-tauri/src/commands/workspaces.rs`: SQL, permission-gate
//! calls and their order, log messages and levels, guard placement, error
//! strings and scope-filter behaviour are unchanged. The only rewrites are
//! `state.*` -> `ctx.*` (`bridge_ctx()` seam), `AppError::` ->
//! `BridgeError::`, and `picker_ticket::` -> `crate::picker::`.

use crate::auth::now_or_refuse;

use serde::Serialize;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use kasirmu_core::db::workspaces::{CreateWorkspaceInstanceArgs, WorkspaceDto};
use kasirmu_core::db::{Store, assignments::Assignment};
use kasirmu_core::permissions;
use kasirmu_core::subscription::TenantSubscription;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

type HmacSha256 = Hmac<Sha256>;

/// Keyring service name for the device-binding HMAC secret.
///
/// Bridge-local mirror of `commands::terminals::DEVICE_BINDING_KEYRING_NAME`
/// (same literal): the terminals module is not extracted yet, so this const
/// will collapse onto `kasirmu_bridge::terminals` when that slice lands.
const DEVICE_BINDING_KEYRING_NAME: &str = "oz-pos/device-binding-hmac-key";

/// Legacy workspace DTO (pre-ADR #4).
///
/// Kept for the session-scoped workspace-type listing command. New code
/// should use `WorkspaceDto` from `kasirmu_core::db::workspaces` when it needs
/// instance-aware data.
#[derive(Debug, Serialize, specta::Type)]
#[allow(dead_code)]
pub struct WorkspaceTypeDto {
    /// Key.
    pub key: String,
    /// Display name.
    pub name: String,
    /// Human-readable description.
    pub description: String,
    /// Icon.
    pub icon: String,
}

/// Screen within a workspace as seen by the front-end.
#[derive(Debug, Serialize, specta::Type)]
pub struct WorkspaceScreenDto {
    /// Screen Key.
    pub screen_key: String,
    /// Display sort order.
    pub sort_order: i32,
}

impl From<kasirmu_core::db::workspaces::WorkspaceScreenRow> for WorkspaceScreenDto {
    fn from(r: kasirmu_core::db::workspaces::WorkspaceScreenRow) -> Self {
        Self {
            screen_key: r.screen_key,
            sort_order: r.sort_order,
        }
    }
}

/// Request body for creating a workspace instance; the type lives in
/// `modules_topology::model` (it is hashed into the topology Apply
/// fingerprint and persisted in the recovery journal) and is
/// re-exported here at its old path, serde/Specta shape unchanged.
pub use modules_topology::model::CreateInstanceRequest;

/// DTO returned by `resolve_boot_store`.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BootResolution {
    /// Whether this is bound.
    pub is_bound: bool,
    /// ID of the associated store.
    pub store_id: String,
    /// ID of the associated instance.
    pub instance_id: Option<String>,
}

// ── Pre-session Picker Commands (audit-open-findings residual) ────
// The workspace picker (shown right after login, before a session token
// exists) calls `list_workspaces` / `list_workspace_screens` with the
// short-lived picker ticket minted by `staff_login`. These verify the
// ticket and resolve the REAL user + role from the global identity DB —
// caller-supplied `role_id` / `user_id` are never trusted.

/// Does `table` exist in this SQLite database?
///
/// The global and store schemas diverge after
/// `20260906_rename_store_to_location.sql`, so the picker repair has to ask
/// rather than assume which names it is writing to.
fn table_exists(conn: &rusqlite::Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        rusqlite::params![table],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|n| n > 0)
}

/// Copy the GLOBAL DB's workspace rows into the STORE DB that lacks them.
///
/// Two schemas meet here. `20260906_rename_store_to_location.sql` renamed
/// `store_profiles` to `locations` and `workspace_instances.store_id` to
/// `location_id` in the STORE database, while the GLOBAL database this repair
/// reads still calls them `store_profiles` / `store_id`. Writing the global
/// names into the store DB fails with "no such table: store_profiles" -- and an
/// earlier `let _ =` discarded that error, so the picker looked repaired while
/// the store DB stayed empty and the repair re-ran on every boot.
///
/// Every failure is REPORTED, never swallowed: a repair that silently does
/// nothing is worse than no repair, because it returns rows that will not
/// survive the next boot.
///
/// Extracted so the picker path (`list_workspaces`) and the terminal-management
/// path (`list_workspaces_for_store_scoped`) cannot drift apart again -- the
/// second one simply never got a repair, and the asymmetry was invisible until
/// a test pinned it.
fn repair_store_db_from_global_rows(
    conn: &std::sync::Arc<std::sync::Mutex<rusqlite::Connection>>,
    global_rows: &[WorkspaceDto],
) {
    match conn.lock() {
        Ok(db) => {
            let (profile_table, instance_col) = if table_exists(&db, "locations") {
                ("locations", "location_id")
            } else {
                ("store_profiles", "store_id")
            };
            for r in global_rows {
                if let Err(e) = db.execute(
                    &format!("INSERT OR IGNORE INTO {profile_table} (id, name) VALUES (?1, ?1)"),
                    rusqlite::params![r.store_id],
                ) {
                    tracing::warn!(
                        store_id = %r.store_id,
                        table = profile_table,
                        error = %e,
                        "workspace picker repair could not seed the parent row; the instances below will be rejected"
                    );
                }
            }
            for r in global_rows {
                if let Err(e) = db.execute(
                    &format!(
                        "INSERT OR IGNORE INTO workspace_instances (id, type_key, {instance_col}, name, description, status) VALUES (?1, ?2, ?3, ?4, ?5, 'active')"
                    ),
                    rusqlite::params![
                        r.instance_id,
                        r.type_key,
                        r.store_id,
                        r.name,
                        r.description
                    ],
                ) {
                    tracing::warn!(
                        workspace = %r.instance_id,
                        store_id = %r.store_id,
                        error = %e,
                        "workspace picker repair did not persist; the picker still shows the global rows, but the store DB stays empty and this re-runs on the next boot"
                    );
                }
            }
        }
        Err(_) => tracing::warn!(
            "workspace picker repair skipped: the store DB lock is poisoned; the picker still shows the global rows, but nothing was written"
        ),
    }
}

/// Refuse a named store outside the caller's `user_location_access` set.
///
/// The canonical multi-store rule (`verify_instance_access` on the session
/// path): when the account carries access rows at all, the named store must
/// be among them; no rows means unrestricted (single-store installs).
/// Gate-debt batch 2: `list_workspace_screens` enforced this while its
/// instance-listing siblings only assignment-filtered, so a caller with
/// access rows for one store and no assignment could enumerate another
/// store's workspaces — and trigger the read-repair write into it.
fn require_store_access(
    conn: &rusqlite::Connection,
    user_id: &str,
    store_id: &str,
) -> Result<(), BridgeError> {
    let (has_access_rows, allowed): (bool, bool) = conn.query_row(
        "SELECT COUNT(*) > 0, COALESCE(MAX(location_id = ?2), 0) \
         FROM user_location_access WHERE user_id = ?1",
        rusqlite::params![user_id, store_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if has_access_rows && !allowed {
        tracing::warn!(user_id = %user_id, store_id = %store_id, "workspace listing denied");
        return Err(BridgeError::PermissionDenied(
            "store is outside the caller access".into(),
        ));
    }
    Ok(())
}

/// Scope-filter through the caller's assignment (ADR #35 D5): global /
/// legacy pass all, scoped keeps in-scope store + type; applied BEFORE the
/// read-repair so out-of-scope rows are never written by the caller.
fn in_assignment_scope(
    mut rows: Vec<WorkspaceDto>,
    a: &Option<Assignment>,
    store: &str,
) -> Vec<WorkspaceDto> {
    if let Some(a) = a {
        rows.retain(|d| a.matches_scope(Some(store), Some(&d.type_key)));
    }
    rows
}
/// Refuse a workspace-instance WRITE whose target sits outside the
/// caller's assignment: the STAFF_UPDATE gate scope-checks the session
/// context, so without this a scoped caller could create, rename or
/// archive instance types/stores the list/get doors hide from them.
/// Global/legacy assignments pass, mirroring the read doors.
fn require_write_scope(a: &Option<Assignment>, store: &str, ty: &str) -> Result<(), BridgeError> {
    match a {
        Some(a) if !a.matches_scope(Some(store), Some(ty)) => Err(BridgeError::PermissionDenied(
            "instance outside session scope".into(),
        )),
        _ => Ok(()),
    }
}

/// Row-scope for update/archive/membership: the named row must belong
/// to the session store (a foreign-store row can live in the session
/// file -- the get door refuses it for the same reason) and sit inside
/// the caller's assignment. Returns whether the row exists: a missing
/// row passes through so update/archive keep answering NotFound and
/// the membership door keeps its named unknown-instance refusal.
fn require_instance_row_scope(
    db: &rusqlite::Connection,
    a: &Option<Assignment>,
    session_store: &str,
    id: &str,
) -> Result<bool, BridgeError> {
    let row = db.query_row(
        "SELECT location_id, type_key FROM workspace_instances WHERE id = ?1",
        rusqlite::params![id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    );
    let (store, ty) = match row {
        Ok(row) => row,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    if store != session_store {
        return Err(BridgeError::PermissionDenied(
            "instance outside session scope".into(),
        ));
    }
    require_write_scope(a, &store, &ty).map(|()| true)
}

/// The caller's assignment from the global identity DB (write doors).
/// The account must be live: the permission gate checks `is_active`
/// only, so a trashed-but-active admin would otherwise rename/archive.
async fn caller_assignment(
    ctx: &BridgeCtx<'_>,
    user_id: &str,
) -> Result<Option<Assignment>, BridgeError> {
    let global = ctx.lock_global().await;
    live_role_id(&Store::new(&global), user_id)?;
    Ok(Store::new(&global).assignment_for_user(user_id)?)
}

/// Live account-row role (missing/inactive/trashed refused):
/// listings must not key on the cached session role_id a demotion leaves
/// stale. Liveness goes through the core seam (`get_user` never
/// selects `deleted_at`, so it cannot answer that half alone); the
/// role is then read from the account row.
fn live_role_id(store: &Store<'_>, user_id: &str) -> Result<String, BridgeError> {
    if !store.user_is_live(user_id)? {
        return Err(BridgeError::PermissionDenied("account is not live".into()));
    }
    store
        .get_user(user_id)?
        .map(|user| user.role_id)
        .ok_or_else(|| BridgeError::PermissionDenied("account is not live".into()))
}

/// Load the tenant subscription: clock-rollback validated and signature
/// verified before its tier is honoured. Absent row: Free, or refuse if
/// `required` (quota/remediation doors must not invent a subscription).
fn load_subscription(
    global_db: &rusqlite::Connection,
    required: bool,
) -> Result<TenantSubscription, BridgeError> {
    TenantSubscription::validate_clock_rollback(global_db)?;
    let sub = match TenantSubscription::load(global_db, "default")? {
        Some(sub) => sub,
        None if required => {
            return Err(BridgeError::Internal(
                "default tenant subscription not found".into(),
            ));
        }
        None => {
            tracing::warn!("no subscription found for tenant 'default', defaulting to Free tier");
            TenantSubscription::bootstrap_free()
        }
    };
    sub.verify_signature()?;
    Ok(sub)
}

/// List workspace instances for the pre-session workspace picker.
///
/// The caller presents the picker ticket minted by `staff_login`; the REAL
/// user is resolved from the global identity database and the REAL role is
/// used for the listing. The requested store is opened through
/// `StoreDatabaseManager` so this read cannot accidentally query the
/// global identity database or another store's connection.
pub async fn list_workspaces(
    ctx: &BridgeCtx<'_>,
    ticket: String,
    store_id: String,
) -> Result<Vec<WorkspaceDto>, BridgeError> {
    // 1. Verify the ticket — uniform denial for forged/expired/malformed.
    let now_ts = now_or_refuse("cannot read the system clock; refusing to verify a picker ticket")?;
    let user_id = crate::picker::verify_picker_ticket(&ctx.picker_ticket_secret, &ticket, now_ts)
        .ok_or_else(|| {
        BridgeError::PermissionDenied("invalid or expired picker session".into())
    })?;

    // 2. Resolve the REAL user + role + assignment from the global identity
    //    DB. The ticket binds the user; the role is derived from the DB,
    //    never the claim. The assignment (ADR #35 D5 / spec 0048) is what
    //    constrains a scoped user's picker below.
    let (real_role_id, real_user_id, assignment, sub) = {
        let db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        let store = Store::new(&db);
        let user = store.get_user(&user_id)?.ok_or_else(|| {
            BridgeError::PermissionDenied("picker session user no longer exists".into())
        })?;
        live_role_id(&store, &user_id)?;
        let role = store
            .get_role(&user.role_id)?
            .ok_or_else(|| BridgeError::Internal(format!("role {} not found", user.role_id)))?;
        require_store_access(&db, &user.id, &store_id)?;
        let assignment = store.assignment_for_user(&user.id)?;
        // ADR #5 parity: picker must not enumerate tier-disallowed types
        // (e.g. kds on Free) that create_session would refuse to enter.
        let sub = load_subscription(&db, false)?;
        (role.id, user.id, assignment, sub)
    };

    // 3. List instances in the requested store using the REAL role + user.
    let conn = ctx
        .db_manager
        .open_store(&store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let (mut rows, has_empty) = {
        let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        let rows = store.list_workspaces_with_entitlement(
            &real_role_id,
            Some(&real_user_id),
            &store_id,
            &sub,
        )?;
        let empty = rows.is_empty();
        (rows, empty)
    };

    if has_empty {
        // Scoped so the global guard releases before the store-db repair.
        let global_rows = {
            let global_db: tokio::sync::MutexGuard<'_, rusqlite::Connection> =
                ctx.lock_global().await;
            let global_store = Store::new(&global_db);
            let mut global_rows = global_store.list_workspaces_with_entitlement(
                &real_role_id,
                Some(&real_user_id),
                &store_id,
                &sub,
            )?;
            if global_rows.is_empty()
                && store_id == "default"
                && let Ok(Some(primary)) = global_store.get_primary_location()
            {
                global_rows = global_store.list_workspaces_with_entitlement(
                    &real_role_id,
                    Some(&real_user_id),
                    &primary.id,
                    &sub,
                )?;
            }
            global_rows
        };

        // Scope-filter BEFORE the repair write (see helper).
        rows = in_assignment_scope(global_rows, &assignment, &store_id);
        if !rows.is_empty() {
            repair_store_db_from_global_rows(&conn, &rows);
        }
    }

    Ok(in_assignment_scope(rows, &assignment, &store_id))
}

/// List screens (nav items) for a workspace type during boot/workspace
/// selection. The store ID is explicit so the read is routed to the correct
/// store database.
///
/// The ticket is verified AND the account behind it is resolved from the
/// global identity DB, exactly as its sibling [`list_workspaces`] does. That
/// is not belt-and-braces: a ticket is a bearer credential that outlives the
/// account decisions made after it was minted, so verifying only the signature
/// answered for a DEACTIVATED member, and for a store they have no
/// relationship with. Both halves are refused here — the same two facts the
/// sibling rejects, on the same evidence (the live row plus the
/// `user_location_access` set the session path also honours).
///
/// The screens themselves are the static `workspace_type_screens` table, so
/// this discloses layout metadata rather than business data. It is gated
/// anyway because the sibling is, and an inconsistent pair is what lets the
/// stricter one be relaxed later by someone who reads the looser one as
/// precedent.
///
/// # Errors
///
/// Returns [`BridgeError::PermissionDenied`] for a forged/expired ticket, an
/// account that is no longer live, or a store the caller may not reach, and
/// [`BridgeError::Core`] on DB errors.
pub async fn list_workspace_screens(
    ctx: &BridgeCtx<'_>,
    ticket: String,
    type_key: String,
    store_id: String,
) -> Result<Vec<WorkspaceScreenDto>, BridgeError> {
    let now_ts = now_or_refuse("cannot read the system clock; refusing to verify a picker ticket")?;
    let user_id = crate::picker::verify_picker_ticket(&ctx.picker_ticket_secret, &ticket, now_ts)
        .ok_or_else(|| {
        BridgeError::PermissionDenied("invalid or expired picker session".into())
    })?;

    // Resolve the REAL user and require live access to the named store,
    // mirroring `list_workspaces` step 2. The picker has not chosen an
    // instance yet, so the store-level question is asked directly: the account
    // must be live (not trashed/deactivated), and when it carries `user_location_access`
    // rows at all the named store must be among them — the same fail-closed
    // rule `verify_instance_access` applies to a session.
    {
        let db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        let store = Store::new(&db);
        let user = store.get_user(&user_id)?.ok_or_else(|| {
            BridgeError::PermissionDenied("picker session user no longer exists".into())
        })?;
        live_role_id(&store, &user_id)?;
        require_store_access(&db, &user.id, &store_id)?;
    }

    let conn = ctx
        .db_manager
        .open_store(&store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let rows = Store::new(&db).list_workspace_type_screens(&type_key)?;
    Ok(rows.into_iter().map(Into::into).collect())
}

// ── Scoped Commands (ADR #7) ────────────────────────────────────────

/// List workspace instances accessible to the session user within their store. ADR #7.
///
/// ADR #5: Filters results by subscription tier entitlement.
pub async fn list_workspaces_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<WorkspaceDto>, BridgeError> {
    // ungated-ok: the picker itself - every authenticated role must reach it; scoped by
    // assignment and filtered by tier entitlement below.
    let session = ctx.resolve_session(session_token)?; // ADR #5: Load subscription from global DB for entitlement filtering.
    // Also validates the system clock has not been rolled back. The user's
    // assignment (ADR #35 D5 / spec 0048) rides the same global-DB lock so
    // the listing below can scope-filter post-login switches. The FULL
    // subscription (not just its tier) is kept so entitlement filtering
    // honors the signed payload's allowed_types_json — a Plus +
    // restaurant_starter bundle lists kds even though the Plus tier
    // statically excludes it (C3.2).
    let (sub, assignment, role_id) = {
        let global_db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        let sub = load_subscription(&global_db, false)?;
        let assignment = Store::new(&global_db).assignment_for_user(&session.user_id)?;
        let role_id = live_role_id(&Store::new(&global_db), &session.user_id)?;
        (sub, assignment, role_id)
    };
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let rows = store.list_workspaces_with_entitlement(
        &role_id,
        Some(&session.user_id),
        &session.store_id,
        &sub,
    )?;
    Ok(in_assignment_scope(rows, &assignment, &session.store_id))
}

/// Get a single workspace instance. `is_default` reflects the session user. ADR #7.
pub async fn get_workspace_instance_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    instance_id: String,
) -> Result<WorkspaceDto, BridgeError> {
    // ungated-ok: picker read every authenticated role must reach (Auditor
    // and Custom hold no workspaces:switch); the row must belong to the
    // SESSION store and sit inside the caller's assignment scope, the same
    // two rules the listing siblings apply — fetching by id alone read
    // out-of-scope types and cross-store rows living in the session file.
    let session = ctx.resolve_session(session_token)?;
    let global = ctx.lock_global().await;
    let sub = load_subscription(&global, false)?;
    let assignment = Store::new(&global).assignment_for_user(&session.user_id)?;
    // Live-account check like the listing siblings: session revalidation
    // is windowed/fail-open, so a dead account must refuse here directly.
    live_role_id(&Store::new(&global), &session.user_id)?;
    drop(global); // skipcq: RS-E1011 -- release before opening the store db
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let dto = Store::new(&db).get_workspace_instance(&instance_id, Some(&session.user_id))?;
    if dto.store_id != session.store_id
        || !sub.allows_workspace_type_for_connection(&db, &dto.type_key)
        || assignment.is_some_and(|a| !a.matches_scope(Some(&dto.store_id), Some(&dto.type_key)))
    {
        return Err(BridgeError::PermissionDenied(
            "instance outside session scope".into(),
        ));
    }
    Ok(dto)
}

/// Create a new workspace instance (admin). Permission from session. ADR #7.
///
/// ADR #5: Enforces subscription tier quota before creating.
pub async fn create_workspace_instance_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    req: CreateInstanceRequest,
) -> Result<WorkspaceDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    // Authorization: the session user's identity + role live in the GLOBAL
    // identity DB — the store DB has an empty `users` table by design, so
    // every scoped command authorizes against the global DB before touching
    // the store connection.
    ctx.require_session_permission(&session, permissions::STAFF_UPDATE)
        .await?;
    // The row is written into the SESSION store's database, so a
    // caller-supplied store_id naming any other store would mislabel
    // the instance (and charge another store's quota). The session
    // store is the only store this door may create in.
    if req.store_id != session.store_id {
        return Err(BridgeError::PermissionDenied(
            "workspace instance store_id must match the session store".into(),
        ));
    }

    // ADR #5: Load subscription from the GLOBAL database first.
    // Also validates the system clock has not been rolled back.
    // This must happen before opening the store DB to avoid holding
    // a std::sync::MutexGuard across an .await boundary. The caller's
    // assignment rides the same lock: the requested type must sit
    // inside it, asked before quota so a tier limit cannot mask the
    // scope refusal.
    let (sub, assignment) = {
        let global = ctx.lock_global().await;
        let sub = load_subscription(&global, true)?;
        let assignment = Store::new(&global).assignment_for_user(&session.user_id)?;
        live_role_id(&Store::new(&global), &session.user_id)?;
        (sub, assignment)
    };
    require_write_scope(&assignment, &req.store_id, &req.type_key)?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    // The signed payload's allowed_types_json is the workspace-type
    // entitlement source (C3.2: Plus + restaurant_starter lists kds); the
    // register-count limit still comes from the effective tier inside.
    store.enforce_instance_quota(&sub, &req.type_key, &req.store_id)?;
    let _row = store.create_workspace_instance_with_purpose(CreateWorkspaceInstanceArgs {
        id: req.id.clone(),
        type_key: req.type_key.clone(),
        store_id: req.store_id.clone(),
        name: req.name.clone(),
        description: req.description.clone().unwrap_or_default(),
        colour: req.colour.clone(),
        purpose_key: req
            .purpose_key
            .clone()
            .unwrap_or_else(|| "general".to_string()),
    })?;
    let dto = store.get_workspace_instance(&req.id, Some(&session.user_id))?;
    tracing::info!(
        instance_id = %req.id,
        type_key = %req.type_key,
        store_id = %req.store_id,
        "workspace instance created (scoped)"
    );
    Ok(dto)
}

/// Update the editable fields of a workspace instance (admin). ADR #7.
///
/// Renames the instance and updates its description / accent colour.
/// The `type_key` and `store_id` are immutable and cannot be changed.
/// Requires `STAFF_UPDATE` permission from the session user.
pub async fn update_workspace_instance_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    instance_id: String,
    name: String,
    description: Option<String>,
    colour: Option<String>,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_UPDATE)
        .await?;
    let assignment = caller_assignment(ctx, &session.user_id).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    require_instance_row_scope(&db, &assignment, &session.store_id, &instance_id)?;
    let store = Store::new(&db);
    store.update_workspace_instance(
        &instance_id,
        &name,
        description.as_deref(),
        colour.as_deref(),
    )?;
    tracing::info!(instance_id = %instance_id, "workspace instance updated (scoped)");
    Ok(())
}

/// Archive (soft-delete) a workspace instance (admin). ADR #7.
///
/// Sets the instance status to `archived`, preserving referential
/// integrity with historical sales. Requires `STAFF_UPDATE` permission.
pub async fn archive_workspace_instance_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    instance_id: String,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_UPDATE)
        .await?;
    let assignment = caller_assignment(ctx, &session.user_id).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    require_instance_row_scope(&db, &assignment, &session.store_id, &instance_id)?;
    let store = Store::new(&db);
    store.archive_instance(&instance_id)?;
    tracing::info!(instance_id = %instance_id, "workspace instance archived (scoped)");
    Ok(())
}

/// Resolve which store a §J quota-remediation command will act on.
///
/// `None` keeps the historical behaviour: the caller's own store, taken from the
/// session. `Some(id)` lets the owner-facing tenant-level over-quota card remediate
/// a location the caller is not currently signed in to, which is the case the
/// remediation exists for — an owner with 3 surplus registers in store B while
/// signed in to store A.
///
/// The id is validated against the tenant's `locations` table BEFORE any store
/// database is opened. `DbManager::open_store` creates the file when it is missing
/// (platform/core/src/database/manager.rs:70), so an unvalidated id would silently
/// mint a fresh store database, find nothing to remediate there, and return a
/// successful `0`. For a quota repair that is the worst available failure shape:
/// it looks finished. `resolve_session`/`open_store` are also never given a
/// caller-supplied id anywhere else, so this stays the single choke point.
pub fn remediation_target(
    global: &rusqlite::Connection,
    session_store_id: &str,
    requested: Option<String>,
) -> Result<String, BridgeError> {
    let Some(raw) = requested else {
        return Ok(session_store_id.to_string());
    };
    // Trimmed before it is used anywhere: this value goes on to name a database
    // file through open_store, so a padded id must not become a second, distinct
    // store that merely looks like the first.
    let id = raw.trim();
    if id.is_empty() {
        return Err(BridgeError::Invalid(
            "store_id must not be blank; omit it to target the caller's own store".into(),
        ));
    }
    if Store::new(global).get_location_profile(id)?.is_none() {
        return Err(BridgeError::Invalid(format!("unknown store: {id}")));
    }
    Ok(id.to_string())
}

/// Authorize a remediation target store against the caller's assignment.
///
/// `require_session_permission` evaluates the SESSION store; an explicit
/// cross-store target must ALSO sit inside the caller's branch scope, or
/// a branch-scoped `workspaces:switch` holder could suspend/recover
/// another branch's registers. Global assignments and legacy users
/// without an assignment row stay unrestricted (the scoped checker's
/// documented carve-outs), which keeps the owner-facing cross-store
/// remediation card working.
async fn authorize_remediation_target(
    ctx: &BridgeCtx<'_>,
    session: &kasirmu_core::session::SessionContext,
    target: &str,
) -> Result<(), BridgeError> {
    let global_db = ctx.lock_global().await;
    let global_store = Store::new(&global_db);
    // Live-account check: the permission gate checks is_active only,
    // so a trashed-but-active admin would otherwise recover/suspend.
    live_role_id(&global_store, &session.user_id)?;
    ctx.require_user_permission_scoped(
        &global_store,
        &session.user_id,
        permissions::WORKSPACES_SWITCH,
        Some(target),
        Some(&session.type_key),
    )
}

/// Recover `QuotaSuspended` workspace instances after a tier upgrade. ADR #5 Phase 3b.
///
/// Iterates the target store's database, restores suspended instances up to
/// the tier's per-store register limit, and returns the count of restored instances.
pub async fn recover_workspace_instances_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    store_id: Option<String>,
) -> Result<u32, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::WORKSPACES_SWITCH)
        .await?;
    // §J B1: an explicit target is owner-level and cross-store, so it is validated
    // against `locations` before the store db is opened. The gate stays
    // WORKSPACES_SWITCH either way — the permission is what a caller may do, the
    // validated id only says which store they may do it to.
    // Same async shell the desktop `resolve_remediation_target` performed: take
    // the global lock, forward, release.
    let target = {
        let global_db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        remediation_target(&global_db, &session.store_id, store_id)?
    };
    authorize_remediation_target(ctx, &session, &target).await?;

    // Load subscription from the GLOBAL database.
    let sub = load_subscription(&*ctx.lock_global().await, true)?;

    let conn = ctx
        .db_manager
        .open_store(&target)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    // Ledger time (store DB): rollback must not restore paid-tier
    // instances, nor spare surplus ones from suspension.
    let effective = sub.effective_tier_for_connection(&db);
    let restored = store.auto_recover_instances(&target, &effective)?;
    tracing::info!(
        store_id = %target,
        caller_store = %session.store_id,
        restored = %restored,
        tier = %effective.name(),
        "workspace instances recovered after tier upgrade"
    );
    Ok(restored as u32)
}

/// Suspend surplus workspace instances after a tier downgrade. ADR #5 Phase 3c.
///
/// If the store has more active instances than the tier allows, the
/// least-recently-used instances are transitioned to `QuotaSuspended`.
/// Returns the count of suspended instances.
pub async fn suspend_surplus_workspace_instances_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    store_id: Option<String>,
) -> Result<u32, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::WORKSPACES_SWITCH)
        .await?;
    // §J B1: see `remediation_target`. An explicit store is validated
    // against `locations` before its database is opened, so a typo cannot create
    // an empty store db and report a clean 0-instance suspension.
    let target = {
        let global_db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        remediation_target(&global_db, &session.store_id, store_id)?
    };
    authorize_remediation_target(ctx, &session, &target).await?;

    // Load subscription from the GLOBAL database.
    let sub = load_subscription(&*ctx.lock_global().await, true)?;

    let conn = ctx
        .db_manager
        .open_store(&target)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    // Ledger time (store DB): rollback must not restore paid-tier
    // instances, nor spare surplus ones from suspension.
    let effective = sub.effective_tier_for_connection(&db);
    let suspended = store.suspend_surplus_instances(&target, &effective)?;
    tracing::info!(
        store_id = %target,
        caller_store = %session.store_id,
        suspended = %suspended,
        tier = %effective.name(),
        "surplus workspace instances suspended after tier downgrade"
    );
    Ok(suspended as u32)
}

/// List screens for a workspace type from the store-scoped database. ADR #7.
pub async fn list_workspace_screens_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    type_key: String,
) -> Result<Vec<WorkspaceScreenDto>, BridgeError> {
    // ungated-ok: the picker's screen list - static layout metadata for the session store
    let session = ctx.resolve_session(session_token)?;
    live_role_id(&Store::new(&*ctx.lock_global().await), &session.user_id)?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let rows = Store::new(&db).list_workspace_type_screens(&type_key)?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Staff-reach gate for a caller-supplied target user (argument-trust
/// residual): workspace-instance membership is staff administration, so
/// the target must sit inside the caller's staff reach — the same
/// `caller_staff_reach` verdict the staff doors enforce. Org-global
/// Owner/Admin callers are unrestricted; a caller with no assignment
/// row is refused fail-closed (the backfill migration gives every real
/// user a row).
async fn authorize_workspace_target_user(
    ctx: &BridgeCtx<'_>,
    session: &kasirmu_core::session::SessionContext,
    target_user_id: &str,
) -> Result<(), BridgeError> {
    let global = ctx.lock_global().await;
    let store = Store::new(&global);
    // Live-account check, as in authorize_remediation_target: the
    // STAFF_READ/UPDATE gates check is_active only, never deleted_at.
    live_role_id(&store, &session.user_id)?;
    let reach = crate::staff::caller_staff_reach(&store, &session.user_id)?;
    if crate::staff::staff_within_reach(&store, &reach, target_user_id)? {
        return Ok(());
    }
    Err(BridgeError::PermissionDenied(
        "target user is outside your staff scope".into(),
    ))
}

/// Replace all instance assignments for a user. Caller permission from session. ADR #7.
pub async fn set_user_workspace_instances_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    user_id: String,
    instance_ids: Vec<String>,
    default_instance_id: Option<String>,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_UPDATE)
        .await?;
    authorize_workspace_target_user(ctx, &session, &user_id).await?;
    // A default outside the assigned set would silently leave the user
    // with no default at all; refuse it by name before touching any row.
    if let Some(default_id) = &default_instance_id
        && !instance_ids.contains(default_id)
    {
        return Err(BridgeError::Invalid(format!(
            "default workspace instance {default_id} is not in the assigned set"
        )));
    }
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    // The assignment rows live in the STORE db (the picker reads them
    // there), but `user_workspace_instances.user_id` references `users`,
    // and the store db's `users` table is empty by design — identity
    // lives in the global db. Without replicating the target user first
    // (the same seam session creation uses), every assignment for a real
    // user died on a raw FOREIGN KEY error. A user the global db does not
    // know is refused by name instead. Global lock before store lock, no
    // await while either is held.
    let global = ctx.lock_global().await;
    let assignment = Store::new(&global).assignment_for_user(&session.user_id)?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let replicated = platform_core::database::identity_sync::ensure_session_user_in_store(
        &global, &db, &user_id,
    )
    .map_err(|e| BridgeError::Internal(format!("replicating assigned user: {e}")))?;
    if !replicated {
        return Err(BridgeError::Invalid(format!("unknown user: {user_id}")));
    }
    drop(global); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let store = Store::new(&db);
    // Validate up front: ghost / out-of-scope refuse before the delete.
    for id in &instance_ids {
        if !require_instance_row_scope(&db, &assignment, &session.store_id, id)? {
            return Err(BridgeError::Invalid(format!(
                "unknown workspace instance: {id}"
            )));
        }
    }
    let ids: Vec<&str> = instance_ids.iter().map(|s| s.as_str()).collect();
    store.set_user_workspace_instances(&user_id, ids, default_instance_id.as_deref())?;
    tracing::info!(user_id = %user_id, count = %instance_ids.len(), "user workspace instance assignments updated (scoped)");
    Ok(())
}

/// Get instance IDs assigned to a user. Permission check from session. ADR #7.
pub async fn get_user_workspace_instances_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    user_id: String,
) -> Result<Vec<String>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_READ)
        .await?;
    authorize_workspace_target_user(ctx, &session, &user_id).await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(Store::new(&db).get_user_workspace_instance_ids(&user_id)?)
}

// ── Original Commands (deprecated for multi-store — ADR #7) ─────────

/// List workspace instances in an explicitly named store for the session user.
///
/// Authenticated replacement for the terminal-management screen's use of the
/// pre-session picker command (which hardcoded `role-owner`), gated on
/// TERMINALS_READ like that screen's sibling doors — the gate re-derives
/// the role from the account row, so a session minted before a demotion
/// cannot ride its cached role_id into the owner bypass below. The
/// caller's `user_location_access` set is enforced before any row is read
/// (gate-debt batch 2 — previously only the assignment filter ran).
pub async fn list_workspaces_for_store_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    store_id: String,
) -> Result<Vec<WorkspaceDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::TERMINALS_READ)
        .await?;
    // The user's assignment lives in the GLOBAL identity DB (ADR #35 D5 / spec
    // 0048) — load it before opening the requested store so the listing can be
    // scope-filtered below.
    // ADR #5: the tenant subscription is also loaded from the GLOBAL DB first
    // (with clock-rollback validation) so this listing applies the same tier
    // entitlement filter as `list_workspaces_scoped` — a Free-tier session must
    // not enumerate tier-disallowed workspace types (e.g. kds) through the
    // terminal-management screen.
    // Everything that needs the GLOBAL db is loaded HERE, before the store
    // connection is opened. `open_store` hands back an
    // `Arc<Mutex<rusqlite::Connection>>`, and `Connection` is not `Sync`, so that
    // `Arc` is not `Send` -- an `async fn` awaited by a `#[tauri::command]` must
    // be `Send`, and holding the Arc across any `.await` breaks it. That is
    // exactly how this function failed to compile once: the read-repair added a
    // second `ctx.lock_global().await` below the store open.
    let (assignment, sub, global_rows, role_id) = {
        let global_db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        let sub = load_subscription(&global_db, false)?;
        require_store_access(&global_db, &session.user_id, &store_id)?;
        let assignment = Store::new(&global_db).assignment_for_user(&session.user_id)?;
        let role_id = live_role_id(&Store::new(&global_db), &session.user_id)?;
        // The read-repair's source rows, fetched while the global db is already
        // locked. Cheap: it is one indexed listing, and it is only USED when the
        // store db turns out to be empty (see below).
        let global_rows = Store::new(&global_db).list_workspaces_with_entitlement(
            &role_id,
            Some(&session.user_id),
            &store_id,
            &sub,
        )?;
        (assignment, sub, global_rows, role_id)
    };
    let conn = ctx
        .db_manager
        .open_store(&store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    // Scoped so the store guard releases before the read-repair below
    // re-locks the same connection.
    let mut rows = {
        let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        Store::new(&db).list_workspaces_with_entitlement(
            &role_id,
            Some(&session.user_id),
            &store_id,
            &sub,
        )?
    };

    // The same read-repair its sibling `list_workspaces` has had all along
    // (O-M77). Without it the terminal-management screen's cross-store picker
    // showed an empty grid in exactly the state the repair exists for: a freshly
    // provisioned terminal whose workspaces live in the GLOBAL `kasir.db` while
    // the store file it just opened is still empty.
    //
    // Repairing does not weaken the entitlement filter: the retained set is
    // what gets returned, and only rows held for THIS user/store are written.
    //
    // NO `.await` here: the store connection is not `Send`, so this block must
    // stay synchronous (see the note above the global-db block).
    // Scope-filter before writing: gate checks session, not named branch.
    let global_rows = in_assignment_scope(global_rows, &assignment, &store_id);
    if rows.is_empty() && !global_rows.is_empty() {
        repair_store_db_from_global_rows(&conn, &global_rows);
        rows = global_rows;
    }
    Ok(in_assignment_scope(rows, &assignment, &store_id))
}

// ── Legacy Commands (backward compatible) ────────────────────────────

/// List all workspace types resolved from a session token. ADR #7.
/// Deliberately NOT entitlement-filtered: this is the type catalogue
/// (key/name/description/icon, no instances), gated on STAFF_READ for the
/// staff screens' name map and assignment editor, which must name and
/// edit scopes for downgraded or not-yet-entitled types. Entitlement is
/// enforced where instances are listed, fetched, created, or entered.
pub async fn list_all_workspaces_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<WorkspaceTypeDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::STAFF_READ)
        .await?;
    // Live-account check: STAFF_READ checks is_active only.
    live_role_id(&Store::new(&*ctx.lock_global().await), &session.user_id)?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db: std::sync::MutexGuard<'_, rusqlite::Connection> = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let rows = Store::new(&db).list_all_workspace_types()?;
    Ok(rows
        .into_iter()
        .map(|r| WorkspaceTypeDto {
            key: r.key,
            name: r.name,
            description: r.description,
            icon: r.icon,
        })
        .collect())
}

// ── Boot Resolution (ADR #4 Phase 3) ────────────────────────────────

/// Verify a device-binding HMAC signature using constant-time comparison.
///
/// Uses `mac.verify_slice()` which internally uses `subtle::ConstantTimeEq`
/// to prevent timing side-channel attacks. The previous implementation
/// used `hex::encode(mac.finalize().into_bytes()) == signature`, which
/// short-circuits on the first differing byte — leaking the position
/// of the mismatch to an attacker.
fn verify_binding_hmac(
    secret: &str,
    terminal_id: &str,
    store_id: &str,
    instance_id: &str,
    hex_signature: &str,
) -> bool {
    let expected_bytes = match hex::decode(hex_signature) {
        Ok(b) => b,
        Err(_) => return false,
    };
    // INVARIANT: HMAC-SHA256 accepts any key length (picker::new_mac
    // records the same proof), so new_from_slice cannot fail here; the
    // dead Err arm it replaces could never run.
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC-SHA256 accepts any key length");
    for part in [terminal_id, ":", store_id, ":", instance_id] {
        mac.update(part.as_bytes());
    }
    mac.verify_slice(&expected_bytes).is_ok()
}

/// The device id boot resolution looks the terminal up by: the
/// caller's id when it names one, else `COMPUTERNAME`, else
/// `HOSTNAME`, else empty (the primary-store path). Every candidate
/// goes through the foundation identity seam's strict-control
/// classifier — the same one the doors that mint the id use — so a
/// blank or control-carrying value is no id at all and must not
/// shadow the next name (a container exporting `COMPUTERNAME=` would
/// otherwise unpin a bound terminal whose `HOSTNAME` names it), and
/// a padded value looks up the trimmed terminal it names. The lookup
/// is injected so the precedence is testable without mutating
/// process env under parallel tests.
fn resolve_boot_device_id(
    device_id: Option<String>,
    lookup: impl Fn(&str) -> Option<String>,
) -> String {
    foundation::identity::trimmed_identity_strict_control(device_id)
        .or_else(|| {
            ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|name| {
                foundation::identity::trimmed_identity_strict_control(lookup(name))
            })
        })
        .unwrap_or_default()
}

/// Resolve the active store and instance from device binding.
///
/// This is called once at boot time (before authentication). It does not use
/// a session token because no user is logged in yet.
pub async fn resolve_boot_store(
    ctx: &BridgeCtx<'_>,
    device_id: Option<String>,
) -> Result<BootResolution, BridgeError> {
    let device_id = resolve_boot_device_id(device_id, |name| std::env::var(name).ok());

    if device_id.is_empty() {
        let primary_id = {
            let db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
            let store = Store::new(&db);
            let primary = store
                .get_primary_location()?
                .ok_or_else(|| BridgeError::Internal("no primary store found".into()))?;
            primary.id
        };
        tracing::info!(
            store_id = %primary_id,
            "boot resolution: no device_id available, using primary store"
        );
        return Ok(BootResolution {
            is_bound: false,
            store_id: primary_id,
            instance_id: None,
        });
    }

    let binding_info: Option<(String, String, String, String)> = {
        let db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        let store = Store::new(&db);
        match store.get_terminal_by_device_id(&device_id)? {
            None => None,
            Some(terminal) => {
                let tid = terminal.id;
                // An errored binding read is NOT "unbound": reading it as
                // absence silently unpinned a bound terminal and booted it
                // into the primary store. Only `Ok(None)` means no binding;
                // every error propagates, matching the `?` on the sibling
                // read directly above.
                match store.get_terminal_binding(&tid) {
                    Ok(binding) => binding.map(|(s, i, sig)| (tid, s, i, sig)),
                    Err(e) => return Err(e.into()),
                }
            }
        }
    };

    if let Some((terminal_id, bound_store_id, bound_instance_id, signature)) = binding_info {
        let signature_valid = {
            // Shared with the binding-write side (`crate::terminals`): one
            // helper means a test can inject a single in-memory keyring into
            // both halves of a write→boot round-trip. Production is still
            // exactly `kasirmu_security::default_keyring()`.
            let keyring = crate::terminals::binding_keyring()?;
            let secret = keyring
                .get_secret(DEVICE_BINDING_KEYRING_NAME)
                .map_err(|e| BridgeError::Internal(format!("keyring read failed: {e}")))?;

            match secret {
                Some(secret) => verify_binding_hmac(
                    &secret,
                    &terminal_id,
                    &bound_store_id,
                    &bound_instance_id,
                    &signature,
                ),
                None => false,
            }
        };

        if !signature_valid {
            tracing::warn!(
                terminal_id = %terminal_id,
                bound_store_id = %bound_store_id,
                "device binding HMAC validation failed — falling back to primary store"
            );
        } else {
            let instance_exists = {
                let db_arc = ctx
                    .db_manager
                    .open_store(&bound_store_id)
                    .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
                let db = db_arc
                    .lock()
                    .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
                let store = Store::new(&db);
                // `QueryReturnedNoRows`, or a row belonging to another
                // store (foreign row in this file, as the get door
                // refuses), is the documented primary-store fallback.
                // Any OTHER read failure means the bound store could
                // not be read at all; collapsing it into "not found"
                // would silently re-pin the device, so it must refuse.
                match store.get_workspace_instance(&bound_instance_id, None) {
                    Ok(dto) => dto.store_id == bound_store_id,
                    Err(kasirmu_core::CoreError::Db(rusqlite::Error::QueryReturnedNoRows)) => false,
                    Err(e) => return Err(e.into()),
                }
            };

            if !instance_exists {
                tracing::warn!(
                    terminal_id = %terminal_id,
                    bound_store_id = %bound_store_id,
                    bound_instance_id = %bound_instance_id,
                    "bound instance not found or not active — falling back to primary store"
                );
            } else {
                tracing::info!(
                    terminal_id = %terminal_id,
                    store_id = %bound_store_id,
                    instance_id = %bound_instance_id,
                    "device binding resolved — auto-booting into bound workspace"
                );
                return Ok(BootResolution {
                    is_bound: true,
                    store_id: bound_store_id,
                    instance_id: Some(bound_instance_id),
                });
            }
        }
    }

    let primary_id = {
        let db: tokio::sync::MutexGuard<'_, rusqlite::Connection> = ctx.lock_global().await;
        let store = Store::new(&db);
        let primary = store
            .get_primary_location()?
            .ok_or_else(|| BridgeError::Internal("no primary store found".into()))?;
        primary.id
    };

    tracing::info!(
        store_id = %primary_id,
        "boot resolution fell back to primary store"
    );
    Ok(BootResolution {
        is_bound: false,
        store_id: primary_id,
        instance_id: None,
    })
}

#[cfg(test)]
#[path = "workspaces_tests.rs"]
mod workspaces_tests;
