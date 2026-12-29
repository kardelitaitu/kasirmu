use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_roles(conn: &Connection) {
    store(conn).seed_default_roles().unwrap();
}

fn seed_users(conn: &Connection) {
    store(conn).seed_default_roles().unwrap();
    // role-lite: a narrow custom role (sales:view only) standing in for
    // the retired cashier role � the gate tests below pin its LIMITED
    // grants (view yes, void no), which role-staff no longer provides.
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-1', 'alice',   'hash_alice',   'Alice',   'role-lite',   1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('user-2', 'bob',     'hash_bob',     'Bob',     'role-owner',  1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('user-3', 'carol',   'hash_carol',   'Carol',   'role-lite',   0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();
}

#[test]
fn seed_default_roles_resyncs_stale_builtin_role_permissions() {
    let conn = fresh();
    // Simulate a pre-existing database whose role-staff row still carries
    // the old, too-permissive grant list (folded cashier/kitchen era).
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-staff', 'Staff', 'stale', '["sales:process","sales:void","products:create"]',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    store(&conn).seed_default_roles().unwrap();
    let role = store(&conn)
        .get_role("role-staff")
        .unwrap()
        .expect("role-staff row must exist");
    // Converged to the preset: checkout-only, stale grants gone.
    assert!(!role.permissions.contains("sales:void"));
    assert!(!role.permissions.contains("products:create"));
    assert!(role.permissions.contains("sales:process"));
    assert!(role.permissions.contains("payments:cash"));
    // The gate enforces the converged grants.
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-s', 'sam', 'h', 'Sam', 'role-staff', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    assert!(
        store(&conn)
            .require_permission("user-s", "sales:process")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-s", "sales:void")
            .is_err()
    );
}

// ── Authorization gate (0047) ──────────────────────────────────

#[test]
fn gate_denies_unregistered_permission_even_for_owner() {
    let conn = fresh();
    seed_users(&conn);
    // bob is role-owner with the global `"*"` grant — a typo'd or
    // future key must STILL deny: unregistered means deny-by-default.
    let err = store(&conn)
        .require_permission("user-2", "sales:typo")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn gate_allows_registered_permission_for_owner() {
    let conn = fresh();
    seed_users(&conn);
    // The global `*` grant covers every registered key.
    assert!(
        store(&conn)
            .require_permission("user-2", "sales:void")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-2", "settings:edit")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-2", "kds:update")
            .is_ok()
    );
}

#[test]
fn gate_denies_unknown_user() {
    let conn = fresh();
    seed_users(&conn);
    let err = store(&conn)
        .require_permission("no-such-user", "sales:view")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn gate_denies_inactive_user() {
    let conn = fresh();
    seed_users(&conn);
    let err = store(&conn)
        .require_permission("user-3", "sales:view")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn gate_denies_trashed_but_active_user() {
    let conn = fresh();
    seed_users(&conn);
    // Positive control: alice (active, role-lite) holds sales:view.
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:view")
            .is_ok()
    );
    // The trash normally requires deactivation first, so this row state
    // arrives only via a crafted write or a sync-applied tombstone — but
    // the gate must not read `is_active` alone and keep granting a holder
    // every roster and login lookup already treats as gone.
    conn.execute(
        "UPDATE users SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'user-1'",
        [],
    )
    .unwrap();
    assert!(
        store(&conn).get_user("user-1").unwrap().unwrap().is_active,
        "fixture: the trashed row is still flagged active"
    );
    let err = store(&conn)
        .require_permission("user-1", "sales:view")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
    // The scoped sibling funnels through the same authorize_with seam.
    let err = store(&conn)
        .require_permission_scoped("user-1", "sales:view", None, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn gate_denies_holder_whose_role_is_trashed() {
    let conn = fresh();
    seed_users(&conn);
    // Positive control: alice (live holder, live role-lite) holds sales:view.
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:view")
            .is_ok()
    );
    // soft_delete_role refuses a referenced role, so a trashed-but-held
    // role arrives only via a crafted write or a sync-applied tombstone.
    // The ruling: a trashed role grants nothing, exactly as a missing one.
    conn.execute(
        "UPDATE roles SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    assert!(
        store(&conn).get_role("role-lite").unwrap().is_some(),
        "fixture: get_role still renders the trashed row for the trash UI"
    );
    let err = store(&conn)
        .require_permission("user-1", "sales:view")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
    // The scoped sibling funnels through the same authorize_with seam.
    let err = store(&conn)
        .require_permission_scoped("user-1", "sales:view", None, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
    // Restoring the role restores the grant: the holder was never touched.
    conn.execute(
        "UPDATE roles SET deleted_at = NULL WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:view")
            .is_ok()
    );
}

#[test]
fn gate_denies_assignment_role_trashed_even_when_row_role_live() {
    let conn = fresh();
    seed_users(&conn);
    // Assignment-first resolution: alice's row names live role-lite, her
    // assignment names role-staff. Trashing the ASSIGNMENT role must deny
    // even though the fallback row role is live and granting.
    conn.execute(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
         VALUES ('user-1', 'role-staff', 'global', 'all', 'all')",
        [],
    )
    .unwrap();
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:process")
            .is_ok(),
        "positive control: assignment role grants before the trash"
    );
    conn.execute(
        "UPDATE roles SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'role-staff'",
        [],
    )
    .unwrap();
    let err = store(&conn)
        .require_permission("user-1", "sales:process")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
    // No fallback to the live row role either: resolution picked the
    // assignment role, and that role grants nothing while trashed.
    let err = store(&conn)
        .require_permission("user-1", "sales:view")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn role_is_live_requires_existing_untrashed_row() {
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    assert!(s.role_is_live("role-lite").unwrap(), "role-lite is live");
    assert!(!s.role_is_live("nope").unwrap(), "unknown is not live");
    conn.execute(
        "UPDATE roles SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    assert!(
        !s.role_is_live("role-lite").unwrap(),
        "a trashed role is not live"
    );
    assert!(
        s.get_live_role("role-lite").unwrap().is_none(),
        "the live read hides the trashed row get_role still renders"
    );
}

#[test]
fn is_active_owner_false_when_owner_role_trashed() {
    let conn = fresh();
    seed_users(&conn);
    assert!(store(&conn).is_active_owner("user-2").unwrap(), "bob live");
    conn.execute(
        "UPDATE roles SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    assert!(
        !store(&conn).is_active_owner("user-2").unwrap(),
        "a trashed owner role grants no owner door"
    );
    let err = store(&conn)
        .require_permission("user-2", "sales:void")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::PermissionDenied(_)),
        "the global wildcard grants nothing from the trash: {err:?}"
    );
}

#[test]
fn seed_default_roles_untrashes_preset_roles() {
    let conn = fresh();
    seed_roles(&conn);
    // A preset role cannot be trashed through the authoring door, so this
    // state is crafted/sync-applied. The seeder owns preset rows outright:
    // re-syncing one must also take it out of the trash, or the ruling
    // above bricks every holder of that preset with no in-app recovery
    // (the restore door itself sits behind a permission the trashed
    // owner role no longer grants).
    conn.execute(
        "UPDATE roles SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    store(&conn).seed_default_roles().unwrap();
    assert!(
        store(&conn).role_is_live("role-owner").unwrap(),
        "seeding un-trashes the preset it owns"
    );
}

#[test]
fn gate_denies_user_with_unresolvable_role() {
    let conn = fresh();
    seed_roles(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-ghost', 'ghost', 'h', 'Ghost', 'role-staff', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // The role row disappears out from under the user. FK enforcement
    // normally prevents this, but defense-in-depth demands the gate fail
    // closed even when it happens (FKs off, partial migration, tampered
    // DB) — so the test simulates it with FK enforcement off.
    conn.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM roles WHERE id = 'role-staff';")
        .unwrap();
    // Fail-closed: an unresolvable role is a denial, not an internal error.
    let err = store(&conn)
        .require_permission("user-ghost", "sales:view")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn gate_denies_permission_not_granted_to_role() {
    let conn = fresh();
    seed_users(&conn);
    // alice is cashier: has sales:view but not sales:void.
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:view")
            .is_ok()
    );
    let err = store(&conn)
        .require_permission("user-1", "sales:void")
        .unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied(_)), "got {err:?}");
}

#[test]
fn gate_resolves_wildcard_grants_via_registry() {
    let conn = fresh();
    seed_roles(&conn);
    store(&conn)
        .create_role("role-wild", "Wild", "tables wildcard", "[\"tables:*\"]")
        .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-op', 'op', 'h', 'Op', 'role-wild', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // tables:* has no sensitive keys, so the wildcard is a valid grant
    // and the gate resolves every operational tables action through it.
    assert!(
        store(&conn)
            .require_permission("user-op", "tables:assign")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-op", "tables:close")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-op", "sales:view")
            .is_err()
    );
}

#[test]
fn gate_resolves_sensitive_keys_only_by_explicit_grant() {
    let conn = fresh();
    seed_roles(&conn);
    // Explicit sensitive grant passes; a role without it is denied.
    store(&conn)
        .create_role("role-v", "Void", "explicit void", "[\"sales:void\"]")
        .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-v', 'v', 'h', 'V', 'role-v', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    assert!(
        store(&conn)
            .require_permission("user-v", "sales:void")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-v", "sales:refund")
            .is_err()
    );
}

// ── Assignment-aware gate (0048 cycle 2) ──────────────────────────

/// Seed a user whose legacy `role_id` and assignment role disagree, so
/// the tests prove the gate resolves through the ASSIGNMENT.
fn seed_assigned_user(conn: &rusqlite::Connection, user_id: &str, role_id: &str) {
    seed_roles(conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?2, 'h', ?3, ?4, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![user_id, user_id, user_id, role_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
         VALUES (?1, 'role-staff', 'global', 'all', 'all')",
        params![user_id],
    )
    .unwrap();
}

#[test]
fn gate_resolves_role_through_assignment_not_role_id() {
    let conn = fresh();
    // Legacy column says role-manager; the assignment says role-staff.
    // role-manager grants settings:edit; role-staff does NOT — so the
    // denial proves the gate authorized through the ASSIGNMENT.
    seed_assigned_user(&conn, "user-a", "role-manager");
    let store = store(&conn);
    // Staff keeps checkout operations via the assignment.
    assert!(store.require_permission("user-a", "sales:process").is_ok());
    assert!(
        store.require_permission("user-a", "sales:void").is_err(),
        "assignment role (role-staff) is checkout-only — no sales:void"
    );
    assert!(
        store.require_permission("user-a", "settings:edit").is_err(),
        "assignment role (role-staff) must win over the legacy role_id (role-manager)"
    );
}

#[test]
fn gate_falls_back_to_role_id_when_no_assignment() {
    let conn = fresh();
    seed_users(&conn);
    // alice (cashier) has no assignment row — legacy fallback applies.
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:view")
            .is_ok()
    );
    assert!(
        store(&conn)
            .require_permission("user-1", "sales:void")
            .is_err()
    );
}

#[test]
fn gate_scoped_denies_workspace_out_of_scope() {
    let conn = fresh();
    seed_roles(&conn);
    // scoped to the kds workspace only.
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-k', 'k', 'h', 'K', 'role-staff', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
             VALUES ('user-k', 'role-staff', 'scoped', 'all', 'list');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key)
             VALUES ('user-k', 'kds');",
    )
    .unwrap();
    let store = store(&conn);
    // In the kds workspace the grant holds; anywhere else it denies.
    assert!(
        store
            .require_permission_scoped("user-k", "sales:view", None, Some("kds"))
            .is_ok()
    );
    assert!(
        store
            .require_permission_scoped("user-k", "sales:view", None, Some("retail-pos"))
            .is_err()
    );
    assert!(
        store
            .require_permission_scoped("user-k", "sales:view", None, None)
            .is_err()
    );
}

#[test]
fn gate_scoped_denies_branch_out_of_scope() {
    let conn = fresh();
    seed_roles(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-b', 'b', 'h', 'B', 'role-staff', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
             VALUES ('user-b', 'role-staff', 'scoped', 'list', 'all');
         INSERT INTO assignment_branches (assignment_user_id, branch_id)
             VALUES ('user-b', 'store-a');",
    )
    .unwrap();
    let store = store(&conn);
    assert!(
        store
            .require_permission_scoped("user-b", "sales:view", Some("store-a"), None)
            .is_ok()
    );
    assert!(
        store
            .require_permission_scoped("user-b", "sales:view", Some("store-b"), None)
            .is_err()
    );
}

#[test]
fn gate_scoped_global_assignment_ignores_scope() {
    let conn = fresh();
    seed_assigned_user(&conn, "user-g", "role-staff");
    let store = store(&conn);
    // Global assignment: scope context is ignored, like the plain gate.
    assert!(
        store
            .require_permission_scoped("user-g", "sales:view", None, Some("retail-pos"))
            .is_ok()
    );
    assert!(
        store
            .require_permission_scoped("user-g", "sales:view", Some("store-z"), None)
            .is_ok()
    );
}

#[test]
fn gate_scoped_legacy_user_without_assignment_has_no_scope_restriction() {
    let conn = fresh();
    seed_users(&conn);
    // user-1 (cashier) predates assignments — scope is not evaluated.
    assert!(
        store(&conn)
            .require_permission_scoped("user-1", "sales:view", None, Some("retail-pos"))
            .is_ok()
    );
}

#[test]
fn create_user_writes_default_global_assignment() {
    let conn = fresh();
    seed_roles(&conn);
    let store = store(&conn);
    let user = store
        .create_user("newbie", "hash", "Newbie", "role-staff")
        .unwrap();
    let a = store
        .assignment_for_user(&user.id)
        .unwrap()
        .expect("create_user must write an assignment");
    assert_eq!(a.role_id, "role-staff");
    assert_eq!(a.scope_mode, crate::db::assignments::ScopeMode::Global);
}

#[test]
fn update_user_syncs_assignment_role() {
    let conn = fresh();
    seed_roles(&conn);
    let store = store(&conn);
    let user = store
        .create_user("switcher", "hash", "Switcher", "role-staff")
        .unwrap();
    store
        .update_user(&user.id, "switcher", "Switcher", "role-manager", true)
        .unwrap();
    let a = store.assignment_for_user(&user.id).unwrap().unwrap();
    assert_eq!(
        a.role_id, "role-manager",
        "assignment role must follow the update"
    );
}

// ── Role CRUD ───────────────────────────────────────────────────

#[test]
fn list_roles_empty_db() {
    let conn = fresh();
    let roles = store(&conn).list_roles().unwrap();
    assert!(roles.is_empty());
}

#[test]
fn list_roles_seeded() {
    let conn = fresh();
    seed_roles(&conn);
    let roles = store(&conn).list_roles().unwrap();
    assert_eq!(roles.len(), 6);
    // Ordered by name: admin, auditor, custom, manager, owner, staff.
    assert_eq!(roles[0].name, "Admin");
    assert_eq!(roles[0].id, "role-admin");
    assert_eq!(roles[1].name, "Auditor");
    assert_eq!(roles[1].id, "role-auditor");
    assert_eq!(roles[2].name, "Custom");
    assert_eq!(roles[2].id, "role-custom");
    assert_eq!(roles[2].permissions, "[]");
    assert_eq!(roles[3].name, "Manager");
    assert_eq!(roles[3].id, "role-manager");
    assert_eq!(roles[4].name, "Owner");
    assert_eq!(roles[4].id, "role-owner");
    assert_eq!(roles[5].name, "Staff");
    assert_eq!(roles[5].id, "role-staff");
    assert!(!roles[5].permissions.contains("settings:read"));
    assert!(!roles[5].permissions.contains("settings:edit"));
}

#[test]
fn get_role_found() {
    let conn = fresh();
    seed_roles(&conn);
    let r = store(&conn).get_role("role-owner").unwrap().unwrap();
    assert_eq!(r.name, "Owner");
    assert_eq!(r.permissions, "[\"*\"]");
}

#[test]
fn get_role_not_found() {
    let conn = fresh();
    let r = store(&conn).get_role("nope").unwrap();
    assert!(r.is_none());
}

// ── User CRUD ───────────────────────────────────────────────────

#[test]
fn list_users_empty_db() {
    let conn = fresh();
    let users = store(&conn).list_users().unwrap();
    assert!(users.is_empty());
}

#[test]
fn list_users_returns_all() {
    let conn = fresh();
    seed_users(&conn);
    let users = store(&conn).list_users().unwrap();
    assert_eq!(users.len(), 3);
    // Ordered by display_name: Alice, Bob, Carol.
    assert_eq!(users[0].username, "alice");
    assert_eq!(users[1].username, "bob");
    assert_eq!(users[2].username, "carol");
}

#[test]
fn get_user_found() {
    let conn = fresh();
    seed_users(&conn);
    let u = store(&conn).get_user("user-1").unwrap().unwrap();
    assert_eq!(u.username, "alice");
    assert_eq!(u.display_name, "Alice");
    assert_eq!(u.role_id, "role-lite");
    assert!(u.is_active);
}

#[test]
fn get_user_not_found() {
    let conn = fresh();
    let u = store(&conn).get_user("nope").unwrap();
    assert!(u.is_none());
}

// ── Staff quota enforcement (C1.1) ───────────────────────────────

#[test]
fn count_staff_users_excludes_owner_and_inactive() {
    let conn = fresh();
    seed_users(&conn);
    // alice (active, role-lite) counts; bob (role-owner) and
    // carol (inactive) do not.
    assert_eq!(store(&conn).count_staff_users().unwrap(), 1);
}

#[test]
fn counts_exclude_trashed_but_active_users() {
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    assert_eq!(s.count_staff_users().unwrap(), 1, "alice counts live");
    assert_eq!(s.count_active_owners().unwrap(), 1, "bob counts live");
    // Trash both rows while they are still flagged active (crafted/sync
    // state): neither the quota census nor last-owner protection may
    // keep counting a holder the trash has taken.
    conn.execute_batch(
        "UPDATE users SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id IN ('user-1', 'user-2');",
    )
    .unwrap();
    assert_eq!(
        s.count_staff_users().unwrap(),
        0,
        "a trashed-but-active staff row consumes no quota slot"
    );
    assert_eq!(
        s.count_active_owners().unwrap(),
        0,
        "a trashed-but-active owner row is not a live last owner"
    );
    // The quota gate reads the same census: Free (1 staff) has headroom.
    assert!(s.enforce_staff_quota(&SubscriptionTier::Free).is_ok());
}

#[test]
fn staff_quota_vetoes_ignore_trashed_but_active_users() {
    // The in-transaction vetoes carry their own literal count; each must
    // use the live predicate too, or the veto refuses rows the gate that
    // armed it does not measure.
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    conn.execute(
        "UPDATE users SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'user-1'",
        [],
    )
    .unwrap();
    // Create veto: Free allows 1 live staff; the trashed alice must not
    // make the first live hire look like the second.
    s.arm_creation_quota(QuotaDimension::Staff, SubscriptionTier::Free);
    s.create_user("dave", "hash", "Dave", "role-lite")
        .expect("first live staff hire fits Free despite the trashed row");
    assert_eq!(s.count_staff_users().unwrap(), 1);
    // Update veto: deactivate dave, then reactivate carol under an armed
    // Free cap — live count goes 0 -> 1 and fits; counting the trashed
    // alice would read 2 and refuse.
    let dave = s.get_user_by_username("dave").unwrap().unwrap();
    s.update_user(&dave.id, "dave", "Dave", "role-lite", false)
        .unwrap();
    assert_eq!(s.count_staff_users().unwrap(), 0);
    let tx = conn.unchecked_transaction().unwrap();
    let in_tx = Store::new(&tx);
    in_tx.arm_creation_quota(QuotaDimension::Staff, SubscriptionTier::Free);
    in_tx
        .update_user_in_tx("user-3", "carol", "Carol", "role-lite", true)
        .expect("reactivation to one live staff fits Free despite the trashed row");
    tx.commit().unwrap();
    assert_eq!(s.count_staff_users().unwrap(), 1);
}

#[test]
fn test_staff_quota_enforcement() {
    let conn = fresh();
    seed_users(&conn); // 1 active staff (alice)
    let s = store(&conn);

    // Free allows 1 staff — alice already fills it, so another is blocked.
    let err = s.enforce_staff_quota(&SubscriptionTier::Free).unwrap_err();
    assert!(err.to_string().contains("allows maximum 1 staff users"));
    assert!(err.to_string().contains("Free"));

    // Plus (5) / Pro (20) have headroom at current=1.
    assert!(s.enforce_staff_quota(&SubscriptionTier::Plus).is_ok());
    assert!(s.enforce_staff_quota(&SubscriptionTier::Pro).is_ok());

    // Unlimited tiers always pass.
    assert!(s.enforce_staff_quota(&SubscriptionTier::Premium).is_ok());
    assert!(s.enforce_staff_quota(&SubscriptionTier::Enterprise).is_ok());
}

#[test]
fn test_staff_quota_enforcement_blocks_at_limit() {
    let conn = fresh();
    seed_users(&conn); // 1 active staff (alice)
    let s = store(&conn);

    // Fill Plus to its cap (5): add 4 more active non-owner users.
    for i in 0..4 {
        s.create_user(
            &format!("extra{i}"),
            "hash",
            &format!("Extra {i}"),
            "role-staff",
        )
        .unwrap();
    }
    assert_eq!(s.count_staff_users().unwrap(), 5);

    // At the cap, the next creation is blocked.
    let err = s.enforce_staff_quota(&SubscriptionTier::Plus).unwrap_err();
    assert!(err.to_string().contains("allows maximum 5 staff users"));

    // Pro (20) still has headroom.
    assert!(s.enforce_staff_quota(&SubscriptionTier::Pro).is_ok());
}

#[test]
fn test_staff_quota_owner_does_not_consume_slot() {
    let conn = fresh();
    let s = store(&conn);
    seed_roles(&conn);
    // A store with only the owner (role-owner) has 0 staff — Free passes.
    s.create_user("owner", "hash", "Owner", "role-owner")
        .unwrap();
    assert_eq!(s.count_staff_users().unwrap(), 0);
    assert!(s.enforce_staff_quota(&SubscriptionTier::Free).is_ok());
}

#[test]
fn get_user_by_username_found() {
    let conn = fresh();
    seed_users(&conn);
    let u = store(&conn).get_user_by_username("bob").unwrap().unwrap();
    assert_eq!(u.id, "user-2");
    assert_eq!(u.display_name, "Bob");
}

#[test]
fn get_user_by_username_not_found() {
    let conn = fresh();
    let u = store(&conn).get_user_by_username("nobody").unwrap();
    assert!(u.is_none());
}

#[test]
fn get_user_inactive_user() {
    let conn = fresh();
    seed_users(&conn);
    let u = store(&conn).get_user("user-3").unwrap().unwrap();
    assert_eq!(u.username, "carol");
    assert!(!u.is_active);
}

#[test]
fn create_user_minimal() {
    let conn = fresh();
    seed_roles(&conn);
    let u = store(&conn)
        .create_user("diana", "hash_diana", "Diana", "role-staff")
        .unwrap();
    assert_eq!(u.username, "diana");
    assert_eq!(u.display_name, "Diana");
    assert_eq!(u.role_id, "role-staff");
    assert!(u.is_active);
    assert!(!u.id.is_empty());
}

#[test]
fn create_user_empty_username() {
    let conn = fresh();
    seed_roles(&conn);
    let err = store(&conn)
        .create_user("", "hash", "Diana", "role-staff")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "username"));
}

/// The username length limit counts CHARACTERS, not UTF-8 bytes.
///
/// WHY THIS EXISTS. The refusal message has always read "must not exceed 100
/// characters", but the check and the number it reported both used the byte length.
/// MEASURED at the commit that wrote this note, against the population THEN (the file
/// has grown since, so read 96 as history): swapping the check to a character count left all 96 tests in this file
/// GREEN, so the unit was never pinned. The visible failure is self-contradicting: a
/// 100-character accented username was refused with a message saying it exceeded 100
/// characters and reporting 200.
///
/// Both sides of the boundary are asserted, because a limit that rejected everything
/// would satisfy the refusal alone.
#[test]
fn create_user_measures_the_username_in_characters_not_bytes() {
    let conn = fresh();
    seed_roles(&conn);
    let s = store(&conn);

    // 100 multi-byte characters is AT the limit: 200 bytes, 100 chars. Must pass.
    let at_limit = "\u{00E9}".repeat(100);
    assert_eq!(at_limit.chars().count(), 100);
    assert_eq!(
        at_limit.len(),
        200,
        "the fixture must be multi-byte or it proves nothing"
    );
    s.create_user(&at_limit, "hash", "E", "role-staff")
        .expect("100 characters is within the limit whatever its byte width");

    // 101 characters is over it, and the message must report the CHARACTER count.
    let over = "\u{00E9}".repeat(101);
    let err = s.create_user(&over, "hash", "E", "role-staff").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "username");
            let expected = "101";
            assert!(
                message.contains(expected),
                "the refusal must report the CHARACTER count (101); a byte count would be 202. got: {message}"
            );
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
}

/// The display-name limit counts characters too, with the same reasoning.
#[test]
fn create_user_measures_the_display_name_in_characters_not_bytes() {
    let conn = fresh();
    seed_roles(&conn);
    let s = store(&conn);

    let at_limit = "\u{00E9}".repeat(255);
    assert_eq!(at_limit.len(), 510, "multi-byte fixture");
    s.create_user("diana", "hash", &at_limit, "role-staff")
        .expect("255 characters is within the display-name limit");
}

#[test]
fn create_user_empty_display_name() {
    let conn = fresh();
    seed_roles(&conn);
    let err = store(&conn)
        .create_user("diana", "hash", "   ", "role-staff")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "display_name"));
}

#[test]
fn create_user_duplicate_username() {
    let conn = fresh();
    seed_users(&conn);
    let err = store(&conn)
        .create_user("alice", "hash2", "Alice 2", "role-owner")
        .unwrap_err();
    assert!(matches!(err, CoreError::Conflict { .. }));
}

#[test]
fn update_user_basic() {
    let conn = fresh();
    seed_users(&conn);
    let updated = store(&conn)
        .update_user("user-1", "alice_new", "Alice Updated", "role-owner", true)
        .unwrap();
    assert_eq!(updated.username, "alice_new");
    assert_eq!(updated.display_name, "Alice Updated");
    assert_eq!(updated.role_id, "role-owner");
    assert!(updated.is_active);
    assert!(updated.updated_at.as_str() > "2025-01-01");
}

#[test]
fn update_user_deactivate() {
    let conn = fresh();
    seed_users(&conn);
    let updated = store(&conn)
        .update_user("user-1", "alice", "Alice", "role-staff", false)
        .unwrap();
    assert!(!updated.is_active);
}

#[test]
fn update_user_not_found() {
    let conn = fresh();
    // Seed roles so the G-2 role guard passes and the test exercises the
    // user-not-found path it exists for (a fresh DB has no role-owner).
    seed_roles(&conn);
    let err = store(&conn)
        .update_user("nope", "u", "U", "role-owner", true)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn update_user_empty_display_name() {
    let conn = fresh();
    seed_users(&conn);
    let err = store(&conn)
        .update_user("user-1", "alice", "", "role-staff", true)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "display_name"));
}

// ── Trash: soft delete, restore, and the retention purge ─────────

/// Satisfy the delete policy: only a deactivated member may be trashed.
fn deactivate(conn: &rusqlite::Connection, id: &str) {
    conn.execute("UPDATE users SET is_active = 0 WHERE id = ?1", params![id])
        .unwrap();
}

/// C65: a failure AFTER the trash UPDATE must leave nothing committed.
///
/// **This test exists because the obvious one does not discriminate.** A
/// `joins_a_caller_transaction` case was written first and it PASSED WITH THE WRAP
/// REMOVED — because rusqlite's `Connection::execute` writes into whatever
/// transaction the connection already holds, so on the caller-owned path the
/// wrapper's `is_autocommit()` branch is false and a bare write behaves identically.
/// That is exactly the "no-op wrap a future reader treats as a guarantee" C65 warns
/// about, and it is why the assertion below targets the AUTOCOMMIT path instead:
/// that is the only path where the wrapper changes the observable outcome.
///
/// The forcing function is the markers table: `persist_over_quota_markers` DELETEs
/// and re-INSERTs it after the UPDATE, so dropping that table makes step 2 fail with
/// step 1 already done. Discriminating because the assertion is on the row that the
/// FIRST statement wrote: with the wrap it is rolled back; without it, the
/// autocommitted UPDATE survives and the member is left in a half-deleted state.
#[test]
fn soft_delete_user_rolls_back_the_update_when_the_marker_refresh_fails() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");

    // Force step 2 to fail after step 1 has written.
    conn.execute_batch("DROP TABLE over_quota_markers").unwrap();

    let result = store(&conn).soft_delete_user("user-3");
    assert!(
        result.is_err(),
        "the marker refresh cannot succeed without its table"
    );

    let deleted_at: Option<String> = conn
        .query_row(
            "SELECT deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        deleted_at.is_none(),
        "a failed delete must leave the member out of the trash -- with no wrap the \
         autocommitted UPDATE survives and the row is half-deleted"
    );
}

#[test]
fn soft_delete_user_accepts_an_open_transaction_without_nesting() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&tx).soft_delete_user("user-3").unwrap();
    let inside: Option<String> = tx
        .query_row(
            "SELECT deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        inside.is_some(),
        "the delete must be visible inside the caller's transaction"
    );
    tx.rollback().unwrap();

    let after: Option<String> = conn
        .query_row(
            "SELECT deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        after.is_none(),
        "a rolled-back caller must leave the member out of the trash"
    );
}

#[test]
fn soft_delete_refuses_an_active_member() {
    let conn = fresh();
    seed_users(&conn);
    // user-1 (alice) is the ACTIVE seed row; user-3 (carol) ships inactive,
    // which is the state the delete policy asks for.
    let err = store(&conn).soft_delete_user("user-1").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "is_active"),
        "an active member has to be deactivated before it can be deleted"
    );
}

#[test]
fn soft_delete_hides_the_member_from_the_roster_and_from_login() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    let username: String = conn
        .query_row("SELECT username FROM users WHERE id = 'user-3'", [], |r| {
            r.get(0)
        })
        .unwrap();

    store(&conn).soft_delete_user("user-3").unwrap();

    assert!(
        store(&conn)
            .list_users()
            .unwrap()
            .iter()
            .all(|u| u.id != "user-3")
    );
    // The login lookup is the half that matters: the row survives the trash,
    // so this filter is the only thing standing between a deleted account and
    // a successful login.
    assert!(
        store(&conn)
            .get_user_by_username(&username)
            .unwrap()
            .is_none()
    );
    // The row itself survives — that is what history needs.
    assert!(store(&conn).get_user("user-3").unwrap().is_some());
}

#[test]
fn a_trashed_member_is_not_editable() {
    // Without the `deleted_at IS NULL` guard on the update, a crafted call could set
    // is_active = 1 on a trashed row — an ACTIVE account that both the login path and
    // the roster filter out, so nobody could see it and nobody could revoke it.
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();

    let err = store(&conn)
        .update_user("user-3", "carol", "Carol", "role-staff", true)
        .expect_err("a trashed member must not be editable");
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "user"),
        "expected the row to be treated as gone, got {err:?}"
    );
    // And nothing moved: the member is still inactive and still in the trash.
    let (is_active, deleted): (bool, Option<String>) = conn
        .query_row(
            "SELECT is_active, deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(
        !is_active,
        "the refused update must not have activated the row"
    );
    assert!(deleted.is_some(), "nor taken it out of the trash");
}
#[test]
fn soft_delete_is_refused_twice() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();
    // A second delete must not silently restart the retention clock.
    let err = store(&conn).soft_delete_user("user-3").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "deleted_at"));
}

#[test]
fn update_user_tx_veto_closes_the_reactivation_door() {
    // C1.1 / W7-B, the INACTIVE -> ACTIVE half of the staff cap. `create_user`
    // vetoes an insert that pushed the count over the tier's limit; a
    // reactivation adds exactly the same active row to exactly the same count,
    // so it walks the same veto. The sequence below is the bypass: every
    // individual step is allowed (deactivating frees the slot, creating fills
    // it), and only the reactivation is the over-cap write.
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    // Free allows 1 active staff user; seed_users ships alice active and carol
    // inactive, so deactivating alice takes the count to 0.
    deactivate(&conn, "user-1");
    assert_eq!(s.count_staff_users().unwrap(), 0);
    // The freed slot is genuinely creatable — this is not a fixture artifact.
    s.create_user("bob2", "hash", "Bob Two", "role-lite")
        .unwrap();
    assert_eq!(s.count_staff_users().unwrap(), 1);

    // Now the reactivation, driven the way BOTH shells drive it: arm the
    // dimension on the Store that holds the transaction, then write in-tx.
    let tx = conn.unchecked_transaction().unwrap();
    let in_tx = Store::new(&tx);
    in_tx.arm_creation_quota(QuotaDimension::Staff, SubscriptionTier::Free);
    let err = in_tx
        .update_user_in_tx("user-1", "alice", "Alice", "role-lite", true)
        .expect_err("reactivating on a full Free plan must be refused");
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "expected the same error create returns, got {err:?}"
    );
    // The caller owns the transaction, so its `?` unwind is what rolls the
    // UPDATE back — the row must not have been activated by the refused call.
    tx.rollback().unwrap();
    assert_eq!(
        s.count_staff_users().unwrap(),
        1,
        "the over-cap reactivation must not persist"
    );
    assert!(!s.get_user("user-1").unwrap().unwrap().is_active);
}

#[test]
fn update_user_tx_veto_allows_headroom_deactivation_and_unarmed_updates() {
    // The veto's contract, mirroring `create_user_tx_veto_closes_limit_race`:
    // when the dimension is ARMED the count after the write must fit the cap;
    // when it is not armed the path is the legacy un-gated one. Whether a
    // given update is the transition that arms it is the COMMAND layer's
    // decision (see `scoped_update_staff_reactivation_*` in kasirmu-bridge and
    // the tablet's own copy) — that is what keeps a plan at its cap from
    // refusing ordinary edits, and it cannot be asserted from here because the
    // core writer cannot tell an edit from a reactivation by looking at the
    // post-state count alone.
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);

    // (a) Reactivating with headroom succeeds: Plus allows 5, the count is 1.
    let tx = conn.unchecked_transaction().unwrap();
    let in_tx = Store::new(&tx);
    in_tx.arm_creation_quota(QuotaDimension::Staff, SubscriptionTier::Plus);
    in_tx
        .update_user_in_tx("user-3", "carol", "Carol", "role-lite", true)
        .expect("reactivating under the cap must succeed");
    tx.commit().unwrap();
    assert_eq!(s.count_staff_users().unwrap(), 2);

    // (b) A DEACTIVATION that brings an over-cap tenant back to the cap is
    // allowed even when armed — it shrinks the counted set.
    let tx = conn.unchecked_transaction().unwrap();
    let in_tx = Store::new(&tx);
    in_tx.arm_creation_quota(QuotaDimension::Staff, SubscriptionTier::Free);
    in_tx
        .update_user_in_tx("user-1", "alice", "Alice", "role-lite", false)
        .expect("deactivating must not be refused at the cap");
    tx.commit().unwrap();
    assert_eq!(s.count_staff_users().unwrap(), 1);
    assert!(!s.get_user("user-1").unwrap().unwrap().is_active);

    // (c) An UN-ARMED Store never refuses: the standalone `update_user` and
    // every other caller keep the pre-W7-B behaviour. Here the tenant is at the
    // cap and the reactivation still goes through, which is exactly why the
    // command layer must arm it.
    s.update_user("user-1", "alice", "Alice", "role-lite", true)
        .expect("an un-armed store is the legacy un-gated path");
    assert_eq!(s.count_staff_users().unwrap(), 2);
}

#[test]
fn restore_refuses_a_member_whose_window_has_closed() {
    // The retention sweep runs on a daemon tick and on trash reads, so
    // between the last sweep (or a list taken inside the window) and a
    // Restore clicked after the deadline nothing has purged anything. The
    // deadline has to be a predicate on the restore itself, not a side
    // effect of a sweep having run first.
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();

    // Aged directly, NOT purged: the row is still on disk with its data, which
    // is exactly the state a stale page's Restore button acts on.
    let stale = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS + 10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE users SET deleted_at = ?1 WHERE id = 'user-3'",
        params![stale],
    )
    .unwrap();
    assert!(store(&conn).get_user("user-3").unwrap().is_some());

    let err = store(&conn)
        .restore_user("user-3")
        .expect_err("a closed window must not be restorable");
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "user"),
        "expected the same answer a purged row gets, got {err:?}"
    );
    // And nothing moved: still trashed, still inactive.
    let (active, deleted): (bool, Option<String>) = conn
        .query_row(
            "SELECT is_active, deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(!active);
    assert!(
        deleted.is_some(),
        "the refused restore must not have un-trashed the row"
    );
}

#[test]
fn restore_returns_the_member_inactive() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();

    let restored = store(&conn).restore_user("user-3").unwrap();
    assert!(!restored.is_active, "a restore must not re-grant access");
    assert!(
        store(&conn)
            .list_users()
            .unwrap()
            .iter()
            .any(|u| u.id == "user-3")
    );
    assert!(store(&conn).list_trashed_users().unwrap().is_empty());
}

/// A restored member must come back with a badge code.
///
/// The delete RELEASES the code on purpose — `allocate_entity_index` recycles
/// the lowest free number, and the unique index on `(tenant_id, index_id)` would
/// refuse a new member taking a number a trashed row still holds, so
/// `soft_delete_user` nulls it. The restore never put one back, and nothing
/// reallocates for an existing user, so the returning member kept a NULL
/// `index_id` for good: `get_staff_code` answered None, the roster rendered no
/// `#code` badge beside their name, and the roster's code search could not find
/// them, while every other live member had one.
///
/// Two facts are pinned here: the restore ALWAYS hands a code back, and it never
/// steals one the shop already gave away while the member was in the trash.
#[test]
fn restore_issues_a_staff_code_for_the_returning_member() {
    let conn = fresh();
    seed_users(&conn);
    // A real created member carries an allocated code (create_user does this);
    // the seeded fixtures insert rows directly, so stand the codes up by hand.
    conn.execute("UPDATE users SET index_id = 1 WHERE id = 'user-1'", [])
        .unwrap();
    conn.execute("UPDATE users SET index_id = 2 WHERE id = 'user-2'", [])
        .unwrap();
    conn.execute("UPDATE users SET index_id = 3 WHERE id = 'user-3'", [])
        .unwrap();
    assert_eq!(
        store(&conn).get_staff_code("user-3").unwrap().as_deref(),
        Some("03")
    );

    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();
    assert!(
        store(&conn).get_staff_code("user-3").unwrap().is_none(),
        "the delete releases the code so it can be recycled"
    );

    // The shop hires someone while the member is in the trash: the freed number
    // is recycled, which is exactly why the restore must allocate rather than
    // copy a stored value back.
    let hired = store(&conn)
        .create_user("dave", "hash_dave", "Dave", "role-lite")
        .unwrap();
    assert_eq!(
        store(&conn).get_staff_code(&hired.id).unwrap().as_deref(),
        Some("03")
    );

    store(&conn).restore_user("user-3").unwrap();
    let code = store(&conn).get_staff_code("user-3").unwrap();
    assert_eq!(
        code.as_deref(),
        Some("04"),
        "the restored member must carry a code again, and the next free one is 04"
    );
    assert_eq!(
        store(&conn).get_staff_code(&hired.id).unwrap().as_deref(),
        Some("03"),
        "the new hire keeps the number the trash released"
    );
}

/// `TrashedUser` derives `Debug` around a `User` field, so it inherits the
/// redaction `User`'s manual impl applies to `pin_hash` — it must NOT print
/// the credential verifier through its own derive. This is the one place the
/// embedding path can be exercised: `modules-staff` cannot name `TrashedUser`
/// without depending on this layer.
#[test]
fn trashed_user_debug_inherits_the_pin_hash_redaction() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();

    let trash = store(&conn).list_trashed_users().unwrap();
    assert_eq!(trash.len(), 1, "precondition: one trashed member");

    let out = format!("{:?}", trash[0]);
    assert!(
        out.contains("<redacted>"),
        "TrashedUser's derived Debug must reach User's redacting impl: {out}"
    );
    assert!(
        !out.contains(&trash[0].user.pin_hash),
        "the embedded verifier must not be printed: {out}"
    );
    // The row stays readable, and the trash-specific field survives.
    assert!(out.contains("TrashedUser"), "type name must print: {out}");
    assert!(
        out.contains("deleted_at"),
        "the trash field must still print: {out}"
    );
}

#[test]
fn purge_anonymises_only_past_the_window() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    conn.execute(
        "UPDATE users SET phone = '+14155550123' WHERE id = 'user-3'",
        [],
    )
    .unwrap();
    store(&conn).soft_delete_user("user-3").unwrap();

    // Inside the window: a purge leaves the member untouched and restorable.
    assert_eq!(store(&conn).purge_expired_users().unwrap(), 0);
    assert_eq!(store(&conn).list_trashed_users().unwrap().len(), 1);

    let old = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS + 1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE users SET deleted_at = ?1 WHERE id = 'user-3'",
        params![old],
    )
    .unwrap();

    assert_eq!(store(&conn).purge_expired_users().unwrap(), 1);

    let (username, display_name, phone, purged): (String, String, Option<String>, Option<String>) =
        conn.query_row(
            "SELECT username, display_name, phone, purged_at FROM users WHERE id = 'user-3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(display_name, "Deleted staff");
    assert_eq!(username, "deleted-user-3", "the handle is freed, not kept");
    assert!(phone.is_none(), "contact details must be erased");
    assert!(purged.is_some());
    // The row stays so shifts, stock transactions and audit entries still
    // resolve — that is the whole reason this is an anonymise, not a delete.
    assert!(store(&conn).get_user("user-3").unwrap().is_some());
    // A tombstone is spent: not restorable, not listed.
    assert!(store(&conn).restore_user("user-3").is_err());
    assert!(store(&conn).list_trashed_users().unwrap().is_empty());
}

/// The scheduled sweep's whole point: expired staff AND roles are erased
/// without anyone opening a trash list first. The list doors keep their
/// own idempotent sweep; this pins the daemon-facing entry point both
/// shells call on startup and then hourly.
#[test]
fn trash_purge_sweep_erases_expired_staff_and_roles_without_a_trash_list() {
    let conn = fresh();
    seed_users(&conn);
    // Expired half: one member, one authored role, both backdated below.
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();
    // In-window controls: trashed now, so the sweep must leave both alone.
    deactivate(&conn, "user-1");
    store(&conn).soft_delete_user("user-1").unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-night-manager', 'Night Manager', 'Overnight lead', '[]',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('role-weekend', 'Weekend', 'Weekend cover', '[]',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    store(&conn).soft_delete_role("role-night-manager").unwrap();
    store(&conn).soft_delete_role("role-weekend").unwrap();

    let old = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS + 1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE users SET deleted_at = ?1 WHERE id = 'user-3'",
        params![old],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET deleted_at = ?1 WHERE id = 'role-night-manager'",
        params![old],
    )
    .unwrap();

    // No list_trashed_* call before this: the sweep alone closes the windows.
    let counts = store(&conn).purge_expired_trash().unwrap();
    assert_eq!(
        counts,
        TrashPurgeCounts { users: 1, roles: 1 },
        "one expired member anonymised and one expired role deleted"
    );
    let (display_name, purged): (String, Option<String>) = conn
        .query_row(
            "SELECT display_name, purged_at FROM users WHERE id = 'user-3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(display_name, "Deleted staff");
    assert!(purged.is_some());
    assert!(
        store(&conn)
            .get_role("role-night-manager")
            .unwrap()
            .is_none(),
        "the expired role row is really deleted"
    );
    // In-window entries survive, still restorable.
    assert_eq!(store(&conn).list_trashed_users().unwrap().len(), 1);
    assert_eq!(store(&conn).list_trashed_roles().unwrap().len(), 1);
    // Idempotent: the list doors and the next daemon tick may re-run it.
    assert_eq!(
        store(&conn).purge_expired_trash().unwrap(),
        TrashPurgeCounts::default()
    );
}

// ── Username normalization ────────────────────────────────────

#[test]
fn create_user_uppercase_normalized_to_lowercase() {
    let conn = fresh();
    seed_roles(&conn);
    let u = store(&conn)
        .create_user("ALICE_UPPER", "hash", "Alice Upper", "role-staff")
        .unwrap();
    assert_eq!(u.username, "alice_upper", "username should be lowercased");
}

#[test]
fn create_user_mixed_case_normalized_to_lowercase() {
    let conn = fresh();
    seed_roles(&conn);
    let u = store(&conn)
        .create_user("MiXeDcAsE", "hash", "Mixed", "role-staff")
        .unwrap();
    assert_eq!(u.username, "mixedcase");
}

#[test]
fn get_user_by_username_case_insensitive_after_normalization() {
    let conn = fresh();
    seed_roles(&conn);
    store(&conn)
        .create_user("CASE_USER", "hash", "Case User", "role-staff")
        .unwrap();
    // Lookup with the normalized (lowercase) form should find it.
    let u = store(&conn)
        .get_user_by_username("case_user")
        .unwrap()
        .expect("user should be found by normalized username");
    assert_eq!(u.username, "case_user");
}

#[test]
fn update_user_normalizes_username_to_lowercase() {
    let conn = fresh();
    seed_users(&conn);
    let updated = store(&conn)
        .update_user("user-1", "ALICE_NEW", "Alice Updated", "role-owner", true)
        .unwrap();
    assert_eq!(updated.username, "alice_new");
}

// ── PIN rotation (STAFF-03) ───────────────────────────────────

#[test]
fn update_user_pin_rotates_hash() {
    let conn = fresh();
    seed_users(&conn);
    let updated = store(&conn).update_user_pin("user-1", "new_hash").unwrap();
    assert_eq!(updated.pin_hash, "new_hash");
    // Verify persistence via a fresh read.
    let user = store(&conn).get_user("user-1").unwrap().unwrap();
    assert_eq!(user.pin_hash, "new_hash");
}

#[test]
fn update_user_pin_not_found() {
    let conn = fresh();
    let err = store(&conn).update_user_pin("nope", "hash").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "user"));
}

// ── Login attempt rate limiting (STAFF-07) ──────────────────────

#[test]
fn login_backoff_first_lockout_is_window() {
    // strikes=1 → base * 2^0 = base.
    assert_eq!(Store::login_backoff_secs(60, 1, 3600), 60);
}

#[test]
fn login_backoff_doubles_per_strike() {
    assert_eq!(Store::login_backoff_secs(60, 2, 3600), 120);
    assert_eq!(Store::login_backoff_secs(60, 3, 3600), 240);
}

#[test]
fn login_backoff_caps_at_max() {
    assert_eq!(Store::login_backoff_secs(60, 100, 3600), 3600);
}

/// Test limits: 3/account, 20/device, 100/global within 60s.
const LIMITS: LoginLimits = LoginLimits {
    max_attempts: 3,
    window_secs: 60,
    device_max_attempts: 20,
    global_max_attempts: 100,
    max_backoff_secs: 3600,
};

#[test]
fn record_login_attempt_locks_after_max() {
    let conn = fresh();
    let s = store(&conn);
    // 3 max attempts within a 60s window.
    assert!(
        s.record_login_attempt_scoped("alice", None, LIMITS)
            .unwrap()
            .is_ok()
    );
    assert!(
        s.record_login_attempt_scoped("alice", None, LIMITS)
            .unwrap()
            .is_ok()
    );
    let third = s
        .record_login_attempt_scoped("alice", None, LIMITS)
        .unwrap();
    assert!(matches!(third, Err(retry) if retry >= 1));
    // Still locked on the next attempt.
    let fourth = s
        .record_login_attempt_scoped("alice", None, LIMITS)
        .unwrap();
    assert!(fourth.is_err());
}

#[test]
fn login_backoff_escalates_across_windows() {
    // Wave 5: the claimed exponential backoff must be real. Six failures
    // ending 61s ago (two full windows of strikes) must still lock: the
    // second strike owes a 120s gap, not a fresh 3-per-minute allowance
    // once the 60s window slides past.
    let conn = fresh();
    let s = store(&conn);
    let now = chrono::Utc::now().timestamp();
    for i in 0..6 {
        conn.execute(
            "INSERT INTO login_attempts (id, username, device_id, attempted_at) VALUES (?1, ?2, NULL, ?3)",
            rusqlite::params![format!("seed-{i}"), "alice", now - 61 - i],
        )
        .unwrap();
    }
    let attempt = s
        .record_login_attempt_scoped("alice", None, LIMITS)
        .unwrap();
    assert!(
        matches!(attempt, Err(retry) if retry >= 30),
        "escalated lockout must survive the window slide, got {attempt:?}"
    );
}

#[test]
fn record_login_attempt_returns_remaining() {
    let conn = fresh();
    let s = store(&conn);
    let first = s
        .record_login_attempt_scoped("alice", None, LIMITS)
        .unwrap()
        .unwrap();
    assert_eq!(first, 2);
    let second = s
        .record_login_attempt_scoped("alice", None, LIMITS)
        .unwrap()
        .unwrap();
    assert_eq!(second, 1);
}

/// C18: the prune, the three limit checks, the INSERT and the re-check are ONE
/// decision and must be atomic. They ran as separate autocommit statements, so a
/// failure after the prune committed the deletion while recording no attempt --
/// the recorded history is destroyed AND the attempt is invisible to the limits.
///
/// This forces the INSERT to fail AFTER the prune has already run, and asserts
/// the prune did not survive. On the pre-fix code the stale row is gone; with
/// the transaction it is still there, which is the all-or-nothing contract.
#[test]
fn record_login_attempt_is_all_or_nothing_when_the_insert_fails() {
    let conn = fresh();
    let s = store(&conn);

    // Seed an OLD attempt that the prune would delete (outside the
    // failure horizon — Wave 5 remembers failures for a day).
    let stale_at = chrono::Utc::now().timestamp() - 86_400 - 60;
    conn.execute(
        "INSERT INTO login_attempts (id, username, device_id, attempted_at) VALUES ('stale-1', 'alice', NULL, ?1)",
        rusqlite::params![stale_at],
    )
    .unwrap();
    let before: i64 = conn
        .query_row("SELECT COUNT(*) FROM login_attempts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(before, 1, "one stale row is seeded");

    // Make the INSERT fail with a trigger, AFTER the prune statement has run.
    conn.execute_batch(
        "CREATE TRIGGER fail_login_insert BEFORE INSERT ON login_attempts \
         BEGIN SELECT RAISE(ABORT, 'forced insert failure'); END;",
    )
    .unwrap();
    let err = s.record_login_attempt_scoped("alice", None, LIMITS);
    assert!(err.is_err(), "the forced insert failure must surface");

    // THE ASSERTION: the prune must have been rolled back with the insert.
    let after: i64 = conn
        .query_row("SELECT COUNT(*) FROM login_attempts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        after, 1,
        "a failed insert must not leave the prune committed: the whole sequence is one decision"
    );
}

#[test]
fn device_limit_applies_across_usernames() {
    // device_max=2 → two usernames sharing a device exhaust the device
    // cap even though each account individually is below its limit.
    let conn = fresh();
    let s = store(&conn);
    let device_limits = LoginLimits {
        device_max_attempts: 2,
        ..LIMITS
    };
    assert!(
        s.record_login_attempt_scoped("alice", Some("term-1"), device_limits)
            .unwrap()
            .is_ok()
    );
    assert!(
        s.record_login_attempt_scoped("bob", Some("term-1"), device_limits)
            .unwrap()
            .is_ok()
    );
    let third = s
        .record_login_attempt_scoped("carol", Some("term-1"), device_limits)
        .unwrap();
    assert!(third.is_err(), "device cap must lock out across usernames");
}

#[test]
fn different_devices_do_not_interfere() {
    let conn = fresh();
    let s = store(&conn);
    // Alice exhausts her own per-account limit (max_attempts: 1) on term-1.
    let account_limits = LoginLimits {
        max_attempts: 1,
        ..LIMITS
    };
    assert!(
        s.record_login_attempt_scoped("alice", Some("term-1"), account_limits)
            .unwrap()
            .is_err()
    );
    // term-2 is unaffected by term-1's failures.
    let ok_limits = LoginLimits {
        max_attempts: 5,
        ..LIMITS
    };
    assert!(
        s.record_login_attempt_scoped("alice", Some("term-2"), ok_limits)
            .unwrap()
            .is_ok()
    );
}

#[test]
fn global_limit_locks_everyone() {
    // global_max=3 → a fourth attempt from any account is rejected even
    // though that account has never tried before.
    let conn = fresh();
    let s = store(&conn);
    let global_limits = LoginLimits {
        global_max_attempts: 3,
        ..LIMITS
    };
    assert!(
        s.record_login_attempt_scoped("a", Some("d1"), global_limits)
            .unwrap()
            .is_ok()
    );
    assert!(
        s.record_login_attempt_scoped("b", Some("d2"), global_limits)
            .unwrap()
            .is_ok()
    );
    assert!(
        s.record_login_attempt_scoped("c", Some("d3"), global_limits)
            .unwrap()
            .is_ok()
    );
    let fourth = s
        .record_login_attempt_scoped("d", Some("d4"), global_limits)
        .unwrap();
    assert!(fourth.is_err(), "global cap must lock out new accounts");
}

#[test]
fn clear_login_attempts_by_device_only_clears_that_device() {
    let conn = fresh();
    let s = store(&conn);
    let device_limits = LoginLimits {
        device_max_attempts: 5,
        ..LIMITS
    };
    let _ = s.record_login_attempt_scoped("alice", Some("term-1"), device_limits);
    let _ = s.record_login_attempt_scoped("bob", Some("term-2"), device_limits);

    s.clear_login_attempts_by_device("term-1").unwrap();

    // term-1 is now free for its next attempt.
    assert!(
        s.record_login_attempt_scoped("alice", Some("term-1"), device_limits)
            .unwrap()
            .is_ok()
    );
    // term-2's history is untouched.
    let remaining = s
        .record_login_attempt_scoped("bob", Some("term-2"), device_limits)
        .unwrap();
    assert!(remaining.is_ok(), "other device history must survive");
}

#[test]
fn legacy_record_login_attempt_delegates_to_scoped() {
    let conn = fresh();
    let s = store(&conn);
    assert!(s.record_login_attempt("alice", 3, 60).unwrap().is_ok());
    assert!(s.record_login_attempt("alice", 3, 60).unwrap().is_ok());
    assert!(s.record_login_attempt("alice", 3, 60).unwrap().is_err());
}

// ── G-2: role existence validation ──────────────────────────────────

#[test]
fn create_user_rejects_unknown_role_with_typed_error() {
    let conn = fresh();
    seed_roles(&conn);
    // No role 'role-ghost' exists — the create must fail with a Validation
    // error naming role_id, not a mislabelled Conflict or a zombie user.
    let err = store(&conn)
        .create_user("zombie", "hash_z", "Zombie", "role-ghost")
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "role_id");
            assert!(message.contains("role-ghost"), "message: {message}");
        }
        other => panic!("expected Validation error, got: {other:?}"),
    }
    // Nothing was written — the user row must not exist.
    assert!(
        store(&conn)
            .get_user_by_username("zombie")
            .unwrap()
            .is_none()
    );
}

#[test]
fn update_user_rejects_unknown_role_before_any_write() {
    let conn = fresh();
    seed_users(&conn);
    let err = store(&conn)
        .update_user("user-1", "alice", "Alice", "role-ghost", true)
        .unwrap_err();
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "role_id"),
        other => panic!("expected Validation error, got: {other:?}"),
    }
    // The user's real role is untouched — no partial write happened.
    let user = store(&conn).get_user("user-1").unwrap().expect("user");
    assert_eq!(user.role_id, "role-lite");
}

#[test]
fn create_user_tx_veto_closes_limit_race() {
    // W7-B: the staff door of the same race closure. The veto counts with the
    // same predicate as count_staff_users (active, owner excluded), so it
    // cannot disagree with the gate that armed it — a second counting rule
    // would refuse rows the cap does not actually measure.
    // Free allows exactly 1 staff user and seed_users already has one active,
    // so the fill-to-cap starts from Pro — the door under test is the same one
    // every tier walks.
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    let tier = SubscriptionTier::Pro;
    let limit = QuotaDimension::Staff.limit_for(&tier).unwrap();
    let baseline = s.count_staff_users().unwrap();
    assert!(
        baseline < limit,
        "the fixture must start under the cap (baseline {baseline}, limit {limit})"
    );
    for i in baseline..limit {
        s.create_user(&format!("staff-{i}"), "hash", "Staff", "role-lite")
            .unwrap();
    }
    assert_eq!(s.count_staff_users().unwrap(), limit);
    s.arm_creation_quota(QuotaDimension::Staff, tier.clone());
    let err = s
        .create_user("staff-over", "hash", "Over", "role-lite")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Pro at the staff cap must be refused in-tx: {err:?}"
    );
    assert_eq!(
        s.count_staff_users().unwrap(),
        limit,
        "the over-cap user must not persist"
    );
}

#[test]
fn list_users_bounded_skips_and_limits() {
    let conn = fresh();
    seed_users(&conn);
    let page = store(&conn).list_users_bounded(2, 1).unwrap();
    assert_eq!(
        page.iter().map(|u| u.username.as_str()).collect::<Vec<_>>(),
        ["bob", "carol"]
    );
}

// ── Owner reads, batch display names, staff codes ────────────────────

#[test]
fn count_active_owners_counts_only_active_owner_rows() {
    let conn = fresh();
    seed_users(&conn);
    // bob is the one active owner; alice (active, role-lite) and carol
    // (inactive, role-lite) must not count — this is the last-owner
    // protection census, so an inactive owner keeping the count up
    // would let the last live owner be removed.
    assert_eq!(store(&conn).count_active_owners().unwrap(), 1);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-4', 'dave', 'h', 'Dave', 'role-owner', 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('user-5', 'erin', 'h', 'Erin', 'role-owner', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    assert_eq!(
        store(&conn).count_active_owners().unwrap(),
        2,
        "the second ACTIVE owner counts; the inactive one does not"
    );
}

#[test]
fn is_active_owner_unknown_inactive_and_non_owner_are_false_not_errors() {
    let conn = fresh();
    seed_users(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-4', 'dave', 'h', 'Dave', 'role-owner', 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let s = store(&conn);
    assert!(
        s.is_active_owner("user-2").unwrap(),
        "bob is the active owner"
    );
    assert!(
        !s.is_active_owner("user-1").unwrap(),
        "alice is not an owner"
    );
    assert!(
        !s.is_active_owner("user-4").unwrap(),
        "an inactive owner row is not an active owner"
    );
    assert!(
        !s.is_active_owner("nope").unwrap(),
        "an unknown user is Ok(false), not an error"
    );
}

#[test]
fn user_is_live_requires_existing_active_untrashed_row() {
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    assert!(s.user_is_live("user-1").unwrap(), "alice is live");
    assert!(!s.user_is_live("user-3").unwrap(), "carol is inactive");
    assert!(!s.user_is_live("nope").unwrap(), "unknown is not live");
    conn.execute(
        "UPDATE users SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'user-1'",
        [],
    )
    .unwrap();
    assert!(
        !s.user_is_live("user-1").unwrap(),
        "trashed-but-active is not live — the half is_active alone missed"
    );
}

#[test]
fn is_active_owner_false_for_trashed_but_active_owner() {
    let conn = fresh();
    seed_users(&conn);
    assert!(store(&conn).is_active_owner("user-2").unwrap(), "bob live");
    conn.execute(
        "UPDATE users SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = 'user-2'",
        [],
    )
    .unwrap();
    assert!(
        !store(&conn).is_active_owner("user-2").unwrap(),
        "a trashed-but-active owner row holds no owner door"
    );
}

#[test]
fn is_active_owner_resolves_through_the_assignment_not_the_row() {
    let conn = fresh();
    // Row says owner, assignment says staff: demoted, exactly as the
    // permission gate would resolve it.
    seed_assigned_user(&conn, "user-demoted", "role-owner");
    // Row says staff, assignment says owner: promoted by the assignment.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
            VALUES ('user-promoted', 'promoted', 'h', 'Promoted', 'role-staff', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
            VALUES ('user-promoted', 'role-owner', 'global', 'all', 'all');",
    )
    .unwrap();
    let s = store(&conn);
    assert!(
        !s.is_active_owner("user-demoted").unwrap(),
        "an assignment naming another role demotes an owner row"
    );
    assert!(
        s.is_active_owner("user-promoted").unwrap(),
        "an assignment naming the owner role is what counts"
    );
}

#[test]
fn is_active_owner_corrupt_assignment_fails_closed() {
    let conn = fresh();
    seed_users(&conn);
    conn.execute(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
         VALUES ('user-2', 'role-owner', 'global', 'all', 'all')",
        [],
    )
    .unwrap();
    // Positive control: readable assignment, bob is an active owner.
    assert!(store(&conn).is_active_owner("user-2").unwrap());
    // Corrupt the scope mode the way a hand edit would (CHECK bypassed
    // exactly as the assignment gate tests do it).
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET scope_mode = 'branch' WHERE user_id = 'user-2'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let err = store(&conn).is_active_owner("user-2").unwrap_err();
    assert!(
        matches!(err, CoreError::PermissionDenied(_)),
        "a corrupt assignment must refuse, not fall back to the owner row: {err:?}"
    );
}

#[test]
fn get_user_display_names_batch_empty_unknown_and_duplicate_ids() {
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    assert!(
        s.get_user_display_names_batch(&[]).unwrap().is_empty(),
        "no ids, no names — and no query to build"
    );
    let names = s
        .get_user_display_names_batch(&["user-1", "user-2", "ghost", "user-1"])
        .unwrap();
    assert_eq!(
        names.len(),
        2,
        "unknown ids are absent, duplicates collapse"
    );
    assert_eq!(names.get("user-1").map(String::as_str), Some("Alice"));
    assert_eq!(names.get("user-2").map(String::as_str), Some("Bob"));
    assert!(!names.contains_key("ghost"));
}

#[test]
fn get_user_display_names_batch_crosses_the_chunk_boundary() {
    let conn = fresh();
    seed_roles(&conn);
    // 205 rows: the batch reads in chunks of 200, so the last five ids
    // only resolve if the second chunk's placeholders are built right.
    for i in 0..205 {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES (?1, ?2, 'h', ?3, 'role-staff', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![
                format!("bulk-{i:03}"),
                format!("bulk{i:03}"),
                format!("Bulk {i}")
            ],
        )
        .unwrap();
    }
    let ids: Vec<String> = (0..205).map(|i| format!("bulk-{i:03}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let names = store(&conn).get_user_display_names_batch(&refs).unwrap();
    assert_eq!(names.len(), 205);
    assert_eq!(names.get("bulk-000").map(String::as_str), Some("Bulk 0"));
    assert_eq!(
        names.get("bulk-204").map(String::as_str),
        Some("Bulk 204"),
        "ids past the first 200 must resolve from the second chunk"
    );
}

#[test]
fn staff_codes_map_matches_single_reads_and_excludes_uncoded_and_trashed() {
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    let hired = s
        .create_user("hired", "hash", "Hired", "role-staff")
        .unwrap();
    let second = s
        .create_user("second", "hash", "Second", "role-staff")
        .unwrap();

    let map = s.list_staff_codes_map().unwrap();
    assert_eq!(
        map.get(&hired.id),
        s.get_staff_code(&hired.id).unwrap().as_ref(),
        "the map and the single read must agree on the badge code"
    );
    assert_eq!(
        map.get(&second.id),
        s.get_staff_code(&second.id).unwrap().as_ref()
    );
    assert_ne!(
        map.get(&hired.id),
        map.get(&second.id),
        "two live members never share a badge code"
    );
    assert!(
        s.get_user_index_id(&hired.id).unwrap().is_some(),
        "a created member carries an index id"
    );
    // Seeded rows carry no index_id: no code, and absent from the map.
    assert_eq!(s.get_user_index_id("user-1").unwrap(), None);
    assert_eq!(s.get_staff_code("user-1").unwrap(), None);
    assert!(!map.contains_key("user-1"));
    // Unknown ids read as absent, not as an error.
    assert_eq!(s.get_user_index_id("ghost").unwrap(), None);
    assert_eq!(s.get_staff_code("ghost").unwrap(), None);

    // A trashed row that still holds an index_id (the state soft-delete
    // normally prevents by releasing it) must not render a badge.
    conn.execute(
        "UPDATE users SET deleted_at = '2025-01-02T00:00:00.000Z' WHERE id = ?1",
        params![hired.id],
    )
    .unwrap();
    let map = s.list_staff_codes_map().unwrap();
    assert!(
        !map.contains_key(&hired.id),
        "the trash leaves the roster badge map"
    );
    assert!(map.contains_key(&second.id));
}

#[test]
fn clear_login_attempts_only_clears_that_username() {
    let conn = fresh();
    let s = store(&conn);
    // LIMITS: 3 per account. Alice fails twice, bob once.
    assert_eq!(
        s.record_login_attempt_scoped("alice", None, LIMITS)
            .unwrap(),
        Ok(2)
    );
    assert_eq!(
        s.record_login_attempt_scoped("alice", None, LIMITS)
            .unwrap(),
        Ok(1)
    );
    assert_eq!(
        s.record_login_attempt_scoped("bob", None, LIMITS).unwrap(),
        Ok(2)
    );

    // A successful login clears alice's counter — and only alice's.
    s.clear_login_attempts("alice").unwrap();
    assert_eq!(
        s.record_login_attempt_scoped("alice", None, LIMITS)
            .unwrap(),
        Ok(2),
        "alice starts again from a clean counter"
    );
    assert_eq!(
        s.record_login_attempt_scoped("bob", None, LIMITS).unwrap(),
        Ok(1),
        "bob's earlier failure still counts against him"
    );
    // Clearing an unknown username is a no-op, not an error.
    s.clear_login_attempts("ghost").unwrap();
}

#[test]
fn create_user_display_name_length_boundary_is_255_characters() {
    let conn = fresh();
    seed_roles(&conn);
    let s = store(&conn);
    // 256 multi-byte characters: counted as characters, refused typed.
    let too_long = "é".repeat(256);
    let err = s
        .create_user("toolong", "hash", &too_long, "role-staff")
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "display_name");
            assert!(message.contains("256"), "message: {message}");
        }
        other => panic!("expected Validation error, got: {other:?}"),
    }
    assert!(
        s.get_user_by_username("toolong").unwrap().is_none(),
        "a refused creation writes nothing"
    );
    // Exactly 255 characters is accepted.
    let at_limit = "é".repeat(255);
    s.create_user("atlimit", "hash", &at_limit, "role-staff")
        .unwrap();
}

#[test]
fn restore_user_accepts_an_open_transaction_without_nesting() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&tx).restore_user("user-3").unwrap();
    let inside: Option<String> = tx
        .query_row(
            "SELECT deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        inside.is_none(),
        "the restore must be visible inside the caller's transaction"
    );
    tx.rollback().unwrap();

    let after: Option<String> = conn
        .query_row(
            "SELECT deleted_at FROM users WHERE id = 'user-3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        after.is_some(),
        "a rolled-back caller must leave the member in the trash"
    );
}

#[test]
fn purge_expired_trash_attempts_both_halves_when_the_role_half_fails() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
            VALUES ('role-night', 'Night', '', '[]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    store(&conn).soft_delete_role("role-night").unwrap();
    let old = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS + 1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE users SET deleted_at = ?1 WHERE id = 'user-3'",
        params![old],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET deleted_at = ?1 WHERE id = 'role-night'",
        params![old],
    )
    .unwrap();
    // Fault injection: the role DELETE fails, the staff anonymise does not.
    conn.execute_batch(
        "CREATE TRIGGER purge_roles_blocked BEFORE DELETE ON roles
         BEGIN SELECT RAISE(ABORT, 'roles unavailable'); END;",
    )
    .unwrap();

    let err = store(&conn).purge_expired_trash().unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "the failing half's error is returned: {err:?}"
    );
    // The staff half still ran: a permanently failing role sweep must
    // not block staff erasure for ever.
    let purged: Option<String> = conn
        .query_row("SELECT purged_at FROM users WHERE id = 'user-3'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(purged.is_some(), "the staff half was still attempted");
}

#[test]
fn purge_expired_trash_attempts_both_halves_when_the_staff_half_fails() {
    let conn = fresh();
    seed_users(&conn);
    deactivate(&conn, "user-3");
    store(&conn).soft_delete_user("user-3").unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
            VALUES ('role-night', 'Night', '', '[]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    store(&conn).soft_delete_role("role-night").unwrap();
    let old = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS + 1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE users SET deleted_at = ?1 WHERE id = 'user-3'",
        params![old],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET deleted_at = ?1 WHERE id = 'role-night'",
        params![old],
    )
    .unwrap();
    // Fault injection: the staff anonymise UPDATE fails.
    conn.execute_batch(
        "CREATE TRIGGER purge_users_blocked BEFORE UPDATE ON users
         BEGIN SELECT RAISE(ABORT, 'users unavailable'); END;",
    )
    .unwrap();

    let err = store(&conn).purge_expired_trash().unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "the failing half's error is returned: {err:?}"
    );
    // The role half still ran and erased the expired role.
    assert!(
        store(&conn).get_role("role-night").unwrap().is_none(),
        "the role half was still attempted"
    );
}

#[test]
fn create_and_update_refuse_a_control_or_blank_username() {
    // The login and check-username doors refuse control spellings, so a
    // control-carrying username minted here is an account nobody can sign
    // into; a blank update username is the same account with no name at
    // all. Create already refused blank; update refused neither.
    let conn = fresh();
    seed_users(&conn);
    let s = store(&conn);
    for bad in ["bad\u{1}name", "bad\tname"] {
        let err = s
            .create_user(bad, "hash", "Bad", "role-lite")
            .expect_err("a control username must be refused at create");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "username"),
            "got {err:?}"
        );
    }
    for bad in ["", "  ", "ali\u{1}ce", &"x".repeat(101)] {
        let err = s
            .update_user("user-1", bad, "Alice", "role-lite", true)
            .expect_err("a blank, control or overlong username must be refused at update");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "username"),
            "got {err:?}"
        );
    }
    assert_eq!(
        s.get_user("user-1").unwrap().unwrap().username,
        "alice",
        "refused updates must leave the stored username alone"
    );
}

/// A stored `is_active` outside {0, 1} must refuse on every core
/// staff projection door, never read as active: writers land a bool
/// and the 20261229 CHECK refuses such a row at write, so a 2 / -1 row
/// is tampered/restored material. Reading any nonzero as active (rusqlite bool) lets the
/// login door (`get_user_by_username` + `!user.is_active`) mint a
/// session and presents `pin_hash` for an account the exact-match
/// liveness gate (`user_is_live`, quota and last-owner counts,
/// `is_active = 1`) treats as inactive — the doors disagree about
/// whether the account may act. Twin of the terminal refusals.
#[test]
fn staff_projections_refuse_stored_non_boolean_is_active() {
    let conn = fresh();
    seed_roles(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for (id, username, is_active, deleted_at) in [
        ("user-two", "two", 2_i64, None),
        ("user-negative", "negative", -1_i64, None),
        (
            "user-trashed",
            "trashed",
            2_i64,
            Some("2025-01-02T00:00:00.000Z"),
        ),
    ] {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, deleted_at) \
             VALUES (?1, ?2, 'pin-hash', ?2, 'role-staff', ?3, ?4)",
            rusqlite::params![id, username, is_active, deleted_at],
        )
        .unwrap();
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let s = store(&conn);
    // The exact-match gates already treat these rows as inactive.
    assert!(!s.user_is_live("user-two").unwrap());
    assert_eq!(s.count_staff_users().unwrap(), 0);
    let validation = |err: CoreError| {
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "is_active"),
            "expected Validation on is_active, got {err:?}"
        );
    };
    for (id, username) in [("user-two", "two"), ("user-negative", "negative")] {
        validation(s.get_user(id).unwrap_err());
        validation(s.get_user_by_username(username).unwrap_err());
    }
    validation(s.list_users().unwrap_err());
    validation(s.list_trashed_users().unwrap_err());
}
