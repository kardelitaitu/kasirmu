//! Staff command unit tests (Wave-B test relocation: moved out of
//! `apps/desktop-client/src/commands/staff_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `staff.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs, the scoped operations and the pub
//! `run_bootstrap_owner` body directly. The desktop file drove the shell
//! commands through `AppState` + a Tauri mock app; here the calls go through
//! same-named desktop-shaped adapters over a `TestBridge` context (the
//! crate's `testing` harness), the global-identity seeds are ported verbatim
//! against `testing::temp_conn`, and error assertions are the 1:1
//! `AppError` -> `BridgeError` rename.
use super::*;
use crate::testing::TestBridge;
use crate::testing::seeded_row_reaches_a_paid_tier;
use crate::testing::{assert_refused_by_the_seeded_row, seeded_row_loads};

// ── Desktop-shaped adapters (relocation scaffolding) ─────────────────
// The desktop tests called the shell commands with (token, args, State)
// argument order; the bridge fns take (&BridgeCtx, ...). These same-named
// module items shadow the glob imports so every call site below keeps its
// desktop shape; each one delegates to the production bridge fn.
#[allow(dead_code)]
mod desktop_shaped {
    use crate::ctx::BridgeCtx;
    use crate::error::BridgeError;
    use crate::staff::{
        BootstrapOwnerArgs, BootstrapOwnerResult, CreateRoleArgs, CreateStaffScopedArgs,
        PermissionKeyDto, ProfileViewDto, RoleDto, RoleHoldersDto, StaffMemberDto, UpdateRoleArgs,
        UpdateStaffScopedArgs,
    };

    pub async fn list_staff_scoped(
        token: String,
        ctx: &BridgeCtx<'_>,
    ) -> Result<Vec<StaffMemberDto>, BridgeError> {
        crate::staff::list_staff_scoped(ctx, &token).await
    }

    pub async fn get_staff_profile_scoped(
        token: String,
        user_id: String,
        ctx: &BridgeCtx<'_>,
    ) -> Result<ProfileViewDto, BridgeError> {
        crate::staff::get_staff_profile_scoped(ctx, &token, &user_id).await
    }

    pub async fn list_roles_scoped(
        token: String,
        ctx: &BridgeCtx<'_>,
    ) -> Result<Vec<RoleDto>, BridgeError> {
        crate::staff::list_roles_scoped(ctx, &token).await
    }

    pub async fn list_permission_keys_scoped(
        token: String,
        ctx: &BridgeCtx<'_>,
    ) -> Result<Vec<PermissionKeyDto>, BridgeError> {
        crate::staff::list_permission_keys_scoped(ctx, &token).await
    }

    pub async fn create_role_scoped(
        token: String,
        args: CreateRoleArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<RoleDto, BridgeError> {
        let grants = serde_json::to_string(&args.permissions).unwrap();
        crate::staff::create_role_scoped(ctx, &token, &args, &grants).await
    }

    pub async fn update_role_scoped(
        token: String,
        args: UpdateRoleArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<RoleDto, BridgeError> {
        let grants = serde_json::to_string(&args.permissions).unwrap();
        crate::staff::update_role_scoped(ctx, &token, &args, &grants).await
    }

    pub async fn delete_role_scoped(
        token: String,
        id: String,
        ctx: &BridgeCtx<'_>,
    ) -> Result<(), BridgeError> {
        crate::staff::delete_role_scoped(ctx, &id, &token).await
    }

    pub async fn list_role_holders_scoped(
        role_id: String,
        token: String,
        ctx: &BridgeCtx<'_>,
    ) -> Result<RoleHoldersDto, BridgeError> {
        crate::staff::list_role_holders_scoped(ctx, &role_id, &token).await
    }

    pub async fn create_staff_scoped(
        token: String,
        args: CreateStaffScopedArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<StaffMemberDto, BridgeError> {
        crate::staff::create_staff_scoped(ctx, &token, &args).await
    }

    pub async fn update_staff_scoped(
        token: String,
        args: UpdateStaffScopedArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<StaffMemberDto, BridgeError> {
        crate::staff::update_staff_scoped(ctx, &token, &args).await
    }

    pub async fn bootstrap_owner(
        args: BootstrapOwnerArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<BootstrapOwnerResult, BridgeError> {
        crate::staff::bootstrap_owner(ctx, &args).await
    }
}
use desktop_shaped::{
    create_role_scoped, create_staff_scoped, list_roles_scoped, list_staff_scoped,
    update_role_scoped, update_staff_scoped,
};

/// A complete ADR #35 D6 profile for create/update fixtures.
fn complete_profile_args() -> ProfileArgs {
    ProfileArgs {
        date_of_birth: Some("1990-05-14".into()),
        phone: Some("+14155550123".into()),
        national_id_type: Some("ssn".into()),
        national_id: Some("123456789".into()),
        email: Some("fixture@example.com".into()),
        monthly_take_home_minor: Some(5_000_000),
        emergency_contact_name: Some("Bob".into()),
        emergency_contact_phone: Some("+14155550987".into()),
        ..ProfileArgs::default()
    }
}

// ── StaffMemberDto ──────────────────────────────────────────────────

#[test]
fn staff_member_dto_debug() {
    let dto = StaffMemberDto {
        id: "u1".into(),
        staff_code: None,
        username: "jdoe".into(),
        display_name: "John Doe".into(),
        avatar: None,
        phone: None,
        // Live rows never carry a trash stamp; the trash read sets it after
        // the fact, which is how the screen tells the two lists apart.
        deleted_at: None,
        role_id: "r1".into(),
        role_name: "Manager".into(),
        is_active: true,
        national_id_masked: "*****6789".into(),
        is_profile_complete: true,
        assignment: assignment_dto(None),
        created_at: None,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("jdoe"));
    assert!(d.contains("Manager"));
}

#[test]
fn staff_member_dto_serialize() {
    let dto = StaffMemberDto {
        id: "u2".into(),
        staff_code: Some("03".into()),
        username: "asmith".into(),
        display_name: "Alice Smith".into(),
        avatar: Some("abcdef0123456789".into()),
        phone: Some("+14155550123".into()),
        deleted_at: None,
        role_id: "r2".into(),
        role_name: "Cashier".into(),
        is_active: false,
        national_id_masked: "****".into(),
        is_profile_complete: false,
        assignment: assignment_dto(None),
        created_at: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["username"], "asmith");
    assert_eq!(json["staff_code"], "03");
    assert_eq!(json["is_active"].as_bool(), Some(false));
    // The list carries each member's avatar hash as a plain string so the
    // roster can render a photo; null is the "no photo" case, not an omission.
    assert_eq!(json["avatar"], "abcdef0123456789");
    assert_eq!(json["phone"], "+14155550123");
}

// ── RoleDto ─────────────────────────────────────────────────────────

#[test]
fn role_dto_debug() {
    let dto = RoleDto {
        id: "r1".into(),
        name: "Admin".into(),
        description: "Full access".into(),
        permissions: vec![],
        deleted_at: None,
        // preset-guard fields (7948344e): a preset-owned builtin row with
        // no references — the common default shape.
        is_builtin: true,
        reference_count: 0,
        holder_count: 0,
        grant_count: 0,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Admin"));
}

#[test]
fn role_dto_serialize() {
    let dto = RoleDto {
        id: "r2".into(),
        name: "Viewer".into(),
        description: String::default(),
        permissions: vec![],
        deleted_at: None,
        is_builtin: false,
        reference_count: 0,
        holder_count: 0,
        grant_count: 0,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "Viewer");
    assert_eq!(json["description"], "");
    // The two split counts are on the wire, not computed front-end: TS
    // declares them required, and a label that reads accounts has to get
    // them from the resolver predicate rather than derive them from rows.
    assert_eq!(json["holder_count"], 0);
    assert_eq!(json["grant_count"], 0);
}

// ── CreateStaffArgs ─────────────────────────────────────────────────

#[test]
fn create_staff_args_deserialize() {
    let json = r##"{"username":"jdoe","pin":"1234","display_name":"John Doe","role_id":"r1","caller_user_id":"admin1"}"##;
    let args: CreateStaffArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.username, "jdoe");
    assert_eq!(args.role_id, "r1");
}

#[test]
fn create_staff_args_debug() {
    let args = CreateStaffArgs {
        username: "u".into(),
        pin: "0000".into(),
        display_name: "D".into(),
        role_id: "r".into(),
        caller_user_id: "c".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains('u'));
    assert!(d.contains('r'));
}

// ── UpdateStaffArgs ─────────────────────────────────────────────────

#[test]
fn update_staff_args_deserialize() {
    let json = r##"{"id":"u1","username":"jdoe2","display_name":"John D","role_id":"r2","is_active":false,"caller_user_id":"admin1"}"##;
    let args: UpdateStaffArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "u1");
    assert!(!args.is_active);
}

#[test]
fn update_staff_args_debug() {
    let args = UpdateStaffArgs {
        id: "x".into(),
        username: "y".into(),
        display_name: "z".into(),
        role_id: "r".into(),
        is_active: true,
        caller_user_id: "c".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains('z'));
}

// ── STAFF-01 / STAFF-04 — session-scoped authorization (audit-open-findings) ───
//
// TDD red: these tests pin the NEW scoped-command contract. They fail to
// compile until `list_staff_scoped` / `list_roles_scoped` /
// `create_staff_scoped` / `update_staff_scoped` and their arg structs
// (which carry NO caller-supplied identity) exist.

use kasirmu_core::session::SessionContext;

/// Seed the GLOBAL identity DB with an owner (all permissions) and a
/// limited user (no staff permissions — the retired cashier role maps
/// to a narrow custom role, 0048 sweep). Users/roles are global records
/// (ADR #4 / ADR #7); store-scoped DBs contain no users.
fn seed_global_users(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner',   'owner',   'hash', 'Owner',   'role-owner',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
}

/// Raise the default tenant's subscription tier so C1.1 staff-quota
/// enforcement has headroom (fresh_db seeds Free, which allows 1 staff).
fn seed_subscription_tier(conn: &rusqlite::Connection, tier_key: &str) {
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = ?1 WHERE tenant_id = 'default'",
        [tier_key],
    )
    .unwrap();
}

fn scoped_state_with_token(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

// NOTE (Wave-B relocation): the two STAFF-01 tombstone tests that lived here
// called the desktop-only unscoped create_staff / update_staff commands,
// which intentionally have no bridge counterpart (the desktop shims are
// unconditional permission-denied stubs). Their denial is now shim source; the
// session-identity property they motivated is pinned by the scoped tests below.
// ── STAFF-01 fix — scoped commands bind identity to the session ────

#[tokio::test]
async fn scoped_create_staff_rejects_invalid_session() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "missing-token".into(),
        CreateStaffScopedArgs {
            username: "mallory".into(),
            pin: "1234".into(),
            display_name: "Mallory".into(),
            role_id: "role-staff".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_create_staff_denies_cashier_session() {
    // The caller identity is bound to the session token. A cashier
    // session (no staff:create) must be denied — there is no request
    // field left to forge.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge = scoped_state_with_token(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "cashier-token".into(),
        CreateStaffScopedArgs {
            username: "mallory".into(),
            pin: "1234".into(),
            display_name: "Mallory".into(),
            role_id: "role-staff".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_create_staff_allows_owner_session() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    // Pro (20 staff) — plenty of headroom past the seeded cashier.
    seed_subscription_tier(&conn, "pro");
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "owner-token".into(),
        CreateStaffScopedArgs {
            username: "mallory".into(),
            pin: "1234".into(),
            display_name: "Mallory".into(),
            role_id: "role-staff".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    // Release: staff.rs:1210 verifies the seeded row signature BEFORE the tier gate
    // and before any write, so this refusal is not the staff-quota answer the
    // fixture is about and there is no DTO to read.
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&bridge, result, "pro").await;
        return;
    }
    let result = result.unwrap();
    assert_eq!(result.username, "mallory");
    assert_eq!(result.role_name, "Staff");
}

#[tokio::test]
async fn scoped_create_staff_blocked_at_free_tier_staff_limit() {
    // C1.1: fresh_db seeds Free (max 1 staff) and seed_global_users
    // already created the cashier — the next creation must be rejected
    // with the subscription-limit error, not silently inserted.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "owner-token".into(),
        CreateStaffScopedArgs {
            username: "mallory".into(),
            pin: "1234".into(),
            display_name: "Mallory".into(),
            role_id: "role-staff".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;

    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so staff.rs:1210 proceeds past the
    // signature in both and the QUOTA verdict below is asserted in both. This
    // arm is reached only when the row exists but does not verify - then the
    // signature gate refuses FIRST, the free tier 1-staff limit is never
    // consulted, and the error that arrives is InvalidSubscriptionSignature.
    // That ordering is why this arm cannot reuse the match below.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&bridge, result, "free").await;
        return;
    }
    match result {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(matches!(
                sub_kind,
                kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded
            ));
            assert!(message.contains("allows maximum 1 staff users"));
        }
        other => panic!("expected subscription-limit error, got {other:?}"),
    }
}

#[tokio::test]
async fn scoped_create_staff_allowed_with_headroom_tier() {
    // C1.1: with a Plus tier (5 staff) and a single seeded cashier,
    // the owner can add a new staff member.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    seed_subscription_tier(&conn, "plus");
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "owner-token".into(),
        CreateStaffScopedArgs {
            username: "mallory".into(),
            pin: "1234".into(),
            display_name: "Mallory".into(),
            role_id: "role-staff".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    // Release: staff.rs:1210 verifies the seeded row signature BEFORE the tier gate
    // and before any write, so this refusal is not the staff-quota answer the
    // fixture is about and there is no DTO to read.
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&bridge, result, "plus").await;
        return;
    }
    let result = result.unwrap();
    assert_eq!(result.username, "mallory");
}

#[tokio::test]
async fn scoped_update_staff_denies_cashier_session() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge = scoped_state_with_token(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "cashier-token".into(),
        UpdateStaffScopedArgs {
            id: "user-owner".into(),
            username: "owner".into(),
            display_name: "Owner".into(),
            role_id: "role-owner".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── STAFF-02 — role hierarchy ─────────────────────────────────────

#[tokio::test]
async fn scoped_create_staff_denies_cashier_creating_owner() {
    // Even though the cashier has no staff:create at all, the hierarchy
    // guard must also block a role that DOES have staff:create but not
    // staff:manage_roles (Manager/Staff presets) from assigning Owner.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "manager-token".into(),
        CreateStaffScopedArgs {
            username: "newowner".into(),
            pin: "1234".into(),
            display_name: "New Owner".into(),
            role_id: "role-owner".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "Manager must not create an Owner account"
    );
}

#[tokio::test]
async fn scoped_update_staff_denies_manager_promoting_to_owner() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-owner".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "Manager must not promote a user to Owner"
    );
}

/// H3 residual, closed 2026-12-26: a caller with NO assignment row is refused
/// instead of reading as the widest reach in the schema.
///
/// The fixture is built so only the CALLER arm can refuse: the target holds an
/// org-wide assignment row (so a global caller would cover it), the role does
/// not change (no hierarchy refusal), and the request carries no new scope (no
/// subset refusal). Before the fix `caller_staff_reach` returned `None` — the
/// "unrestricted" reading of the absent row — short-circuited the whole gate
/// and the write succeeded.
#[tokio::test]
async fn scoped_update_staff_denies_rowless_caller() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         -- The TARGET is org-wide; the CALLER deliberately has no row at all.
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-cashier', 'role-lite', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier Renamed".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    match result {
        Err(BridgeError::PermissionDenied(message)) => assert_eq!(
            message, STAFF_SCOPE_REFUSAL,
            "a row-less caller must get the scope refusal, not a generic permission text"
        ),
        other => panic!("row-less caller must be refused, got {other:?}"),
    }
}

/// Seed a Manager caller plus the extra users/roles a hierarchy test
/// names, returning the bridge with a manager session installed.
fn manager_bridge(extra_sql: &str) -> TestBridge {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    // Pro headroom: a create that slips past the hierarchy gate must
    // reach the write, so the quota cannot mask an escalation as a
    // subscription refusal.
    seed_subscription_tier(&conn, "pro");
    conn.execute_batch(&format!(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         {extra_sql}"
    ))
    .unwrap();
    scoped_state_with_token(
        conn,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    )
}

#[tokio::test]
async fn scoped_create_staff_denies_manager_creating_admin() {
    // Manager holds staff:create but not staff:manage_roles, and the
    // Admin preset grants keys Manager lacks (manage_roles, impersonate,
    // topology). Creating that account with a caller-chosen PIN is a
    // one-step privilege escalation, so the assignment must be refused.
    let bridge = manager_bridge("");
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        "manager-token".into(),
        CreateStaffScopedArgs {
            username: "newadmin".into(),
            pin: "1234".into(),
            display_name: "New Admin".into(),
            role_id: "role-admin".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(&result, Err(BridgeError::PermissionDenied(msg)) if msg.contains("staff:manage_roles")),
        "Manager must not create an Admin account, got ok={}",
        result.is_ok()
    );
}

#[tokio::test]
async fn scoped_update_staff_denies_manager_resetting_admin_pin() {
    // The target role is unchanged: the escalation is the PIN reset on
    // an account whose CURRENT grants exceed the caller's. Editing such
    // an account at all needs staff:manage_roles.
    let bridge = manager_bridge(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-admin".into(),
            username: "admin".into(),
            display_name: "Admin".into(),
            role_id: "role-admin".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(&result, Err(BridgeError::PermissionDenied(msg)) if msg.contains("staff:manage_roles")),
        "Manager must not reset an Admin PIN, got ok={}",
        result.is_ok()
    );
    let db = ctx.lock_global().await;
    let admin = Store::new(&db).get_user("user-admin").unwrap().unwrap();
    assert_eq!(
        admin.pin_hash, "hash",
        "the refused reset must not move the PIN"
    );
}

#[tokio::test]
async fn scoped_update_staff_denies_manager_promoting_to_admin() {
    let bridge = manager_bridge(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-admin".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(&result, Err(BridgeError::PermissionDenied(msg)) if msg.contains("staff:manage_roles")),
        "Manager must not promote a confederate to Admin, got ok={}",
        result.is_ok()
    );
}

#[tokio::test]
async fn scoped_create_staff_denies_manager_assigning_authored_role_above_own_grants() {
    // Authored roles are judged by their grant set, not their id: a
    // custom role carrying staff:manage_roles (or a domain wildcard
    // covering it) is above Manager even though it is not a preset.
    for (role_id, grants) in [
        ("role-authored-boss", "[\"staff:manage_roles\"]"),
        ("role-authored-wild", "[\"staff:*\"]"),
    ] {
        let bridge = manager_bridge(&format!(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('{role_id}', 'Authored', 'Above manager', '{grants}', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');"
        ));
        let ctx = bridge.ctx();
        let result = create_staff_scoped(
            "manager-token".into(),
            CreateStaffScopedArgs {
                username: "newboss".into(),
                pin: "1234".into(),
                display_name: "New Boss".into(),
                role_id: role_id.into(),
                profile: complete_profile_args(),
                assignment: None,
            },
            &ctx,
        )
        .await;
        assert!(
            matches!(&result, Err(BridgeError::PermissionDenied(msg)) if msg.contains("staff:manage_roles")),
            "Manager must not assign {role_id} ({grants}), got ok={}",
            result.is_ok()
        );
    }
}

#[tokio::test]
async fn scoped_update_staff_allows_manager_assigning_authored_subset_role() {
    // The gate is a subset rule, not a preset allowlist: an authored
    // role whose grants Manager already holds stays assignable without
    // staff:manage_roles.
    let bridge = manager_bridge(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-authored-sub', 'Authored Sub', 'Within manager', '[\"sales:view\",\"staff:read\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         -- H3 deny-by-default: a migrated Manager HAS the org-wide row the old
         -- absent row implied (20261227_staff_assignment_backfill.sql), so the
         -- fixture models post-backfill state rather than a row-less account.
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-manager', 'role-manager', 'global', 'all', 'all', 'organization', NULL);",
    );
    let ctx = bridge.ctx();
    let dto = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-authored-sub".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect("a subset authored role must stay assignable by Manager");
    assert_eq!(dto.role_id, "role-authored-sub");
}

#[tokio::test]
async fn scoped_update_staff_allows_admin_resetting_admin_pin() {
    // Legitimate flow the subset rule must not break: Admin editing a
    // peer Admin (current and target grants equal the caller's).
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-admin2', 'admin2', 'hash', 'Admin Two', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge =
        scoped_state_with_token(conn, "admin-token", "user-admin", "role-admin", "store-a");
    let ctx = bridge.ctx();
    let dto = update_staff_scoped(
        "admin-token".into(),
        UpdateStaffScopedArgs {
            id: "user-admin2".into(),
            username: "admin2".into(),
            display_name: "Admin Two".into(),
            role_id: "role-admin".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect("Admin must still be able to reset a peer Admin PIN");
    assert_eq!(dto.role_id, "role-admin");
    let db = ctx.lock_global().await;
    let admin2 = Store::new(&db).get_user("user-admin2").unwrap().unwrap();
    assert_ne!(admin2.pin_hash, "hash");
}

#[tokio::test]
async fn scoped_update_staff_denies_self_promotion() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    );
    let ctx = bridge.ctx();
    // Manager edits their OWN role → denied (no self-promotion), even
    // though the assignment to role-manager is itself harmless.
    let result = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-manager".into(),
            username: "manager".into(),
            display_name: "Manager".into(),
            role_id: "role-owner".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_update_staff_protects_last_active_owner() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    // Owner is the only active owner → cannot demote or deactivate self.
    let result = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-owner".into(),
            username: "owner".into(),
            display_name: "Owner".into(),
            role_id: "role-owner".into(),
            is_active: false,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "last active Owner must not be deactivated"
    );
}

/// STAFF-10 branch pin: the self-deactivation guard must fire on its own —
/// the last-owner test above is satisfied by EITHER branch (both return
/// `PermissionDenied`), so removing the last-owner check would not be
/// caught there. Here the caller is not an Owner at all: only the
/// self-deactivation rule can reject this update.
#[tokio::test]
async fn scoped_update_staff_denies_self_deactivation_by_manager() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hr', 'HR', 'Staff updater', '[\"staff:update\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hr', 'hr', 'hash', 'HR Admin', 'role-hr', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_state_with_token(conn, "hr-token", "user-hr", "role-hr", "store-a");
    let ctx = bridge.ctx();
    // HR admin deactivates their OWN account, role unchanged.
    let result = update_staff_scoped(
        "hr-token".into(),
        UpdateStaffScopedArgs {
            id: "user-hr".into(),
            username: "hr".into(),
            display_name: "HR Admin".into(),
            role_id: "role-hr".into(),
            is_active: false,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    match result {
        Err(BridgeError::PermissionDenied(msg)) => {
            assert!(
                msg.contains("your own account"),
                "expected the self-deactivation message, got: {msg}"
            );
        }
        other => panic!(
            "expected self-deactivation denial, got ok={}",
            other.is_ok()
        ),
    }
}

/// Last-owner branch pin: caller is a non-Owner admin who legitimately
/// holds `staff:manage_roles` (so the Owner-role gate passes) editing a
/// DIFFERENT user — the self-change guard cannot fire. Only the
/// last-active-Owner protection can reject this update.
#[tokio::test]
async fn scoped_update_staff_protects_last_owner_from_other_admin() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hrboss', 'HR Boss', 'Can manage staff incl. roles', '[\"staff:update\",\"staff:manage_roles\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hrboss', 'hrboss', 'hash', 'HR Boss', 'role-hrboss', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "hrboss-token",
        "user-hrboss",
        "role-hrboss",
        "store-a",
    );
    let ctx = bridge.ctx();
    // Admin deactivates the ONLY active Owner (caller is not an Owner).
    let result = update_staff_scoped(
        "hrboss-token".into(),
        UpdateStaffScopedArgs {
            id: "user-owner".into(),
            username: "owner".into(),
            display_name: "Owner".into(),
            role_id: "role-owner".into(),
            is_active: false,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    match result {
        Err(BridgeError::PermissionDenied(msg)) => {
            assert!(
                msg.contains("last active Owner"),
                "expected the last-owner message, got: {msg}"
            );
        }
        other => panic!(
            "expected last-owner protection denial, got ok={}",
            other.is_ok()
        ),
    }
}

// ── STAFF-03 — PIN rotation ───────────────────────────────────────

#[tokio::test]
async fn scoped_update_staff_rotates_pin_when_provided() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(result.username, "cashier");

    // The PIN hash must have changed from the seeded 'hash'.
    let db = ctx.lock_global().await;
    let user = Store::new(&db).get_user("user-cashier").unwrap().unwrap();
    assert_ne!(user.pin_hash, "hash");
}

#[tokio::test]
async fn scoped_update_staff_pin_rotation_invalidates_sessions() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    // A stale session for the cashier whose PIN we rotate.
    bridge.sessions().write().unwrap().insert(
        "cashier-old-session".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .unwrap();

    // The old cashier session must be gone (invalidated by the rotation).
    let st = &ctx;
    assert!(matches!(
        st.resolve_session("cashier-old-session"),
        Err(BridgeError::InvalidSession)
    ));
    // The owner session survives (different user).
    assert!(st.resolve_session("owner-token").is_ok());
}

#[tokio::test]
async fn scoped_update_staff_self_rotation_preserves_callers_session() {
    // An Owner rotating their OWN PIN must keep their current session:
    // the UI immediately reloads with the same token after the update.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    // Another terminal session for the same owner (issued under the old
    // PIN) SHOULD be invalidated.
    bridge.sessions().write().unwrap().insert(
        "owner-stale-terminal".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-2".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-owner".into(),
            username: "owner".into(),
            display_name: "Owner".into(),
            role_id: "role-owner".into(),
            is_active: true,
            pin: Some("4321".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .unwrap();

    let st = &ctx;
    // Current session survives so the UI can continue working.
    assert!(st.resolve_session("owner-token").is_ok());
    // Stale terminal session is gone.
    assert!(matches!(
        st.resolve_session("owner-stale-terminal"),
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn scoped_update_staff_writes_assignment_scope_atomically() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            // ADR #35 D5 (spec 0048): scoped assignment with explicit
            // all/list per dimension — `retail-pos` is FK-valid (seeded
            // by migration 128), branch ids are locations ids.
            assignment: Some(AssignmentArgs {
                scope_mode: "scoped".into(),
                branches_all: false,
                branch_ids: vec!["store-a".into()],
                workspaces_all: false,
                workspace_keys: vec!["retail-pos".into()],
                scope_type: None,
                scope_id: None,
            }),
        },
        &ctx,
    )
    .await
    .unwrap();

    let db = ctx.lock_global().await;
    let assignment = Store::new(&db)
        .assignment_for_user("user-cashier")
        .unwrap()
        .expect("assignment");
    assert_eq!(assignment.scope_mode, ScopeMode::Scoped);
    assert!(!assignment.branches_all && !assignment.workspaces_all);
    assert_eq!(assignment.branches, vec!["store-a"]);
    assert_eq!(assignment.workspaces, vec!["retail-pos"]);
}

/// ADR #47 slice 3: the staff-update IPC now carries the resource axis, so
/// an owner can bind a manager to a single location — and the gate slice 2
/// installed then enforces it end to end (deny on the other location).
#[tokio::test]
async fn scoped_update_staff_writes_location_scoped_assignment() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: Some(AssignmentArgs {
                scope_mode: "global".into(),
                branches_all: true,
                branch_ids: vec![],
                workspaces_all: true,
                workspace_keys: vec![],
                scope_type: Some("location".into()),
                scope_id: Some("loc-a".into()),
            }),
        },
        &ctx,
    )
    .await
    .unwrap();

    let db = ctx.lock_global().await;
    let assignment = Store::new(&db)
        .assignment_for_user("user-cashier")
        .unwrap()
        .expect("assignment");
    assert_eq!(assignment.scope_type, Some(ScopeType::Location));
    assert_eq!(assignment.scope_id.as_deref(), Some("loc-a"));
    assert_eq!(assignment.scope_mode, ScopeMode::Global);
    // The 0048 axis was written alongside it (global mode = all/all).
    assert!(assignment.branches_all && assignment.workspaces_all);
}

/// A narrowed assignment row without its resource id is rejected with a
/// typed Invalid error before any write happens.
#[tokio::test]
async fn scoped_update_staff_rejects_location_scope_without_id() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: Some(AssignmentArgs {
                scope_mode: "global".into(),
                branches_all: true,
                branch_ids: vec![],
                workspaces_all: true,
                workspace_keys: vec![],
                scope_type: Some("location".into()),
                scope_id: None,
            }),
        },
        &ctx,
    )
    .await;

    assert!(matches!(result, Err(BridgeError::Invalid(_))));
}

#[tokio::test]
async fn scoped_update_staff_pin_rotation_clears_login_attempts() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    // Simulate an accumulated lockout for the cashier.
    let _ = Store::new(&conn).record_login_attempt("cashier", 3, 60);
    let _ = Store::new(&conn).record_login_attempt("cashier", 3, 60);
    let _ = Store::new(&conn).record_login_attempt("cashier", 3, 60);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .unwrap();

    // The lockout must be cleared — a fresh attempt should succeed.
    let db = ctx.lock_global().await;
    let remaining = Store::new(&db)
        .record_login_attempt("cashier", 3, 60)
        .unwrap();
    assert!(remaining.is_ok(), "lockout should be cleared");
}

#[tokio::test]
async fn scoped_update_staff_pin_rotation_never_touches_other_users_sessions() {
    // Isolation guard: rotating one user's PIN must only invalidate that
    // user's own stale sessions — never a different user's active session.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    // A third user (manager) with an active session on another terminal.
    // DB row id is a generated UUID — the session below keys off
    // "user-manager" in the in-memory session store, which is what
    // resolve_session validates (mirrors the self-rotation test).
    Store::new(&conn)
        .create_user("manager", "hash", "Manager", "role-owner")
        .unwrap();
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    // Target user's stale terminal (issued under the old PIN).
    bridge.sessions().write().unwrap().insert(
        "cashier-stale-terminal".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-lite".into(),
            "terminal-2".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    // A DIFFERENT user's active session — must survive the rotation.
    bridge.sessions().write().unwrap().insert(
        "manager-token".into(),
        SessionContext::new(
            "user-manager".into(),
            "role-owner".into(),
            "terminal-3".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .unwrap();

    let st = &ctx;
    // Target's stale session is gone.
    assert!(matches!(
        st.resolve_session("cashier-stale-terminal"),
        Err(BridgeError::InvalidSession)
    ));
    // Caller's session survives (UI reload path).
    assert!(st.resolve_session("owner-token").is_ok());
    // The other user's session is completely untouched.
    assert!(st.resolve_session("manager-token").is_ok());
}

#[tokio::test]
async fn scoped_update_staff_rejects_short_pin() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: Some("12".into()),
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(matches!(result, Err(BridgeError::Invalid(_))));
}

#[tokio::test]
async fn scoped_list_staff_requires_staff_read() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge = scoped_state_with_token(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = list_staff_scoped("cashier-token".into(), &ctx).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_list_roles_requires_staff_read() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge = scoped_state_with_token(
        conn,
        "cashier-token",
        "user-cashier",
        "role-lite",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = list_roles_scoped("cashier-token".into(), &ctx).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_list_roles_carries_each_roles_granted_permission_keys() {
    // The staff screen shows what each role can do — the role listing
    // must carry the granted keys verbatim (Owner = global wildcard,
    // a narrow custom role = its exact grants).
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let roles = list_roles_scoped("owner-token".into(), &ctx).await.unwrap();
    let owner = roles.iter().find(|r| r.id == "role-owner").unwrap();
    assert_eq!(owner.permissions, vec!["*"]);
    let lite = roles.iter().find(|r| r.id == "role-lite").unwrap();
    assert_eq!(lite.permissions, vec!["sales:view"]);
}

#[tokio::test]
async fn scoped_list_staff_lists_global_identity_db() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let staff = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
    let names: Vec<&str> = staff.iter().map(|s| s.username.as_str()).collect();
    assert!(names.contains(&"owner"));
    assert!(names.contains(&"cashier"));
}

/// ASSIGNMENT-CORRUPT-RENDERS-AS-GLOBAL-01: the staff list used to show a user whose
/// assignment row cannot be read as `global` all/all — the widest scope there is — while
/// the gates deny that same row. Missing and unreadable must not look the same on screen.
#[tokio::test]
async fn scoped_list_staff_marks_an_unreadable_assignment_as_such() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
         VALUES ('user-cashier', 'role-lite', 'scoped', 'all', 'all')",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET scope_mode = 'branch' WHERE user_id = 'user-cashier'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();

    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    let staff = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();

    let cashier = staff.iter().find(|s| s.username == "cashier").unwrap();
    assert_eq!(
        cashier.assignment.scope_mode, "unreadable",
        "an unreadable row must not render as global"
    );
    assert!(
        !cashier.assignment.branches_all && !cashier.assignment.workspaces_all,
        "nothing about an unreadable row may render as all"
    );
    // The legacy path is unchanged: no row at all still means global all/all.
    let owner = staff.iter().find(|s| s.username == "owner").unwrap();
    assert_eq!(owner.assignment.scope_mode, "global");
    assert!(owner.assignment.branches_all && owner.assignment.workspaces_all);
}

// ── STAFF-04 — two-store isolation ────────────────────────────────

#[tokio::test]
async fn scoped_staff_commands_use_global_identity_db_for_any_store() {
    // Users/roles are global; store-scoped DBs have no users. A session
    // bound to store B must still resolve the caller from the GLOBAL
    // identity DB (not fail with "user not found" from an empty store
    // DB), and must not observe store A's business data.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    // Pro tier so the staff-creation quota (C1.1) has headroom.
    seed_subscription_tier(&conn, "pro");
    let bridge = TestBridge::new().with_conn(conn);
    for (token, store_id) in [("owner-token-a", "store-a"), ("owner-token-b", "store-b")] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    let ctx = bridge.ctx();

    // Store B's session can create staff (identity + roles are global).
    let created = create_staff_scoped(
        "owner-token-b".into(),
        CreateStaffScopedArgs {
            username: "storeb-cashier".into(),
            pin: "1234".into(),
            display_name: "Store B Cashier".into(),
            role_id: "role-staff".into(),
            profile: complete_profile_args(),
            assignment: None,
        },
        &ctx,
    )
    .await;
    // Release: staff.rs:1210 verifies the seeded row signature BEFORE the tier gate
    // and before any write, so this refusal is not the staff-quota answer the
    // fixture is about and there is no DTO to read.
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&bridge, created, "pro").await;
        return;
    }
    let created = created.unwrap();
    assert_eq!(created.username, "storeb-cashier");

    // Store A's session sees the same global identity set (no cross-store
    // leakage of business data — staff identity is intentionally shared).
    let staff = list_staff_scoped("owner-token-a".into(), &ctx)
        .await
        .unwrap();
    let names: Vec<&str> = staff.iter().map(|s| s.username.as_str()).collect();
    assert!(names.contains(&"storeb-cashier"));
}

// ── BootstrapOwnerArgs ──────────────────────────────────────────────

#[test]
fn bootstrap_owner_args_deserialize() {
    let json = r##"{"username":"owner1","pin":"1234","display_name":"Store Owner"}"##;
    let args: BootstrapOwnerArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.username, "owner1");
    assert_eq!(args.pin, "1234");
    assert_eq!(args.display_name, "Store Owner");
}

#[test]
fn bootstrap_owner_args_debug() {
    let args = BootstrapOwnerArgs {
        username: "adm".into(),
        pin: "0000".into(),
        display_name: "Admin".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("adm"));
    assert!(d.contains("Admin"));
}

#[test]
fn bootstrap_owner_result_serialize() {
    let result = BootstrapOwnerResult {
        session: kasirmu_core::auth::LoginSession {
            user_id: "u1".into(),
            display_name: "Owner".into(),
            role_name: "Owner".into(),
            role_id: "role-owner".into(),
            permissions: vec!["*".into()],
        },
        picker_ticket: String::default(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["session"]["user_id"], "u1");
    assert_eq!(json["session"]["role_name"], "Owner");
    assert_eq!(json["session"]["permissions"], serde_json::json!(["*"]));
}

#[test]
fn bootstrap_owner_result_debug() {
    let result = BootstrapOwnerResult {
        session: kasirmu_core::auth::LoginSession {
            user_id: "u2".into(),
            display_name: "Alice".into(),
            role_name: "Owner".into(),
            role_id: "role-owner".into(),
            permissions: vec![],
        },
        picker_ticket: String::default(),
    };
    let d = format!("{result:?}");
    assert!(d.contains("Alice"));
}

// ── BootstrapOwner logic tests ─────────────────────────────────────

use rusqlite::Connection;

fn fresh_conn() -> Connection {
    crate::testing::temp_conn()
}

#[test]
fn bootstrap_owner_creates_user_with_owner_role() {
    let conn = fresh_conn();
    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        pin: "1234".into(),
        display_name: "Store Owner".into(),
    };

    let result = run_bootstrap_owner(&conn, &args).unwrap();

    assert_eq!(result.session.display_name, "Store Owner");
    assert_eq!(result.session.role_name, "Owner");
    assert_eq!(result.session.role_id, "role-owner");
    assert_ne!(result.session.user_id, "");

    // Verify directly via Store.
    let store = Store::new(&conn);
    let users = store.list_users().unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].username, "owner");
    assert_eq!(users[0].display_name, "Store Owner");
    assert_eq!(users[0].role_id, "role-owner");
    assert!(users[0].is_active);
}

#[test]
fn bootstrap_owner_rejects_when_users_exist() {
    let conn = fresh_conn();
    // Seed a user directly to simulate existing staff.
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    store
        .create_user("existing", "hash", "Existing", "role-staff")
        .unwrap();

    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        pin: "1234".into(),
        display_name: "Owner".into(),
    };

    let err = run_bootstrap_owner(&conn, &args).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("already exist")));
}

#[test]
fn bootstrap_owner_rejects_empty_username() {
    let conn = fresh_conn();
    let args = BootstrapOwnerArgs {
        username: "  ".into(),
        pin: "1234".into(),
        display_name: "Owner".into(),
    };

    let err = run_bootstrap_owner(&conn, &args).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("username")));
}

#[test]
fn bootstrap_owner_rejects_empty_display_name() {
    let conn = fresh_conn();
    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        pin: "1234".into(),
        display_name: "  ".into(),
    };

    let err = run_bootstrap_owner(&conn, &args).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("display_name")));
}

#[test]
fn bootstrap_owner_rejects_short_pin() {
    let conn = fresh_conn();
    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        pin: "12".into(),
        display_name: "Owner".into(),
    };

    let err = run_bootstrap_owner(&conn, &args).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(msg) if msg.contains("pin")));
}

#[test]
fn bootstrap_owner_lowercases_username() {
    let conn = fresh_conn();
    let args = BootstrapOwnerArgs {
        username: "StoreOwner".into(),
        pin: "1234".into(),
        display_name: "Store Owner".into(),
    };

    let result = run_bootstrap_owner(&conn, &args).unwrap();
    assert_eq!(result.session.display_name, "Store Owner");

    // Username should be lowercased.
    let store = Store::new(&conn);
    let user = store.get_user_by_username("storeowner").unwrap().unwrap();
    assert_eq!(user.display_name, "Store Owner");
}

#[test]
fn bootstrap_owner_session_matches_user() {
    let conn = fresh_conn();
    let args = BootstrapOwnerArgs {
        username: "admin".into(),
        pin: "9999".into(),
        display_name: "Admin".into(),
    };

    let result = run_bootstrap_owner(&conn, &args).unwrap();

    // The returned session user_id should match the created user.
    let store = Store::new(&conn);
    let user = store.get_user(&result.session.user_id).unwrap().unwrap();
    assert_eq!(user.username, "admin");
    assert_eq!(user.display_name, "Admin");

    // The role name should be resolved from the DB.
    let role = store.get_role("role-owner").unwrap().unwrap();
    assert_eq!(result.session.role_id, role.id);
    assert_eq!(result.session.role_name, role.name);
}

#[tokio::test]
async fn update_staff_scoped_allows_manager_updating_staff() {
    // STAFF-02 positive path: the Manager preset grants STAFF_UPDATE.
    // A manager editing a staff member's display name must succeed
    // (the role hierarchy allows it — target is not Owner, not self).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         -- H3 deny-by-default: the Manager holds the org-wide row the backfill
         -- migration gives every migrated user (20261227_staff_assignment_backfill.sql).
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-manager', 'role-manager', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "manager-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Updated Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(result.username, "cashier");
    assert_eq!(result.display_name, "Updated Cashier");
    assert_eq!(result.role_id, "role-lite");
}

// ── C1.1: the staff cap's REACTIVATION door ─────────────────────────
//
// `create_staff_scoped` caps active team members; switching a member back ON
// adds exactly the same row to exactly the same count, so it walks the same
// gate. These fixtures seed the state the create leg produces with SQL (the
// established shape in this file) so the reactivation gate is pinned without
// depending on the seeded licence row: the count is what the gate reads.
//
// The product sequence this closes is deactivate -> create -> reactivate. Each
// step is individually allowed — deactivating frees the slot and creating fills
// it — and only the last one exceeds the plan.

/// A second staff member, inactive, so a reactivation has a target while the
/// cap is already full.
fn insert_inactive_staff(conn: &rusqlite::Connection, id: &str) {
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', 'Dana', 'role-lite', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![id],
    )
    .unwrap();
}

#[tokio::test]
async fn scoped_update_staff_reactivation_blocked_at_free_tier_staff_limit() {
    // Free allows 1 active staff and the owner is exempt. `user-cashier` is
    // active (count 1, at the cap); `user-dana` is inactive, which is what a
    // deactivate-then-create round leaves behind. Reactivating dana is the
    // over-cap write and must be refused with the SAME error create returns.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    insert_inactive_staff(&conn, "user-dana");
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    let err = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-dana".into(),
            username: "user-dana".into(),
            display_name: "Dana".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect_err("reactivating on a full Free plan must be refused");
    match err {
        BridgeError::Core { sub_kind, message } => {
            assert!(matches!(
                sub_kind,
                kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded
            ));
            assert!(message.contains("allows maximum 1 staff users"));
        }
        other => panic!("expected subscription-limit error, got {other:?}"),
    }

    // Nothing moved: the refused reactivation must not have activated the row.
    let db = ctx.lock_global().await;
    assert!(
        !Store::new(&db)
            .get_user("user-dana")
            .unwrap()
            .expect("dana")
            .is_active
    );
    assert_eq!(Store::new(&db).count_staff_users().unwrap(), 1);
}

#[tokio::test]
async fn scoped_update_staff_reactivation_allowed_with_headroom() {
    // The fix must not over-block: with room on the plan the same call
    // succeeds, which is what makes the refusal above a cap verdict rather
    // than a blanket refusal of reactivations.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    insert_inactive_staff(&conn, "user-dana");
    // Plus allows 5 staff; only the cashier is active.
    seed_subscription_tier(&conn, "plus");
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    let result = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-dana".into(),
            username: "user-dana".into(),
            display_name: "Dana".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    let dto = match result {
        Ok(dto) => dto,
        // Release: the seeded Plus row carries the bootstrap sentinel and does
        // not verify, so the gate refuses at the signature before the cap is
        // consulted and there is no DTO to read.
        Err(err) if !seeded_row_reaches_a_paid_tier() => {
            let _ = err;
            return;
        }
        Err(err) => panic!("reactivating under the cap must succeed: {err:?}"),
    };
    assert!(dto.is_active);
    let db = ctx.lock_global().await;
    assert_eq!(Store::new(&db).count_staff_users().unwrap(), 2);
}

#[tokio::test]
async fn scoped_update_staff_edit_of_an_active_member_is_not_blocked_at_the_cap() {
    // Requirement that keeps the fix usable: an edit of an already-active
    // member does not grow the counted set, so a plan at its cap must still
    // accept it. Only the INACTIVE -> ACTIVE transition is gated.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    // user-cashier is active and the Free plan (limit 1) is already full.
    let dto = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier Renamed".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect("an active member's edit must not be refused at the cap");
    assert_eq!(dto.display_name, "Cashier Renamed");
    assert!(dto.is_active);

    // And a deactivation at the cap is likewise accepted — it shrinks the set.
    let dto = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier Renamed".into(),
            role_id: "role-lite".into(),
            is_active: false,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect("deactivating must not be refused at the cap");
    assert!(!dto.is_active);
}

#[tokio::test]
async fn scoped_update_staff_reactivation_after_restore_is_refused_at_the_cap() {
    // The trash leg: a restore correctly returns the member INACTIVE, so the
    // reactivation that follows is the step that has to be gated. Restoring
    // and then switching back on must not be a way around the cap.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    deactivate_cashier(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    delete_staff_scoped(&ctx, "user-cashier", "owner-token")
        .await
        .expect("an inactive member may be trashed");
    let restored = restore_staff_scoped(&ctx, "user-cashier", "owner-token")
        .await
        .expect("an in-window restore must succeed");
    assert!(
        !restored.is_active,
        "restore returns the member inactive — that is the invariant that makes the next step the gated one"
    );

    // Fill the Free slot with a different active member.
    let db = ctx.lock_global().await;
    Store::new(&db)
        .create_user("dana", "hash", "Dana", "role-lite")
        .unwrap();
    assert_eq!(Store::new(&db).count_staff_users().unwrap(), 1);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let err = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect_err("reactivating after a restore on a full plan must be refused");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded,
                ..
            }
        ),
        "expected the subscription-limit error, got {err:?}"
    );
}

// ── Trash: soft delete, 90-day retention ────────────────────────────
//
// Called in the BRIDGE shape (ctx first) rather than through a
// `desktop_shaped` adapter: those adapters exist so the relocated desktop
// call sites read byte-identically, and these commands have no desktop
// predecessor. The shell shims are thin enough to read against the
// signature directly.

/// A second session for a caller other than the one `scoped_state_with_token`
/// seeded, so one caller can be denied what the other is granted.
fn insert_session(bridge: &TestBridge, token: &str, user_id: &str, role_id: &str) {
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

/// Put the seeded cashier in the state deletion requires (inactive).
fn deactivate_cashier(conn: &rusqlite::Connection) {
    conn.execute(
        "UPDATE users SET is_active = 0 WHERE id = 'user-cashier'",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn scoped_delete_staff_requires_staff_delete() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    deactivate_cashier(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    // role-lite carries sales:view only, so the cashier holds no staff:delete.
    insert_session(&bridge, "cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();

    let denied = delete_staff_scoped(&ctx, "user-owner", "cashier-token").await;
    assert!(matches!(denied, Err(BridgeError::PermissionDenied(_))));
    // And nothing moved: a denied command must not have deleted as a side effect.
    assert!(
        list_staff_trash_scoped(&ctx, "owner-token")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn scoped_delete_staff_refuses_a_member_who_is_still_active() {
    // soft_delete_user owns this rule; the command must not paper over it with
    // a friendlier error, and the UI only offers the action on an inactive card
    // for the same reason.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    let err = delete_staff_scoped(&ctx, "user-cashier", "owner-token").await;
    // The typed Validation reaches the wire as a Core error carrying its
    // message, so the words core chose are what a caller can assert against.
    assert!(
        matches!(
            &err,
            Err(BridgeError::Core { message, .. }) if message.contains("deactivate this member")
        ),
        "expected the active-account refusal, got {err:?}"
    );
}

#[tokio::test]
async fn scoped_delete_staff_trashes_the_member_and_ends_their_session() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    deactivate_cashier(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    insert_session(&bridge, "cashier-token", "user-cashier", "role-lite");
    let ctx = bridge.ctx();

    delete_staff_scoped(&ctx, "user-cashier", "owner-token")
        .await
        .unwrap();

    // Off the roster and in the trash, carrying the instant it entered.
    let roster = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
    assert!(roster.iter().all(|m| m.id != "user-cashier"));
    let trash = list_staff_trash_scoped(&ctx, "owner-token").await.unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].id, "user-cashier");
    assert!(trash[0].deleted_at.is_some());
    assert!(!trash[0].is_active);

    // The eviction ends the member's access on THIS host at once, rather than
    // at the next 30s account revalidation.
    assert!(matches!(
        ctx.resolve_session("cashier-token"),
        Err(BridgeError::InvalidSession)
    ));
    // The caller who did the deleting keeps their own session.
    assert!(ctx.resolve_session("owner-token").is_ok());
}

#[tokio::test]
async fn scoped_restore_staff_returns_them_inactive() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    deactivate_cashier(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    delete_staff_scoped(&ctx, "user-cashier", "owner-token")
        .await
        .unwrap();

    let restored = restore_staff_scoped(&ctx, "user-cashier", "owner-token")
        .await
        .unwrap();
    // Back on the roster INACTIVE — restoring must not re-grant access.
    assert!(!restored.is_active);
    assert!(restored.deleted_at.is_none());
    let roster = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
    assert!(roster.iter().any(|m| m.id == "user-cashier"));
    assert!(
        list_staff_trash_scoped(&ctx, "owner-token")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn scoped_role_trash_round_trip_keeps_the_row_restorable() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    // An authored role nothing references: soft_delete_role refuses a preset id
    // and any role a holder still points at, which is what keeps the trash safe
    // to purge by DELETE.
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-temp', 'Temp', 'throwaway', '[]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    crate::staff::delete_role_scoped(&ctx, "role-temp", "owner-token")
        .await
        .unwrap();
    assert!(
        list_roles_scoped("owner-token".into(), &ctx)
            .await
            .unwrap()
            .iter()
            .all(|r| r.id != "role-temp")
    );
    let trash = list_role_trash_scoped(&ctx, "owner-token").await.unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].id, "role-temp");
    assert!(trash[0].deleted_at.is_some());

    let restored = restore_role_scoped(&ctx, "role-temp", "owner-token")
        .await
        .unwrap();
    assert_eq!(restored.id, "role-temp");
    assert!(restored.deleted_at.is_none());
    assert!(
        list_roles_scoped("owner-token".into(), &ctx)
            .await
            .unwrap()
            .iter()
            .any(|r| r.id == "role-temp")
    );
}

// -- a roster read that fails must not come back as a roster of blanks --

/// `list_staff_scoped` makes three reads per member — the profile, the
/// assignment, and the badge code — and all three used to swallow their error
/// (`.ok().flatten()`, `.unwrap_or(None)`). A failure anywhere in the loop
/// therefore returned a roster that still LOOKED populated while every entry
/// carried a blank profile and a blank staff code: a wrong answer presented as a
/// right one, with nothing to tell the operator. The same three reads appear
/// again in `restore_staff_scoped` and `list_staff_trash_scoped`.
///
/// The pin drops `users.index_id`, which `get_staff_code` reads and `list_users`
/// does not, so the loop is entered and its later read fails. The roster must
/// REFUSE rather than degrade to blanks.
#[tokio::test]
async fn a_failed_roster_read_refuses_instead_of_listing_blanks() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    // Prove the happy path first, so the failure below is the only change.
    let roster = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
    assert!(
        !roster.is_empty(),
        "the seed must put someone on the roster"
    );

    // `index_id` is what `get_staff_code` reads; dropping it makes that read
    // fail without disturbing `list_users`, which does not select the column.
    // SQLite refuses `DROP COLUMN` while an index covers it, so the index goes
    // first.
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "DROP INDEX idx_users_tenant_index_id; \
             ALTER TABLE users DROP COLUMN index_id;",
        )
        .expect("dropping index_id and the index over it");
    }

    let err = list_staff_scoped("owner-token".into(), &ctx)
        .await
        .expect_err("a failed per-member read must not become a blank roster");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected the read failure to surface, got {err:?}"
    );
}

// ── M5 — an authored role may only grant what its author holds ───────
//
// The defect: `staff:manage_roles` gates "may author roles", and nothing
// compared the ROLE'S grants to the AUTHOR'S. A branch manager holding that one
// key could mint a role carrying `sales:refund` (or `staff:manage_roles`
// itself) and hand it to an accomplice. `sales:refund` is the registered,
// sensitive stand-in for the defect's refunds permission: it is in the registry
// (`platform-core/src/permission_registry.rs`) and refused under a family
// wildcard, so it must be named exactly.

/// A registered, sensitive permission key the narrow author role below lacks.
const REFUND_KEY: &str = "sales:refund";

fn role_grant_keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_string()).collect()
}

fn role_create_args(name: &str, keys: &[&str]) -> CreateRoleArgs {
    CreateRoleArgs {
        name: name.into(),
        description: "authored in a test".into(),
        permissions: role_grant_keys(keys),
    }
}

fn role_update_args(id: &str, name: &str, keys: &[&str]) -> UpdateRoleArgs {
    UpdateRoleArgs {
        id: id.into(),
        name: name.into(),
        description: "authored in a test".into(),
        permissions: role_grant_keys(keys),
    }
}

/// Seed the presets plus a narrow custom authoring role and its user, and
/// install that user's session.
///
/// The caller's grants are EXACTLY `caller_grants`: a preset is too broad for
/// this (Manager already holds `sales:refund`), and the whole point is a caller
/// who may author roles but not grant this key.
fn role_author_bridge(caller_grants: &[&str], extra_sql: &str) -> TestBridge {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    let grants = serde_json::to_string(caller_grants).unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-author', 'Author', 'Role authoring manager', ?1,
                 '2026-12-26T00:00:00.000Z', '2026-12-26T00:00:00.000Z')",
        rusqlite::params![grants],
    )
    .unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-author', 'author', 'hash', 'Author', 'role-author', 1, '2026-12-26T00:00:00.000Z', '2026-12-26T00:00:00.000Z');
         {extra_sql}"
    ))
    .unwrap();
    scoped_state_with_token(
        conn,
        "author-token",
        "user-author",
        "role-author",
        "store-a",
    )
}

/// The stored grant set of a role, read through the same parser enforcement
/// uses.
async fn stored_role_keys(ctx: &crate::ctx::BridgeCtx<'_>, id: &str) -> Vec<String> {
    let db = ctx.lock_global().await;
    Store::new(&db)
        .get_role(id)
        .unwrap()
        .expect("role row must exist")
        .permission_keys()
}

/// Audit rows matching an action, optionally narrowed to one target id.
fn audit_rows(conn: &Connection, action: &str, target_id: Option<&str>) -> Vec<AuditEntry> {
    Store::new(conn)
        .list_audit_entries(200, 0)
        .expect("reading the audit log")
        .into_iter()
        .filter(|entry| {
            entry.action == action
                && target_id.is_none_or(|id| entry.target_id.as_deref() == Some(id))
        })
        .collect()
}

#[tokio::test]
async fn role_create_refuses_a_grant_the_caller_lacks_and_writes_nothing() {
    let bridge = role_author_bridge(&["staff:read", "staff:manage_roles", "sales:view"], "");
    let ctx = bridge.ctx();
    let result = create_role_scoped(
        "author-token".into(),
        role_create_args(
            "Refund approver",
            &["sales:view", REFUND_KEY, "settings:edit"],
        ),
        &ctx,
    )
    .await;

    match result {
        Err(BridgeError::PermissionDenied(msg)) => {
            assert!(
                msg.contains(REFUND_KEY),
                "the refusal must name the key the caller asked for: {msg}"
            );
            assert!(
                !msg.contains("settings:edit"),
                "the refusal names ONE missing key, not the whole missing set: {msg}"
            );
            assert!(
                !msg.contains("staff:manage_roles"),
                "the refusal must not enumerate the caller's own grants: {msg}"
            );
        }
        other => panic!("expected the grant-ceiling refusal, got {other:?}"),
    }

    let db = ctx.lock_global().await;
    assert!(
        Store::new(&db)
            .list_roles()
            .unwrap()
            .iter()
            .all(|role| role.name != "Refund approver"),
        "a refused authoring must write no role row"
    );
    assert!(
        audit_rows(&db, ROLE_AUDIT_CREATE, None).is_empty(),
        "a refused authoring must write no audit row"
    );
}

#[tokio::test]
async fn role_create_allows_a_grant_the_caller_holds_and_audits_the_delta() {
    // The caller holds the very key it asks to grant: allowed, and audited.
    let bridge = role_author_bridge(
        &["staff:read", "staff:manage_roles", "sales:view", REFUND_KEY],
        "",
    );
    let ctx = bridge.ctx();
    let dto = create_role_scoped(
        "author-token".into(),
        role_create_args("Refund approver", &["sales:view", REFUND_KEY]),
        &ctx,
    )
    .await
    .expect("the author holds every requested key");

    let db = ctx.lock_global().await;
    let rows = audit_rows(&db, ROLE_AUDIT_CREATE, Some(&dto.id));
    assert_eq!(rows.len(), 1, "exactly one role.create row");
    let row = &rows[0];
    assert_eq!(row.user_id, "user-author", "the actor is recorded");
    assert_eq!(row.target_type.as_deref(), Some("role"));
    assert_eq!(row.outcome, "success");
    assert!(
        row.details.contains(REFUND_KEY),
        "the delta names the granted key: {}",
        row.details
    );
}

#[tokio::test]
async fn role_update_refuses_adding_a_grant_the_caller_lacks() {
    let bridge = role_author_bridge(
        &["staff:read", "staff:manage_roles", "sales:view"],
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-funded', 'Funded', 'Existing role', '[\"sales:view\"]',
             '2026-12-26T00:00:00.000Z', '2026-12-26T00:00:00.000Z');",
    );
    let ctx = bridge.ctx();
    let result = update_role_scoped(
        "author-token".into(),
        role_update_args("role-funded", "Funded", &["sales:view", REFUND_KEY]),
        &ctx,
    )
    .await;

    match result {
        Err(BridgeError::PermissionDenied(msg)) => assert!(
            msg.contains(REFUND_KEY),
            "the refusal must name the key the caller asked to add: {msg}"
        ),
        other => panic!("expected the grant-ceiling refusal, got {other:?}"),
    }

    assert_eq!(
        stored_role_keys(&ctx, "role-funded").await,
        role_grant_keys(&["sales:view"]),
        "the refused update must not reach the role row"
    );
    let db = ctx.lock_global().await;
    assert!(
        audit_rows(&db, ROLE_AUDIT_UPDATE, Some("role-funded")).is_empty(),
        "a refused update must write no audit row"
    );
}

#[tokio::test]
async fn role_update_allows_removing_a_grant_the_caller_lacks() {
    // The comparison is the REQUESTED final set, not the role's current one:
    // taking away a key the author does not hold shrinks the role and must pass.
    let bridge = role_author_bridge(
        &["staff:read", "staff:manage_roles", "sales:view"],
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-funded', 'Funded', 'Existing role', '[\"sales:view\",\"sales:refund\"]',
             '2026-12-26T00:00:00.000Z', '2026-12-26T00:00:00.000Z');",
    );
    let ctx = bridge.ctx();
    update_role_scoped(
        "author-token".into(),
        role_update_args("role-funded", "Funded", &["sales:view"]),
        &ctx,
    )
    .await
    .expect("removing a grant must always be allowed");

    assert_eq!(
        stored_role_keys(&ctx, "role-funded").await,
        role_grant_keys(&["sales:view"])
    );
    let db = ctx.lock_global().await;
    let rows = audit_rows(&db, ROLE_AUDIT_UPDATE, Some("role-funded"));
    assert_eq!(rows.len(), 1, "a successful update is audited once");
    assert!(
        rows[0].details.contains(REFUND_KEY),
        "the delta names the removed key: {}",
        rows[0].details
    );
}

#[tokio::test]
async fn role_update_allows_adding_a_grant_the_caller_holds() {
    let bridge = role_author_bridge(
        &["staff:read", "staff:manage_roles", "sales:view", REFUND_KEY],
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-funded', 'Funded', 'Existing role', '[\"sales:view\"]',
             '2026-12-26T00:00:00.000Z', '2026-12-26T00:00:00.000Z');",
    );
    let ctx = bridge.ctx();
    update_role_scoped(
        "author-token".into(),
        role_update_args("role-funded", "Funded", &["sales:view", REFUND_KEY]),
        &ctx,
    )
    .await
    .expect("the author holds the key it adds");

    assert_eq!(
        stored_role_keys(&ctx, "role-funded").await,
        role_grant_keys(&["sales:view", REFUND_KEY])
    );
    let db = ctx.lock_global().await;
    assert_eq!(
        audit_rows(&db, ROLE_AUDIT_UPDATE, Some("role-funded")).len(),
        1,
        "adding a held key is audited"
    );
}

#[tokio::test]
async fn role_create_owner_is_exempt_from_the_grant_ceiling() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();

    let dto = create_role_scoped(
        "owner-token".into(),
        role_create_args("Refund approver", &[REFUND_KEY]),
        &ctx,
    )
    .await
    .expect("the builtin Owner authors any registered key");

    assert_eq!(
        stored_role_keys(&ctx, &dto.id).await,
        role_grant_keys(&[REFUND_KEY])
    );
    let db = ctx.lock_global().await;
    assert_eq!(
        audit_rows(&db, ROLE_AUDIT_CREATE, Some(&dto.id)).len(),
        1,
        "the Owner's write is audited like any other"
    );
}

// ── Slice 16: remaining staff doors (refusal / CRUD / error arms) ────
//
// The doors below had adapters or happy paths only: permission keys and
// the profile read were never called, the async bootstrap wrapper was
// never driven (only its pure body), and the role/trash doors had no
// refusal arms at this layer. Each test pins the gate AND that a refusal
// writes nothing where a write was attempted.

/// Owner + lite-cashier sessions over the seeded global identity DB.
fn staff_door_bridge() -> TestBridge {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    insert_session(&bridge, "cashier-token", "user-cashier", "role-lite");
    bridge
}

#[tokio::test]
async fn staff_door_permission_keys_owner_lists_registry_others_refused() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();

    let keys = desktop_shaped::list_permission_keys_scoped("owner-token".into(), &ctx)
        .await
        .expect("owner holds staff:read");
    let read = keys
        .iter()
        .find(|k| k.key == "staff:read")
        .expect("registry carries staff:read");
    assert_eq!(read.family, "staff");
    assert!(!read.sensitive);
    assert_ne!(read.description, "");
    let refund = keys
        .iter()
        .find(|k| k.key == REFUND_KEY)
        .expect("registry carries the refund key");
    assert!(refund.sensitive, "refund must cross the wire as sensitive");
    assert!(
        keys.iter().any(|k| k.key == "staff:manage_roles"),
        "the authoring vocabulary includes its own gate key"
    );

    // Knowing the vocabulary is gated on staff:read, not open to any session.
    let denied = desktop_shaped::list_permission_keys_scoped("cashier-token".into(), &ctx).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "lite role must be refused, got {denied:?}"
    );
    let unknown = desktop_shaped::list_permission_keys_scoped("missing-token".into(), &ctx).await;
    assert!(
        matches!(unknown, Err(BridgeError::InvalidSession)),
        "unknown session must be refused first, got {unknown:?}"
    );
}

#[tokio::test]
async fn staff_door_profile_read_stamps_user_and_refuses_unknown_and_lite() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();

    let view =
        desktop_shaped::get_staff_profile_scoped("owner-token".into(), "user-cashier".into(), &ctx)
            .await
            .expect("owner holds staff:read");
    assert_eq!(view.user_id, "user-cashier", "dto carries the target id");
    assert_eq!(view.username, "cashier");
    assert_eq!(view.display_name, "Cashier");
    assert_eq!(view.national_id_masked, "****");

    let missing =
        desktop_shaped::get_staff_profile_scoped("owner-token".into(), "user-ghost".into(), &ctx)
            .await;
    assert!(
        matches!(&missing, Err(BridgeError::Invalid(msg)) if msg.contains("no such user")),
        "unknown target is Invalid, got {missing:?}"
    );

    let denied =
        desktop_shaped::get_staff_profile_scoped("cashier-token".into(), "user-owner".into(), &ctx)
            .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "lite role must not read profiles, got {denied:?}"
    );
    let unknown = desktop_shaped::get_staff_profile_scoped(
        "missing-token".into(),
        "user-cashier".into(),
        &ctx,
    )
    .await;
    assert!(matches!(unknown, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn staff_door_bootstrap_wrapper_mints_ticket_and_refuses_second_run() {
    let bridge = TestBridge::new().with_conn(crate::testing::temp_conn());
    let ctx = bridge.ctx();
    let args = BootstrapOwnerArgs {
        username: "FirstOwner".into(),
        pin: "1234".into(),
        display_name: "First Owner".into(),
    };
    let result = desktop_shaped::bootstrap_owner(
        BootstrapOwnerArgs {
            username: args.username.clone(),
            pin: args.pin.clone(),
            display_name: args.display_name.clone(),
        },
        &ctx,
    )
    .await
    .expect("fresh install bootstraps");
    assert_eq!(result.session.role_id, "role-owner");
    assert!(
        !result.picker_ticket.is_empty(),
        "the wrapper attaches the picker ticket the pure body leaves blank"
    );

    let second = desktop_shaped::bootstrap_owner(args, &ctx).await;
    assert!(
        matches!(&second, Err(BridgeError::Invalid(msg)) if msg.contains("already exist")),
        "second bootstrap must refuse, got {second:?}"
    );
}

#[test]
fn staff_door_assignment_spec_accepts_org_default_and_location_pair() {
    let org = assignment_spec(&AssignmentArgs {
        scope_mode: "global".into(),
        branches_all: true,
        workspaces_all: true,
        scope_type: Some(String::default()),
        scope_id: Some("   ".into()),
        ..AssignmentArgs::default()
    })
    .expect("empty scope_type is the org-wide default");
    assert_eq!(org.scope_mode, ScopeMode::Global);
    assert_eq!(org.scope_type, ScopeType::Organization);
    assert_eq!(org.scope_id, None, "a blank scope_id is absent, not an id");

    let location = assignment_spec(&AssignmentArgs {
        scope_mode: "scoped".into(),
        branch_ids: vec!["branch-1".into()],
        workspace_keys: vec!["pos".into()],
        scope_type: Some("location".into()),
        scope_id: Some("  loc-1  ".into()),
        ..AssignmentArgs::default()
    })
    .expect("location with an id parses");
    assert_eq!(location.scope_mode, ScopeMode::Scoped);
    assert_eq!(location.scope_type, ScopeType::Location);
    assert_eq!(location.scope_id.as_deref(), Some("loc-1"), "id is trimmed");
    assert_eq!(location.branches, vec!["branch-1"]);
    assert_eq!(location.workspaces, vec!["pos"]);
}

#[test]
fn staff_door_assignment_spec_refuses_mismatched_scope_pairs() {
    let cases: Vec<(AssignmentArgs, &str)> = vec![
        (
            AssignmentArgs {
                scope_mode: "global".into(),
                scope_type: Some("organization".into()),
                scope_id: Some("loc-1".into()),
                ..AssignmentArgs::default()
            },
            "must not carry a scope_id",
        ),
        (
            AssignmentArgs {
                scope_mode: "scoped".into(),
                scope_type: Some("legal_entity".into()),
                scope_id: None,
                ..AssignmentArgs::default()
            },
            "requires a scope_id",
        ),
        (
            AssignmentArgs {
                scope_mode: "scoped".into(),
                scope_type: Some("branch".into()),
                scope_id: Some("b-1".into()),
                ..AssignmentArgs::default()
            },
            "invalid scope_type",
        ),
        (
            AssignmentArgs {
                scope_mode: "branch".into(),
                ..AssignmentArgs::default()
            },
            "invalid scope_mode",
        ),
    ];
    for (args, needle) in cases {
        let err = assignment_spec(&args).expect_err("mismatched pair must refuse");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains(needle)),
            "expected {needle:?}, got {err:?}"
        );
    }
    assert!(matches!(
        parse_scope_mode("everywhere"),
        Err(BridgeError::Invalid(_))
    ));
    assert_eq!(parse_scope_mode("scoped").unwrap(), ScopeMode::Scoped);
}

#[test]
fn staff_door_assignment_and_member_dto_render_scoped_and_unknown_role() {
    let assignment = Assignment {
        user_id: "user-cashier".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["branch-1".into()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: None,
        scope_id: None,
    };
    let dto = assignment_dto(Some(&assignment));
    assert_eq!(dto.scope_mode, "scoped");
    assert_eq!(dto.branch_ids, vec!["branch-1"]);
    assert!(dto.workspaces_all);
    assert_eq!(
        dto.scope_type, "organization",
        "a legacy row without the resource axis renders org-wide"
    );

    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let mut user = Store::new(&conn)
        .get_user("user-cashier")
        .unwrap()
        .expect("seeded cashier");
    user.created_at = String::default();
    // No matching role row and no profile: blanks, never invented values.
    let member = to_staff_dto(&user, &[], None, Some(&assignment));
    assert_eq!(member.role_name, "");
    assert_eq!(member.created_at, None, "empty stamp renders as absent");
    assert_eq!(member.national_id_masked, "****");
    assert!(!member.is_profile_complete);
    assert_eq!(member.avatar, None);
    assert_eq!(member.deleted_at, None);
}

#[test]
fn staff_door_profile_args_into_profile_defaults_text_slots() {
    let profile = ProfileArgs {
        phone: Some("+14155550123".into()),
        email: Some("fixture@example.com".into()),
        ..ProfileArgs::default()
    }
    .into_profile();
    assert_eq!(profile.phone.as_deref(), Some("+14155550123"));
    assert_eq!(profile.email.as_deref(), Some("fixture@example.com"));
    assert_eq!(profile.job_title, "");
    assert_eq!(profile.notes, "");
    assert_eq!(profile.national_id, None);
}

#[tokio::test]
async fn staff_door_role_create_refuses_blank_name_lite_and_bad_grants() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();

    let blank = create_role_scoped("owner-token".into(), role_create_args("", &[]), &ctx).await;
    assert!(
        matches!(blank, Err(BridgeError::Invalid(_))),
        "empty name is Invalid before any write, got {blank:?}"
    );

    let denied = create_role_scoped(
        "cashier-token".into(),
        role_create_args("Sneaky", &["sales:view"]),
        &ctx,
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "lite role lacks staff:manage_roles, got {denied:?}"
    );

    let unknown = create_role_scoped(
        "missing-token".into(),
        role_create_args("Sneaky", &[]),
        &ctx,
    )
    .await;
    assert!(matches!(unknown, Err(BridgeError::InvalidSession)));

    // Unregistered grant: the ceiling passes for the Owner, core refuses.
    let bad_grant = create_role_scoped(
        "owner-token".into(),
        role_create_args("Bogus grants", &["sales:teleport"]),
        &ctx,
    )
    .await;
    assert!(
        matches!(bad_grant, Err(BridgeError::Core { .. })),
        "unregistered key must refuse core-side, got {bad_grant:?}"
    );

    // Malformed grants JSON parses as an empty request at this layer and
    // must still refuse at the core validator, never mint a role.
    let malformed = crate::staff::create_role_scoped(
        &ctx,
        "owner-token",
        &role_create_args("Malformed", &[]),
        "not json",
    )
    .await;
    assert!(
        matches!(malformed, Err(BridgeError::Core { .. })),
        "malformed grants must refuse, got {malformed:?}"
    );

    let roles = list_roles_scoped("owner-token".into(), &ctx).await.unwrap();
    assert!(
        roles
            .iter()
            .all(|r| !matches!(r.name.as_str(), "Sneaky" | "Bogus grants" | "Malformed")),
        "refused creates write no role row"
    );
}

#[tokio::test]
async fn staff_door_role_update_and_delete_refuse_preset_unknown_and_referenced() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();

    let preset_update = update_role_scoped(
        "owner-token".into(),
        role_update_args("role-owner", "Renamed owner", &["*"]),
        &ctx,
    )
    .await;
    assert!(
        matches!(preset_update, Err(BridgeError::Core { .. })),
        "preset ids are refused core-side, got {preset_update:?}"
    );

    let unknown_update = update_role_scoped(
        "owner-token".into(),
        role_update_args("role-ghost", "Ghost", &["sales:view"]),
        &ctx,
    )
    .await;
    assert!(
        matches!(unknown_update, Err(BridgeError::Core { .. })),
        "unknown role is a core NotFound, got {unknown_update:?}"
    );

    let lite_update = update_role_scoped(
        "cashier-token".into(),
        role_update_args("role-lite", "Lite", &["sales:view"]),
        &ctx,
    )
    .await;
    assert!(matches!(lite_update, Err(BridgeError::PermissionDenied(_))));

    // Delete arms, driven through the desktop-shaped adapter.
    let preset_delete =
        desktop_shaped::delete_role_scoped("owner-token".into(), "role-owner".into(), &ctx).await;
    assert!(
        matches!(preset_delete, Err(BridgeError::Core { .. })),
        "preset delete must refuse, got {preset_delete:?}"
    );
    let referenced =
        desktop_shaped::delete_role_scoped("owner-token".into(), "role-lite".into(), &ctx).await;
    assert!(
        matches!(referenced, Err(BridgeError::Core { .. })),
        "a held role must refuse deletion, got {referenced:?}"
    );
    let unknown_delete =
        desktop_shaped::delete_role_scoped("owner-token".into(), "role-ghost".into(), &ctx).await;
    assert!(matches!(unknown_delete, Err(BridgeError::Core { .. })));
    let lite_delete =
        desktop_shaped::delete_role_scoped("cashier-token".into(), "role-lite".into(), &ctx).await;
    assert!(matches!(lite_delete, Err(BridgeError::PermissionDenied(_))));
    let no_session =
        desktop_shaped::delete_role_scoped("missing-token".into(), "role-lite".into(), &ctx).await;
    assert!(matches!(no_session, Err(BridgeError::InvalidSession)));

    // Nothing moved: both roles are still live.
    let roles = list_roles_scoped("owner-token".into(), &ctx).await.unwrap();
    assert!(roles.iter().any(|r| r.id == "role-owner"));
    assert!(roles.iter().any(|r| r.id == "role-lite"));
}

#[tokio::test]
async fn staff_door_trash_reads_and_restores_refuse_lite_unknown_and_live_rows() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();

    // Staff trash is staff:delete-gated, not staff:read.
    assert!(matches!(
        list_staff_trash_scoped(&ctx, "cashier-token").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_staff_trash_scoped(&ctx, "missing-token").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        restore_staff_scoped(&ctx, "user-cashier", "cashier-token").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Restoring a member who is not in the trash (or does not exist) is a
    // core refusal, never a silent success.
    assert!(matches!(
        restore_staff_scoped(&ctx, "user-cashier", "owner-token").await,
        Err(BridgeError::Core { .. })
    ));
    assert!(matches!(
        restore_staff_scoped(&ctx, "user-ghost", "owner-token").await,
        Err(BridgeError::Core { .. })
    ));
    assert!(matches!(
        delete_staff_scoped(&ctx, "user-ghost", "owner-token").await,
        Err(BridgeError::Core { .. })
    ));
    assert!(matches!(
        delete_staff_scoped(&ctx, "user-cashier", "missing-token").await,
        Err(BridgeError::InvalidSession)
    ));

    // Role trash is staff:manage_roles-gated.
    assert!(matches!(
        list_role_trash_scoped(&ctx, "cashier-token").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_role_trash_scoped(&ctx, "missing-token").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        restore_role_scoped(&ctx, "role-lite", "cashier-token").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        restore_role_scoped(&ctx, "role-lite", "owner-token").await,
        Err(BridgeError::Core { .. })
    ));
    assert!(matches!(
        restore_role_scoped(&ctx, "role-ghost", "owner-token").await,
        Err(BridgeError::Core { .. })
    ));

    // The live roster is untouched by every refusal above.
    let roster = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
    assert_eq!(roster.len(), 2);
}

#[tokio::test]
async fn staff_door_create_staff_validation_refuses_each_blank_field() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    let base =
        |username: &str, pin: &str, display_name: &str, role_id: &str| CreateStaffScopedArgs {
            username: username.into(),
            pin: pin.into(),
            display_name: display_name.into(),
            role_id: role_id.into(),
            profile: complete_profile_args(),
            assignment: None,
        };
    for args in [
        base("   ", "1234", "New Hire", "role-lite"),
        base("newhire", "1234", "   ", "role-lite"),
        base("newhire", "123", "New Hire", "role-lite"),
        base("newhire", "1234", "New Hire", "  "),
    ] {
        let result = create_staff_scoped("owner-token".into(), args, &ctx).await;
        assert!(
            matches!(result, Err(BridgeError::Invalid(_))),
            "blank/short field must be Invalid, got {result:?}"
        );
    }

    // An unparsable assignment scope refuses before the quota/write path.
    let mut bad_scope = base("newhire", "1234", "New Hire", "role-lite");
    bad_scope.assignment = Some(AssignmentArgs {
        scope_mode: "branch".into(),
        ..AssignmentArgs::default()
    });
    let result = create_staff_scoped("owner-token".into(), bad_scope, &ctx).await;
    assert!(
        matches!(&result, Err(BridgeError::Invalid(msg)) if msg.contains("scope_mode")),
        "bad scope_mode must be Invalid, got {result:?}"
    );

    let roster = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
    assert!(
        roster.iter().all(|m| m.username != "newhire"),
        "refused creates write no member"
    );
}

#[tokio::test]
async fn staff_door_update_staff_refuses_unknown_target_and_bad_scope() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    let args = |id: &str, assignment: Option<AssignmentArgs>| UpdateStaffScopedArgs {
        id: id.into(),
        username: "cashier".into(),
        display_name: "Cashier".into(),
        role_id: "role-lite".into(),
        is_active: true,
        pin: None,
        profile: None,
        assignment,
    };

    let unknown = update_staff_scoped("owner-token".into(), args("user-ghost", None), &ctx).await;
    assert!(
        matches!(unknown, Err(BridgeError::Core { .. })),
        "unknown target must refuse core-side, got {unknown:?}"
    );

    let bad_scope = update_staff_scoped(
        "owner-token".into(),
        args(
            "user-cashier",
            Some(AssignmentArgs {
                scope_mode: "scoped".into(),
                scope_type: Some("organization".into()),
                scope_id: Some("loc-1".into()),
                ..AssignmentArgs::default()
            }),
        ),
        &ctx,
    )
    .await;
    assert!(
        matches!(&bad_scope, Err(BridgeError::Invalid(msg)) if msg.contains("scope_id")),
        "org scope with an id must be Invalid, got {bad_scope:?}"
    );

    let no_session =
        update_staff_scoped("missing-token".into(), args("user-cashier", None), &ctx).await;
    assert!(matches!(no_session, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn staff_door_list_reads_refuse_unknown_session() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    assert!(matches!(
        list_staff_scoped("missing-token".into(), &ctx).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_roles_scoped("missing-token".into(), &ctx).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[test]
fn staff_door_authoring_ceiling_refuses_unresolvable_caller() {
    // A caller with no user row holds nothing: any non-empty grant request
    // refuses (fail closed), an empty one is not a grant at all.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let store = Store::new(&conn);
    let err = enforce_role_authoring_grants(&store, "user-ghost", &["sales:view".to_string()])
        .expect_err("unresolvable caller holds no grants");
    assert!(
        matches!(&err, BridgeError::PermissionDenied(msg) if msg.contains(ROLE_GRANT_REFUSAL)),
        "expected the grant-ceiling refusal, got {err:?}"
    );
    enforce_role_authoring_grants(&store, "user-ghost", &[])
        .expect("requesting no grants needs no grants");
}

// ── Slice 22a: staff policy arms the doors rarely reach ─────────────
//
// Direct policy calls where a door gate would refuse earlier for a
// different reason (unknown/divergent/unreadable roles), plus the
// profile-write arm of update (every earlier update passed
// `profile: None`) and the role-audit failure arm.

#[test]
fn s22a_role_policy_unknown_role_and_ghost_caller_fail_closed() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-empty', 'Empty', 'No grants', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-manager-x', 'ManagerX', 'Updater', '[\"staff:update\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager-x', 'managerx', 'hash', 'Manager X', 'role-manager-x', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // An unresolvable target role is NOT a subset of anyone: a caller
    // without staff:manage_roles is refused, the Owner (who holds it)
    // passes this gate and the downstream write reports the missing
    // role instead.
    let denied = enforce_role_assignment_policy(&store, "user-manager-x", None, "role-ghost", true);
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "unknown role must need manage_roles, got {denied:?}"
    );
    enforce_role_assignment_policy(&store, "user-owner", None, "role-ghost", true)
        .expect("owner holds staff:manage_roles");

    // A ghost caller holds nothing: a grant-bearing role needs
    // manage_roles (which the ghost cannot hold), an empty role is
    // the only subset of nothing.
    let denied = enforce_role_assignment_policy(&store, "user-ghost", None, "role-lite", true);
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "ghost caller must not assign a grant-bearing role, got {denied:?}"
    );
    enforce_role_assignment_policy(&store, "user-ghost", None, "role-empty", true)
        .expect("empty grant set is a subset of an unresolvable caller");

    // The same ghost is not org-global and has no staff reach: the
    // scope policy refuses with the single scope refusal.
    let denied = enforce_staff_scope_policy(&store, "user-ghost", None, None);
    assert!(
        matches!(&denied, Err(BridgeError::PermissionDenied(msg)) if msg == STAFF_SCOPE_REFUSAL),
        "ghost caller reach must refuse, got {denied:?}"
    );
}

#[test]
fn s22a_role_policy_divergent_and_unreadable_target_assignments() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Divergent spellings: users.role_id says Lite, the assignment
    // authorization reads says Admin. Editing (e.g. PIN-resetting)
    // that account is not a Manager's to make, even keeping Lite.
    store
        .set_assignment(
            "user-cashier",
            "role-admin",
            &AssignmentSpec {
                scope_mode: ScopeMode::Global,
                branches_all: true,
                branches: vec![],
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::Organization,
                scope_id: None,
            },
        )
        .unwrap();
    let denied = enforce_role_assignment_policy(
        &store,
        "user-manager",
        Some("user-cashier"),
        "role-lite",
        true,
    );
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "divergent Admin assignment must need manage_roles, got {denied:?}"
    );
    enforce_role_assignment_policy(
        &store,
        "user-owner",
        Some("user-cashier"),
        "role-lite",
        true,
    )
    .expect("owner holds staff:manage_roles");

    // Unreadable target assignment: cannot be proven within the
    // Manager's grants, so it takes the same manage_roles arm.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET scope_mode = 'branch' WHERE user_id = 'user-cashier'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let denied = enforce_role_assignment_policy(
        &store,
        "user-manager",
        Some("user-cashier"),
        "role-lite",
        true,
    );
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "unreadable target must need manage_roles, got {denied:?}"
    );
}

#[tokio::test]
async fn s22a_self_role_change_refused_even_with_manage_roles() {
    // HR holds staff:update AND staff:manage_roles, so the grant-set
    // gate passes; only the self-change rule can refuse.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hrboss', 'HR Boss', 'Manage staff', '[\"staff:update\",\"staff:manage_roles\",\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hrboss', 'hrboss', 'hash', 'HR Boss', 'role-hrboss', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_state_with_token(
        conn,
        "hrboss-token",
        "user-hrboss",
        "role-hrboss",
        "store-a",
    );
    let ctx = bridge.ctx();
    let result = update_staff_scoped(
        "hrboss-token".into(),
        UpdateStaffScopedArgs {
            id: "user-hrboss".into(),
            username: "hrboss".into(),
            display_name: "HR Boss".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: None,
            assignment: None,
        },
        &ctx,
    )
    .await;
    assert!(
        matches!(&result, Err(BridgeError::PermissionDenied(msg)) if msg.contains("your own role")),
        "self role change must refuse by name, got {result:?}"
    );
    let db = ctx.lock_global().await;
    let user = Store::new(&db).get_user("user-hrboss").unwrap().unwrap();
    assert_eq!(user.role_id, "role-hrboss", "refusal writes nothing");
}

#[test]
fn s22a_last_owner_guard_stands_down_with_a_second_owner() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hrboss', 'HR Boss', 'Manage staff', '[\"staff:update\",\"staff:manage_roles\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hrboss', 'hrboss', 'hash', 'HR Boss', 'role-hrboss', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-owner2', 'owner2', 'hash', 'Owner Two', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    // Two active Owners: demoting one is allowed by this policy.
    enforce_role_assignment_policy(&store, "user-hrboss", Some("user-owner"), "role-lite", true)
        .expect("a second active owner means this is not the last one");
    // Deactivate the second owner and the guard bites again.
    conn.execute(
        "UPDATE users SET is_active = 0 WHERE id = 'user-owner2'",
        [],
    )
    .unwrap();
    let denied = enforce_role_assignment_policy(
        &store,
        "user-hrboss",
        Some("user-owner"),
        "role-lite",
        true,
    );
    assert!(
        matches!(&denied, Err(BridgeError::PermissionDenied(msg)) if msg.contains("last active Owner")),
        "sole owner demotion must refuse, got {denied:?}"
    );
}

#[test]
fn s22a_scope_policy_resource_axis_and_global_assignment_change() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    // Manager bound to branch store-a at location loc-a.
    store
        .set_assignment(
            "user-manager",
            "role-manager",
            &AssignmentSpec {
                scope_mode: ScopeMode::Scoped,
                branches_all: false,
                branches: vec!["store-a".into()],
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::Location,
                scope_id: Some("loc-a".into()),
            },
        )
        .unwrap();
    let requested = |loc: &str| AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["store-a".into()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Location,
        scope_id: Some(loc.into()),
    };
    // Same branch/workspace dimensions, another location: the
    // resource axis alone refuses, with the single scope refusal.
    let denied =
        enforce_staff_scope_policy(&store, "user-manager", None, Some(&requested("loc-b")));
    assert!(
        matches!(&denied, Err(BridgeError::PermissionDenied(msg)) if msg == STAFF_SCOPE_REFUSAL),
        "other-location grant must refuse, got {denied:?}"
    );
    enforce_staff_scope_policy(&store, "user-manager", None, Some(&requested("loc-a")))
        .expect("own location is within reach");

    // assignment_changed judges the EFFECTIVE flags: a global request
    // is all/all even when its list flags say otherwise, so re-saving
    // a global scope manufactures no change — and moving a scoped
    // row to global is a change.
    let global_current = Assignment {
        user_id: "user-cashier".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let global_requested = AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: false,
        branches: vec!["store-a".into()],
        workspaces_all: false,
        workspaces: vec!["pos".into()],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(
        !assignment_changed(Some(&global_current), &global_requested),
        "global re-save is not a scope change"
    );
    let scoped_current = Assignment {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["store-a".into()],
        ..global_current.clone()
    };
    assert!(
        assignment_changed(Some(&scoped_current), &global_requested),
        "scoped to global is a scope change"
    );
}

#[tokio::test]
async fn s22a_update_staff_profile_write_and_identity_preservation() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hr', 'HR', 'Staff updater', '[\"staff:update\",\"staff:manage_roles\",\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hr', 'hr', 'hash', 'HR Admin', 'role-hr', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    {
        let store = Store::new(&conn);
        for (user, role) in [("user-hr", "role-hr"), ("user-cashier", "role-lite")] {
            store
                .set_assignment(
                    user,
                    role,
                    &AssignmentSpec {
                        scope_mode: ScopeMode::Global,
                        branches_all: true,
                        branches: vec![],
                        workspaces_all: true,
                        workspaces: vec![],
                        scope_type: ScopeType::Organization,
                        scope_id: None,
                    },
                )
                .unwrap();
        }
    }
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    insert_session(&bridge, "hr-token", "user-hr", "role-hr");
    let ctx = bridge.ctx();

    // Owner writes a complete profile through update (the arm every
    // earlier update skipped with profile: None).
    let dto = update_staff_scoped(
        "owner-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: Some(complete_profile_args()),
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect("owner profile update");
    assert_eq!(dto.phone.as_deref(), Some("+14155550123"));
    assert_eq!(dto.national_id_masked, "*****6789");
    assert!(dto.is_profile_complete);

    // HR lacks staff:read_identity, so their edit form carries no
    // national id and no pay. Saving a new phone must keep both
    // stored values instead of clearing what HR cannot see.
    let mut edited = complete_profile_args();
    edited.phone = Some("+14155550999".into());
    edited.national_id = None;
    edited.tax_id = None;
    edited.monthly_take_home_minor = None;
    let dto = update_staff_scoped(
        "hr-token".into(),
        UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: None,
            profile: Some(edited),
            assignment: None,
        },
        &ctx,
    )
    .await
    .expect("hr profile update");
    assert_eq!(dto.phone.as_deref(), Some("+14155550999"));

    let db = ctx.lock_global().await;
    let stored = Store::new(&db)
        .get_user_profile("user-cashier")
        .unwrap()
        .expect("stored profile");
    assert_eq!(stored.phone.as_deref(), Some("+14155550999"));
    assert_eq!(
        stored.national_id.as_deref(),
        Some("123456789"),
        "identity HR cannot see must survive HR's save"
    );
    assert_eq!(
        stored.monthly_take_home_minor,
        Some(5_000_000),
        "pay this screen does not manage must survive the save"
    );
}

#[tokio::test]
async fn s22a_role_create_audit_failure_does_not_fail_the_write() {
    // The audit INSERT is best-effort by design: the role write has
    // already committed, so a broken audit table must not tell the
    // caller the opposite of what happened to the role.
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch("ALTER TABLE audit_log RENAME TO audit_log_away;")
            .unwrap();
    }
    let dto = create_role_scoped(
        "owner-token".into(),
        role_create_args("S22a Audited", &["sales:view"]),
        &ctx,
    )
    .await
    .expect("role write stands despite the audit failure");
    assert_eq!(dto.name, "S22a Audited");
    assert_eq!(dto.permissions, vec!["sales:view".to_string()]);
    let db = ctx.lock_global().await;
    let stored = Store::new(&db).get_role(&dto.id).unwrap();
    assert!(stored.is_some(), "the role row really was written");
    db.execute_batch("ALTER TABLE audit_log_away RENAME TO audit_log;")
        .unwrap();
}

// ── Slice 27d: staff fault arms the doors rarely reach ─────────────
//
// The remaining uncovered lines in staff.rs are error arms: a DB fault
// inside the reach verdict, inside the resource-axis lookup, inside
// the update transaction and inside bootstrap's create, plus the
// poisoned session-map arm of PIN-rotation invalidation. Each case
// pairs the fault with a control on the same fixture, so the fault —
// not the fixture — is what produces the refusal, and each asserts
// the error KIND: a DB fault misreported as the scope refusal (or
// swallowed as success) is exactly the regression these pin.

#[test]
fn s27d_caller_reach_db_fault_is_not_the_scope_refusal() {
    // A ghost caller has no reach and answers with the single scope
    // refusal — but only when the assignment table can be read. With
    // the table gone the verdict query faults, and that fault must
    // surface as a DB error, never be dressed as "out of scope":
    // the two answers send an operator to different repairs.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let store = Store::new(&conn);
    let denied = caller_staff_reach(&store, "user-ghost");
    assert!(
        matches!(&denied, Err(BridgeError::PermissionDenied(msg)) if msg == STAFF_SCOPE_REFUSAL),
        "control: a readable table gives the scope refusal, got {denied:?}"
    );

    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
        .unwrap();
    let fault = caller_staff_reach(&store, "user-ghost");
    assert!(
        matches!(
            &fault,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            })
        ),
        "a faulted verdict query must surface as Db, got {fault:?}"
    );
}

#[test]
fn s27d_scope_policy_resource_lookup_fault_propagates() {
    // The resource axis for a legal-entity caller walks
    // locations.legal_entity_id. If that read faults, the policy
    // must propagate the DB error rather than collapsing it into
    // the scope refusal — a broken locations table is not proof
    // the requested grant is out of reach.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO legal_entities (id, tenant_id, name) VALUES ('ent-1', 'default', 'Ent');
         INSERT INTO locations (id, name, legal_entity_id) VALUES ('loc-a', 'Front', 'ent-1');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    store
        .set_assignment(
            "user-manager",
            "role-manager",
            &AssignmentSpec {
                scope_mode: ScopeMode::Scoped,
                branches_all: false,
                branches: vec!["store-a".into()],
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::LegalEntity,
                scope_id: Some("ent-1".into()),
            },
        )
        .unwrap();
    let requested = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["store-a".into()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Location,
        scope_id: Some("loc-a".into()),
    };
    // Control: the entity walk covers its own location.
    enforce_staff_scope_policy(&store, "user-manager", None, Some(&requested))
        .expect("a legal-entity caller covers its entity's location");

    conn.execute_batch("ALTER TABLE locations RENAME TO locations_away;")
        .unwrap();
    let fault = enforce_staff_scope_policy(&store, "user-manager", None, Some(&requested));
    assert!(
        matches!(
            &fault,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            })
        ),
        "a faulted resource lookup must surface as Db, got {fault:?}"
    );
}

#[test]
fn s27d_poisoned_session_map_invalidation_warns_and_keeps_sessions() {
    // PIN rotation evicts other sessions best-effort: a poisoned map
    // must warn and return, never panic the rotation that already
    // committed, and never pretend the eviction happened.
    let bridge = staff_door_bridge();
    let sessions = bridge.sessions();
    let poisoner = std::thread::spawn(move || {
        let _guard = sessions.write().unwrap();
        panic!("scripted session map poison");
    });
    assert!(poisoner.join().is_err());

    let ctx = bridge.ctx();
    invalidate_user_sessions_except(&ctx, "user-cashier", "owner-token", "pin_rotated");

    let recovered = bridge.sessions().read().unwrap_err().into_inner().clone();
    assert!(
        recovered.contains_key("owner-token") && recovered.contains_key("cashier-token"),
        "a poisoned map evicts nobody; both sessions must still be present"
    );
}

#[tokio::test]
async fn s27d_update_staff_user_write_fault_rolls_the_edit_back() {
    // The profile/PIN/scope transaction is atomic: if the users
    // UPDATE itself faults, the whole edit refuses and the stored
    // row keeps its previous values — no half-applied rename.
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "CREATE TRIGGER s27d_fail_user_update
             BEFORE UPDATE ON users WHEN NEW.id = 'user-cashier'
             BEGIN SELECT RAISE(ABORT, 'scripted user update fault'); END;",
        )
        .unwrap();
    }
    let args = || UpdateStaffScopedArgs {
        id: "user-cashier".into(),
        username: "cashier".into(),
        display_name: "Renamed Cashier".into(),
        role_id: "role-lite".into(),
        is_active: true,
        pin: None,
        profile: None,
        assignment: None,
    };
    let fault = update_staff_scoped("owner-token".into(), args(), &ctx).await;
    assert!(
        matches!(
            &fault,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            })
        ),
        "a faulted users UPDATE must surface as Db, got {fault:?}"
    );
    {
        let db = ctx.lock_global().await;
        let stored = Store::new(&db)
            .get_user("user-cashier")
            .unwrap()
            .expect("cashier row");
        assert_eq!(
            stored.display_name, "Cashier",
            "the faulted edit must roll back, not half-apply"
        );
        db.execute_batch("DROP TRIGGER s27d_fail_user_update;")
            .unwrap();
    }
    // Control: the same edit lands once the fault is gone.
    let dto = update_staff_scoped("owner-token".into(), args(), &ctx)
        .await
        .expect("the same edit succeeds without the fault");
    assert_eq!(dto.display_name, "Renamed Cashier");
}

#[test]
fn s27d_bootstrap_owner_create_fault_leaves_no_account() {
    // Bootstrap seeds roles, then creates the owner. If the create
    // faults, the error propagates and no account is left behind —
    // a retry after the fault clears must still be able to run
    // (the existing-accounts guard must not trip on a phantom row).
    let conn = fresh_conn();
    conn.execute_batch(
        "CREATE TRIGGER s27d_fail_user_insert
         BEFORE INSERT ON users
         BEGIN SELECT RAISE(ABORT, 'scripted user insert fault'); END;",
    )
    .unwrap();
    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        pin: "1234".into(),
        display_name: "Store Owner".into(),
    };
    let fault = run_bootstrap_owner(&conn, &args);
    assert!(
        matches!(
            &fault,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            })
        ),
        "a faulted owner create must surface as Db, got {fault:?}"
    );
    assert!(
        Store::new(&conn).list_users().unwrap().is_empty(),
        "the faulted bootstrap must leave no account behind"
    );

    conn.execute_batch("DROP TRIGGER s27d_fail_user_insert;")
        .unwrap();
    let result = run_bootstrap_owner(&conn, &args).expect("retry after the fault clears");
    assert_eq!(result.session.role_id, "role-owner");
    assert_eq!(Store::new(&conn).list_users().unwrap().len(), 1);
}

// ── Slice 30b: staff fault doors ────────────────────────────────────
//
// The earlier sweeps pinned gates, scope and the roster's badge-code
// read, but the arms behind them had never faulted: a trashed role
// whose grants cannot be read, the subscription gate inside create,
// the profile/scope/PIN writes inside update's transaction, the
// counts behind the role list, and the policy helpers' own DB reads.
// Each fault below must surface as itself — never as an empty list,
// a scope refusal, or a half-applied edit.

#[tokio::test]
async fn s30b_unreadable_role_grants_refuse_delete_and_restore() {
    // A role whose stored grants are not JSON cannot be proven a
    // subset of the caller's, so both destructive doors refuse —
    // deleting it would trash a grant set nobody can read, restoring
    // it would resurrect one wholesale. The row stays where it was.
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at, deleted_at) \
             VALUES ('role-corrupt-trash', 'Corrupt', '', 'not-json', \
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z', \
                     strftime('%Y-%m-%dT%H:%M:%fZ', 'now')); \
             INSERT INTO roles (id, name, description, permissions, created_at, updated_at) \
             VALUES ('role-corrupt-live', 'CorruptLive', '', 'not-json', \
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }
    let err = restore_role_scoped(&ctx, "role-corrupt-trash", "owner-token")
        .await
        .expect_err("unreadable trashed grants must refuse the restore");
    assert!(
        matches!(&err, BridgeError::PermissionDenied(msg) if msg.contains("cannot be read")),
        "{err:?}"
    );
    assert!(
        list_role_trash_scoped(&ctx, "owner-token")
            .await
            .unwrap()
            .iter()
            .any(|r| r.id == "role-corrupt-trash"),
        "the refused restore leaves the role in the trash"
    );
    let err = crate::staff::delete_role_scoped(&ctx, "role-corrupt-live", "owner-token")
        .await
        .expect_err("unreadable live grants must refuse the delete");
    assert!(
        matches!(&err, BridgeError::PermissionDenied(msg) if msg.contains("cannot be read")),
        "{err:?}"
    );
    assert!(
        list_roles_scoped("owner-token".into(), &ctx)
            .await
            .unwrap()
            .iter()
            .any(|r| r.id == "role-corrupt-live"),
        "the refused delete leaves the role live"
    );
}

#[tokio::test]
async fn s30b_bootstrap_clock_refusal_creates_no_owner() {
    // The picker ticket needs a clock reading; without one bootstrap
    // refuses. That refusal must land BEFORE the owner row is
    // created — otherwise the install is stranded with an owner
    // account, no session, and a retry that refuses because staff
    // already exist.
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        pin: "1234".into(),
        display_name: "Store Owner".into(),
    };
    let err = bootstrap_owner_at(&ctx, &args, None)
        .await
        .expect_err("no clock reading must refuse the bootstrap");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("clock")),
        "{err:?}"
    );
    {
        let db = ctx.lock_global().await;
        assert!(
            Store::new(&db).list_users().unwrap().is_empty(),
            "a clock-refused bootstrap creates no owner"
        );
    }
    // Control: with a clock reading the same bootstrap succeeds.
    let result = bootstrap_owner_at(&ctx, &args, Some(1_800_000_000))
        .await
        .expect("bootstrap with a clock reading succeeds");
    assert!(!result.picker_ticket.is_empty());
    assert_eq!(result.session.role_id, "role-owner");
}

#[tokio::test]
async fn s30b_create_staff_subscription_fault_creates_nobody() {
    // The quota gate reads the tenant subscription before creating.
    // A missing row is an Internal fault and a tampered signature is
    // a refusal — neither may create the account first and report
    // the fault afterwards, and neither may read as "free tier,
    // proceed" or as a permission denial.
    let create_args = || CreateStaffScopedArgs {
        username: "newhire".into(),
        pin: "1234".into(),
        display_name: "New Hire".into(),
        role_id: "role-lite".into(),
        profile: complete_profile_args(),
        assignment: None,
    };
    for tamper in ["missing", "signature"] {
        let bridge = staff_door_bridge();
        let ctx = bridge.ctx();
        {
            let db = ctx.lock_global().await;
            match tamper {
                "missing" => db
                    .execute_batch("DELETE FROM tenant_subscription WHERE tenant_id = 'default';")
                    .unwrap(),
                _ => db
                    .execute_batch(
                        "UPDATE tenant_subscription \
                         SET tier_key = 'pro', signature = 'tampered' \
                         WHERE tenant_id = 'default';",
                    )
                    .unwrap(),
            }
        }
        let err = create_staff_scoped("owner-token".into(), create_args(), &ctx)
            .await
            .expect_err("a subscription fault must refuse the create");
        if tamper == "missing" {
            assert!(
                matches!(&err, BridgeError::Internal(msg) if msg.contains("subscription")),
                "{tamper}: {err:?}"
            );
        } else {
            assert!(
                !matches!(err, BridgeError::PermissionDenied(_)),
                "{tamper}: a tampered signature is not a denial: {err:?}"
            );
        }
        let roster = list_staff_scoped("owner-token".into(), &ctx).await.unwrap();
        assert!(
            roster.iter().all(|m| m.username != "newhire"),
            "{tamper}: the refused create writes no member"
        );
    }
}

#[tokio::test]
async fn s30b_update_staff_late_faults_roll_back_whole_edit() {
    // STAFF-05: profile, assignment scope, PIN rotation and the
    // lockout clear ride one transaction with the user row. A fault
    // on any of those late writes must roll the rename back too —
    // a half-applied edit (new name, old PIN, stale scope) is a
    // state nobody chose.
    let scenarios: [(&str, &str); 4] = [
        (
            "profile write",
            "CREATE TRIGGER s30b_boom BEFORE UPDATE ON users \
             WHEN NEW.phone = '+19995550123' \
             BEGIN SELECT RAISE(ABORT, 's30b boom profile'); END;",
        ),
        (
            "assignment scope write",
            "CREATE TRIGGER s30b_boom BEFORE INSERT ON assignment_branches \
             BEGIN SELECT RAISE(ABORT, 's30b boom scope'); END;",
        ),
        (
            "pin write",
            "CREATE TRIGGER s30b_boom BEFORE UPDATE ON users \
             WHEN NEW.pin_hash <> OLD.pin_hash \
             BEGIN SELECT RAISE(ABORT, 's30b boom pin'); END;",
        ),
        (
            "lockout clear",
            "CREATE TRIGGER s30b_boom BEFORE DELETE ON login_attempts \
             BEGIN SELECT RAISE(ABORT, 's30b boom lockout'); END;",
        ),
    ];
    for (label, trigger) in scenarios {
        let bridge = staff_door_bridge();
        let ctx = bridge.ctx();
        {
            let db = ctx.lock_global().await;
            db.execute_batch(trigger).unwrap();
            if label == "lockout clear" {
                db.execute(
                    "INSERT INTO login_attempts (id, username, device_id, attempted_at) \
                     VALUES ('s30b-attempt', 'cashier', NULL, '2026-07-31T00:00:00.000Z')",
                    [],
                )
                .unwrap();
            }
        }
        let mut profile = complete_profile_args();
        profile.phone = Some("+19995550123".into());
        let args = UpdateStaffScopedArgs {
            id: "user-cashier".into(),
            username: "cashier".into(),
            display_name: "Renamed Cashier".into(),
            role_id: "role-lite".into(),
            is_active: true,
            pin: Some("9876".into()),
            profile: Some(profile),
            assignment: Some(AssignmentArgs {
                scope_mode: "scoped".into(),
                branches_all: false,
                branch_ids: vec!["store-a".into()],
                workspaces_all: true,
                workspace_keys: vec![],
                scope_type: None,
                scope_id: None,
            }),
        };
        let err = update_staff_scoped("owner-token".into(), args, &ctx)
            .await
            .expect_err("a late write fault must refuse the edit");
        assert!(
            matches!(
                &err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                }
            ),
            "{label}: the fault surfaces as Db: {err:?}"
        );
        let db = ctx.lock_global().await;
        let stored = Store::new(&db)
            .get_user("user-cashier")
            .unwrap()
            .expect("cashier row");
        assert_eq!(
            stored.display_name, "Cashier",
            "{label}: the rename rolled back with the faulted edit"
        );
        assert_eq!(
            stored.pin_hash, "hash",
            "{label}: the PIN hash rolled back with the faulted edit"
        );
    }
}

#[tokio::test]
async fn s30b_staff_read_doors_fault_not_empty() {
    // A broken counts/assignment table behind a read door is a Db
    // fault, never an empty list or zero counts: "no roles", "no
    // holders" and "empty trash" are answers an operator acts on.
    // Role list: the batched counts read faults.
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    assert!(
        !list_roles_scoped("owner-token".into(), &ctx)
            .await
            .unwrap()
            .is_empty(),
        "control: roles list before the fault"
    );
    {
        let db = ctx.lock_global().await;
        db.execute_batch("ALTER TABLE role_workspace_types RENAME TO role_workspace_types_away;")
            .unwrap();
    }
    let err = list_roles_scoped("owner-token".into(), &ctx)
        .await
        .expect_err("a faulted counts read must refuse the role list");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "{err:?}"
    );
    // The single-role DTO twin: reference counts fault, and a role
    // that vanished before its holder count refuses rather than
    // reporting zero holders.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let store = Store::new(&conn);
    let lite = store.get_role("role-lite").unwrap().expect("lite role");
    conn.execute_batch("ALTER TABLE role_workspace_types RENAME TO role_workspace_types_away;")
        .unwrap();
    let err =
        role_dto(&store, lite.clone()).expect_err("a faulted reference count must refuse the DTO");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    conn.execute_batch("ALTER TABLE role_workspace_types_away RENAME TO role_workspace_types;")
        .unwrap();
    let mut ghost = lite;
    ghost.id = "role-ghost".into();
    let err =
        role_dto(&store, ghost).expect_err("a vanished role must refuse, not report zero holders");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    // Staff trash: a faulted assignment read behind the listing
    // refuses instead of listing the member with a blank scope.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    deactivate_cashier(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    {
        // Give the member a real assignment row so the trash listing's
        // per-entry assignment read has branches to fault on; a
        // legacy row without one renders global without reading them.
        let db = ctx.lock_global().await;
        Store::new(&db)
            .set_assignment(
                "user-cashier",
                "role-lite",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    delete_staff_scoped(&ctx, "user-cashier", "owner-token")
        .await
        .unwrap();
    assert_eq!(
        list_staff_trash_scoped(&ctx, "owner-token")
            .await
            .unwrap()
            .len(),
        1,
        "control: trash lists before the fault"
    );
    {
        let db = ctx.lock_global().await;
        db.execute_batch("ALTER TABLE assignment_branches RENAME TO assignment_branches_away;")
            .unwrap();
    }
    let err = list_staff_trash_scoped(&ctx, "owner-token")
        .await
        .expect_err("a faulted assignment read must refuse the trash list");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
}

#[test]
fn s30b_policy_helpers_db_fault_is_not_a_denial() {
    // The grant/scope policies fail closed, but a DB fault inside
    // them is not a refusal: dressing it as PermissionDenied (or the
    // scope refusal) sends the operator to fix permissions when the
    // database is broken.
    // Authoring ceiling: the caller's assignment read faults.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let store = Store::new(&conn);
    conn.execute_batch("ALTER TABLE assignments RENAME TO assignments_away;")
        .unwrap();
    let err = enforce_role_authoring_grants(&store, "user-owner", &["staff:read".to_string()])
        .expect_err("a faulted caller read must refuse the authoring check");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "authoring ceiling fault is Db, not a denial: {err:?}"
    );
    conn.execute_batch("ALTER TABLE assignments_away RENAME TO assignments;")
        .unwrap();

    // Subset check: the target role read faults.
    conn.execute_batch("ALTER TABLE roles RENAME TO roles_away;")
        .unwrap();
    let err = role_grants_subset_of_caller(&store, None, "role-lite")
        .expect_err("a faulted role read must refuse the subset check");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "subset fault is Db, not a verdict: {err:?}"
    );
    conn.execute_batch("ALTER TABLE roles_away RENAME TO roles;")
        .unwrap();

    // Caller reach: the caller row read faults.
    conn.execute_batch("ALTER TABLE users RENAME TO users_away;")
        .unwrap();
    let err = caller_staff_reach(&store, "user-owner")
        .expect_err("a faulted caller read must refuse the reach check");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "reach fault is Db, not the scope refusal: {err:?}"
    );
}

#[test]
fn s30b_assignment_changed_workspace_dimension() {
    // The audit-event comparison judges the workspace dimension the
    // same way as branches: reordered keys are the same scope (no
    // manufactured event), a different key set is a change.
    let current = Assignment {
        user_id: "user-cashier".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec![],
        workspaces_all: false,
        workspaces: vec!["pos".into(), "kds".into()],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let spec = |workspaces: Vec<String>| AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec![],
        workspaces_all: false,
        workspaces,
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(
        !assignment_changed(Some(&current), &spec(vec!["kds".into(), "pos".into()])),
        "reordered workspace keys are the same scope"
    );
    assert!(
        assignment_changed(Some(&current), &spec(vec!["pos".into()])),
        "dropping a workspace key is a scope change"
    );
    assert!(
        assignment_changed(None, &spec(vec!["pos".into()])),
        "writing a first assignment is a change"
    );
}

// ── Slice 32e: staff fault doors ─────────────────────────────────────
//
// The slice-31 measurement left seven uncovered lines in staff.rs:
// the ghost-caller self-edit refusal, the session-eviction log arm,
// the three PIN-hash failure mappings, the vanished updated user,
// and the owner role missing after bootstrap seeding.

/// A ghost caller editing ITSELF with an empty-grant role slips
/// past the subset check (nothing is a subset of nothing), so the
/// self-edit arm is the only thing standing between it and an
/// allowed write: it must refuse as user-not-found, never wave the
/// edit through because the caller row could not be read.
#[test]
fn s32e_role_policy_ghost_self_edit_refuses_user_not_found() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-empty', 'Empty', 'No grants', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Control: the same ghost assigning the empty role to somebody
    // else passes this policy (the scope policy refuses it there).
    enforce_role_assignment_policy(&store, "user-ghost", None, "role-empty", true)
        .expect("empty grant set is a subset of an unresolvable caller");

    let denied = enforce_role_assignment_policy(
        &store,
        "user-ghost",
        Some("user-ghost"),
        "role-empty",
        true,
    );
    assert!(
        matches!(&denied, Err(BridgeError::PermissionDenied(m)) if m == "user not found"),
        "a ghost self-edit must refuse user-not-found, got {denied:?}"
    );
}

/// Session eviction keeps exactly the named token: the account's
/// other sessions go, the kept session and every other account's
/// sessions stay, and an empty keep-token keeps none of the
/// account's sessions (an empty string is not a session anyone
/// holds, so it must not act as a wildcard keep).
#[test]
fn s32e_session_eviction_keeps_only_the_named_token() {
    // Capture the eviction log event: the kept token is a live
    // credential, so the log line must carry it masked, never raw.
    // A thread-scoped subscriber (the data_tests Capture shape) is
    // also what makes the macro evaluate its fields at all.
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>);
    impl tracing::Subscriber for Capture {
        fn enabled(&self, _m: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn event(&self, ev: &tracing::Event<'_>) {
            struct V<'a>(&'a std::sync::Mutex<Vec<(String, String)>>);
            impl tracing::field::Visit for V<'_> {
                fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                    self.0
                        .lock()
                        .unwrap()
                        .push((f.name().to_string(), format!("{val:?}")));
                }
                fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                    self.0
                        .lock()
                        .unwrap()
                        .push((f.name().to_string(), val.to_string()));
                }
            }
            ev.record(&mut V(&self.0));
        }
        fn new_span(&self, _s: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
        fn enter(&self, _i: &tracing::span::Id) {}
        fn exit(&self, _i: &tracing::span::Id) {}
    }

    let bridge = staff_door_bridge();
    insert_session(&bridge, "cashier-token-2", "user-cashier", "role-lite");

    let capture = Capture::default();
    let ctx = bridge.ctx();
    {
        let _guard = tracing::subscriber::set_default(capture.clone());
        invalidate_user_sessions_except(&ctx, "user-cashier", "cashier-token", "pin_rotated");
    }
    let fields = capture.0.lock().unwrap().clone();
    let field = |name: &str| {
        fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(
        field("removed"),
        Some("1"),
        "one session evicted: {fields:?}"
    );
    assert_eq!(
        field("keep_token"),
        Some("***"),
        "the kept token must be masked in the log: {fields:?}"
    );
    assert!(
        fields.iter().all(|(_, v)| !v.contains("cashier-token")),
        "no log field may carry the raw token: {fields:?}"
    );
    {
        let map = bridge.sessions();
        let sessions = map.read().unwrap();
        assert!(sessions.contains_key("cashier-token"), "kept session stays");
        assert!(
            !sessions.contains_key("cashier-token-2"),
            "the account's other session is evicted"
        );
        assert!(sessions.contains_key("owner-token"), "other accounts stay");
    }

    invalidate_user_sessions_except(&ctx, "user-cashier", "", "pin_rotated");
    let map = bridge.sessions();
    let sessions = map.read().unwrap();
    assert!(
        !sessions.contains_key("cashier-token"),
        "an empty keep-token keeps nothing"
    );
    assert!(sessions.contains_key("owner-token"), "other accounts stay");
}

/// An updated user row that vanishes inside the update transaction
/// after the core write has re-read it (a trigger deleting it as
/// the PIN rotation clears the login lockout stands in for the
/// corrupt / concurrently-purged shapes) refuses by name and rolls
/// the whole edit back: the account is still there afterwards with
/// its old values, never a half-applied rename of a missing row.
#[tokio::test]
async fn s32e_update_staff_vanished_user_refuses_and_rolls_back() {
    let bridge = staff_door_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO login_attempts (id, username, attempted_at)
             VALUES ('s32e-attempt', 'cashier', 0);
             CREATE TRIGGER s32e_vanish_user
             AFTER DELETE ON login_attempts WHEN OLD.username = 'cashier'
             BEGIN DELETE FROM users WHERE id = 'user-cashier'; END;",
        )
        .unwrap();
    }
    let args = UpdateStaffScopedArgs {
        id: "user-cashier".into(),
        username: "cashier".into(),
        display_name: "Renamed Cashier".into(),
        role_id: "role-lite".into(),
        is_active: true,
        pin: Some("5678".into()),
        profile: None,
        assignment: None,
    };
    let fault = update_staff_scoped("owner-token".into(), args, &ctx).await;
    assert!(
        matches!(&fault, Err(BridgeError::Internal(m)) if m.contains("updated user user-cashier vanished")),
        "a vanished updated user must refuse by name, got {fault:?}"
    );

    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    let cashier = store
        .get_user("user-cashier")
        .unwrap()
        .expect("the rollback restores the account");
    assert_eq!(
        cashier.display_name, "Cashier",
        "the edit rolled back whole"
    );
    assert_eq!(cashier.pin_hash, "hash", "the PIN rotation rolled back too");
}

/// Bootstrap seeds the roles, creates the owner, then re-reads the
/// owner role for the session it returns. If that role is gone by
/// the re-read (a trigger removing it as the assignment lands
/// stands in for the damaged-database shape), bootstrap refuses as
/// an internal fault instead of minting a session with invented
/// permissions.
#[test]
fn s32e_bootstrap_refuses_when_the_owner_role_vanishes() {
    let conn = crate::testing::temp_conn();
    conn.execute_batch(
        "CREATE TRIGGER s32e_drop_owner_role
         AFTER INSERT ON assignments WHEN NEW.role_id = 'role-owner'
         BEGIN
             UPDATE users SET role_id = 'role-admin' WHERE id = NEW.user_id;
             DELETE FROM assignments WHERE user_id = NEW.user_id;
             DELETE FROM roles WHERE id = 'role-owner';
         END;",
    )
    .unwrap();
    let args = BootstrapOwnerArgs {
        username: "owner".into(),
        display_name: "Owner".into(),
        pin: "1234".into(),
    };
    let fault = run_bootstrap_owner(&conn, &args);
    assert!(
        matches!(&fault, Err(BridgeError::Internal(m)) if m.contains("owner role not found after seeding")),
        "a vanished owner role must refuse bootstrap, got {fault:?}"
    );
}

/// The PIN-hash fault mapping all three staff doors share: a
/// hasher fault refuses as `Internal` naming the hashing step —
/// never as a validation error the caller could retry past, and
/// never a stored empty hash — while a healthy hasher's output
/// passes through verbatim.
#[test]
fn s32e_hash_staff_pin_fault_refuses_as_internal() {
    let err = hash_staff_pin_with("1234", |_pin| {
        Err::<String, _>("s32e hash fault".to_string())
    })
    .expect_err("a hashing fault must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m == "hashing PIN: s32e hash fault"),
        "{err:?}"
    );

    let hashed = hash_staff_pin_with("1234", |pin| Ok::<_, String>(format!("hashed:{pin}")))
        .expect("a healthy hasher passes through");
    assert_eq!(hashed, "hashed:1234");
}

#[tokio::test]
async fn scoped_update_staff_refuses_a_blank_or_control_username() {
    // Create, bootstrap, login and check-username all classify the
    // username; the update door classified nothing, so an owner session
    // could rename an account to blank/control and strand it.
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    for bad in ["", "  ", "cash\u{1}ier"] {
        let result = update_staff_scoped(
            "owner-token".into(),
            UpdateStaffScopedArgs {
                id: "user-cashier".into(),
                username: bad.into(),
                display_name: "Cashier".into(),
                role_id: "role-lite".into(),
                is_active: true,
                pin: None,
                profile: None,
                assignment: None,
            },
            &ctx,
        )
        .await;
        assert!(
            matches!(result, Err(BridgeError::Invalid(_))),
            "username {bad:?} must refuse as Invalid, got {result:?}"
        );
    }
}

/// A stored `is_active` outside {0, 1} (the 20261229 CHECK refuses
/// such a row at write, so this is tampered/restored material) must
/// never walk the reactivation door past the staff quota: the quota census counts `is_active = 1`
/// only, so a 2 / -1 row is outside the counted set, and flipping it to
/// 1 grows that set exactly like reactivating an inactive member. The
/// update must refuse and leave the stored value untouched — reading
/// any nonzero as already-active would skip the quota gate entirely
/// (core projection twin fixed in 937c5c2bd).
#[tokio::test]
async fn scoped_update_staff_refuses_non_boolean_is_active_reactivation() {
    let conn = crate::testing::temp_conn();
    seed_global_users(&conn);
    // Free tier allows one counted staff member; the seeded cashier is
    // that member, so any reactivation here is over quota.
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-legacy', 'legacy', 'hash', 'Legacy', 'role-lite', 2, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge =
        scoped_state_with_token(conn, "owner-token", "user-owner", "role-owner", "store-a");
    let ctx = bridge.ctx();
    for bad in [2_i64, -1] {
        {
            let db = ctx.lock_global().await;
            db.execute(
                "UPDATE users SET is_active = ?1 WHERE id = 'user-legacy'",
                [bad],
            )
            .unwrap();
        }
        let result = update_staff_scoped(
            "owner-token".into(),
            UpdateStaffScopedArgs {
                id: "user-legacy".into(),
                username: "legacy".into(),
                display_name: "Legacy".into(),
                role_id: "role-lite".into(),
                is_active: true,
                pin: None,
                profile: None,
                assignment: None,
            },
            &ctx,
        )
        .await;
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "stored is_active={bad} reactivation must refuse, got {result:?}"
        );
        let db = ctx.lock_global().await;
        let stored: i64 = db
            .query_row(
                "SELECT is_active FROM users WHERE id = 'user-legacy'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, bad, "refused reactivation must not rewrite the row");
    }
    ctx.lock_global()
        .await
        .execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
}
