//! H3 — every staff write is checked against the CALLER's own reach.
//!
//! `enforce_role_assignment_policy` compares grant SETS (which permission keys
//! a role carries). It cannot see reach — which branches, workspaces, store and
//! resources the caller is scoped to — so before H3 a branch manager holding
//! `staff:update` could rewrite a user in another branch, hand out
//! `branches_all`, author a scope wider than their own, or reset that user's
//! PIN. These fixtures drive the scoped commands through a `TestBridge` and pin
//! both halves: the refusal (with no write) for an out-of-reach caller, and the
//! unchanged org-global path for Owner.
//!
//! The refusal is asserted as ONE message on purpose: the same wording covers
//! "out of scope", "does not exist" and "wider than you hold", so the error
//! cannot be used as an oracle for whether an out-of-scope account exists.
use super::*;
use crate::testing::{
    TestBridge, assert_refused_by_the_seeded_row, seeded_row_reaches_a_paid_tier,
};
use kasirmu_core::session::SessionContext;

// The staff commands take `(&ctx, token, &args)`; these same-named adapters
// keep the fixtures reading in the desktop order `(token, args, ctx)` the
// sibling `staff_tests.rs` established, and shadow the glob import.
mod token_shaped {
    use crate::ctx::BridgeCtx;
    use crate::error::BridgeError;
    use crate::staff::{CreateStaffScopedArgs, StaffMemberDto, UpdateStaffScopedArgs};

    pub async fn create_staff_scoped(
        token: &str,
        args: CreateStaffScopedArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<StaffMemberDto, BridgeError> {
        crate::staff::create_staff_scoped(ctx, token, &args).await
    }

    pub async fn update_staff_scoped(
        token: &str,
        args: UpdateStaffScopedArgs,
        ctx: &BridgeCtx<'_>,
    ) -> Result<StaffMemberDto, BridgeError> {
        crate::staff::update_staff_scoped(ctx, token, &args).await
    }
}
use token_shaped::{create_staff_scoped, update_staff_scoped};

const MANAGER_TOKEN: &str = "manager-token";
const OWNER_TOKEN: &str = "owner-token";

/// Roles, a subscription with headroom, and four users: an Owner (org-global),
/// a Manager scoped to `store-a`, an insider target in that branch, and an
/// outsider target in `store-b`.
fn seeded_conn() -> Connection {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = 'pro' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner',    'owner',    'hash', 'Owner',    'role-owner',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-manager',  'manager',  'hash', 'Manager',  'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-insider',  'insider',  'hash', 'Insider',  'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-outsider', 'outsider', 'hash', 'Outsider', 'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    // The assignment state the H3 rule reads. The Owner row is the schema's
    // org-wide default (global / all / all / organization); the manager and the
    // two targets are branch-listed on one store each.
    scope_to(&conn, "user-owner", "role-owner", true, &[]);
    scope_to(&conn, "user-manager", "role-manager", false, &["store-a"]);
    scope_to(&conn, "user-insider", "role-lite", false, &["store-a"]);
    scope_to(&conn, "user-outsider", "role-lite", false, &["store-b"]);
    conn
}

/// Give `user_id` an organization-scoped assignment: every branch when
/// `branches_all`, else exactly `branches`; all workspaces either way.
fn scope_to(
    conn: &Connection,
    user_id: &str,
    role_id: &str,
    branches_all: bool,
    branches: &[&str],
) {
    Store::new(conn)
        .set_assignment(
            user_id,
            role_id,
            &AssignmentSpec {
                scope_mode: if branches_all {
                    ScopeMode::Global
                } else {
                    ScopeMode::Scoped
                },
                branches_all,
                branches: branches.iter().map(|b| (*b).to_string()).collect(),
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::Organization,
                scope_id: None,
            },
        )
        .unwrap();
}

/// The same assignment as [`AssignmentArgs`] on the wire.
fn scoped_args(branches_all: bool, branches: &[&str]) -> AssignmentArgs {
    AssignmentArgs {
        scope_mode: if branches_all { "global" } else { "scoped" }.into(),
        branches_all,
        branch_ids: branches.iter().map(|b| (*b).to_string()).collect(),
        workspaces_all: true,
        workspace_keys: vec![],
        scope_type: None,
        scope_id: None,
    }
}

fn bridge_for(conn: Connection, token: &str, user_id: &str, role_id: &str) -> TestBridge {
    let bridge = TestBridge::new().with_conn(conn);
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
    bridge
}

fn manager_bridge() -> TestBridge {
    bridge_for(seeded_conn(), MANAGER_TOKEN, "user-manager", "role-manager")
}

fn owner_bridge() -> TestBridge {
    bridge_for(seeded_conn(), OWNER_TOKEN, "user-owner", "role-owner")
}

/// The ADR #35 D6 mandatory profile fields, so a create reaches the write.
fn complete_profile() -> ProfileArgs {
    ProfileArgs {
        date_of_birth: Some("1990-05-14".into()),
        phone: Some("+14155550123".into()),
        national_id_type: Some("ssn".into()),
        national_id: Some("123456789".into()),
        email: Some("scope-fixture@example.com".into()),
        monthly_take_home_minor: Some(5_000_000),
        emergency_contact_name: Some("Bob".into()),
        emergency_contact_phone: Some("+14155550987".into()),
        ..ProfileArgs::default()
    }
}

fn update_args(
    id: &str,
    username: &str,
    display_name: &str,
    role_id: &str,
    assignment: Option<AssignmentArgs>,
) -> UpdateStaffScopedArgs {
    UpdateStaffScopedArgs {
        id: id.into(),
        username: username.into(),
        display_name: display_name.into(),
        role_id: role_id.into(),
        is_active: true,
        pin: None,
        profile: None,
        assignment,
    }
}

fn create_args(
    username: &str,
    role_id: &str,
    assignment: Option<AssignmentArgs>,
) -> CreateStaffScopedArgs {
    CreateStaffScopedArgs {
        username: username.into(),
        pin: "1234".into(),
        display_name: "New Member".into(),
        role_id: role_id.into(),
        profile: complete_profile(),
        assignment,
    }
}

/// Whether `err` is the ONE H3 refusal — same wording for every case.
fn is_scope_refusal(err: &BridgeError) -> bool {
    matches!(err, BridgeError::PermissionDenied(message) if message == STAFF_SCOPE_REFUSAL)
}

#[tokio::test]
async fn branch_manager_cannot_update_a_user_in_another_branch() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();
    let before = {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        let user = store.get_user("user-outsider").unwrap().unwrap();
        (
            user.display_name,
            user.role_id,
            user.pin_hash,
            store.assignment_for_user("user-outsider").unwrap(),
        )
    };

    let result = update_staff_scoped(
        MANAGER_TOKEN,
        update_args("user-outsider", "outsider", "Hijacked", "role-lite", None),
        &ctx,
    )
    .await;

    match result {
        Err(err) => assert!(
            is_scope_refusal(&err),
            "expected the H3 refusal, got {err:?}"
        ),
        Ok(_) => panic!("a branch manager must not edit a user in another branch"),
    }
    // Refused BEFORE the transaction: the row and its scope are untouched.
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    let user = store.get_user("user-outsider").unwrap().unwrap();
    assert_eq!(
        (user.display_name, user.role_id, user.pin_hash),
        (before.0.clone(), before.1.clone(), before.2.clone()),
        "the refused update must not write anything"
    );
    assert_eq!(
        store.assignment_for_user("user-outsider").unwrap(),
        before.3
    );
}

#[tokio::test]
async fn branch_manager_cannot_grant_a_scope_wider_than_their_own() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();

    // (a) The schema-default global/all/all row: `branches_all` is the grant
    // the manager must not be able to hand out.
    for wider in [
        scoped_args(true, &[]),
        scoped_args(false, &["store-a", "store-b"]),
    ] {
        let result = update_staff_scoped(
            MANAGER_TOKEN,
            update_args(
                "user-insider",
                "insider",
                "Insider",
                "role-lite",
                Some(wider.clone()),
            ),
            &ctx,
        )
        .await;
        match result {
            Err(err) => assert!(
                is_scope_refusal(&err),
                "expected the H3 refusal, got {err:?}"
            ),
            Ok(_) => panic!("a branch manager must not grant a scope wider than their own"),
        }
    }

    // (b) Nothing was widened on disk: the insider is still store-a only.
    let db = ctx.lock_global().await;
    let assignment = Store::new(&db)
        .assignment_for_user("user-insider")
        .unwrap()
        .expect("the insider assignment must still exist");
    assert_eq!(assignment.branches, vec!["store-a".to_string()]);
    assert!(!assignment.branches_all);
}

#[tokio::test]
async fn branch_manager_cannot_create_a_user_with_the_default_global_assignment() {
    // `create_user_in_tx` writes global/all/all when no spec is supplied, which
    // is wider than any restricted caller — so a restricted create must state a
    // subset assignment instead of inheriting the schema default.
    let bridge = manager_bridge();
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        MANAGER_TOKEN,
        create_args("newmember", "role-lite", None),
        &ctx,
    )
    .await;
    match result {
        Err(err) => assert!(
            is_scope_refusal(&err),
            "expected the H3 refusal, got {err:?}"
        ),
        Ok(_) => panic!("a restricted caller must not create an org-wide account"),
    }
}

#[tokio::test]
async fn branch_manager_can_create_and_update_inside_their_own_branch() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();
    let result = create_staff_scoped(
        MANAGER_TOKEN,
        create_args(
            "newmember",
            "role-lite",
            Some(scoped_args(false, &["store-a"])),
        ),
        &ctx,
    )
    .await;
    // The fixture stamps `pro` on the seeded sentinel row for headroom,
    // and a sentinel on a paid tier verifies only in debug (see
    // `crate::testing::seeded_row_reaches_a_paid_tier`): in release the
    // create is refused by the signature gate before the H3 subset
    // check or any write, so there is no created account to edit. Pin
    // that refusal -- the same fork `staff_tests::
    // scoped_create_staff_allowed_with_headroom_tier` takes -- rather
    // than asserting the debug outcome in both profiles.
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&bridge, result, "pro").await;
        return;
    }
    let created = result.expect("a subset assignment inside the manager branch must be allowed");
    assert_eq!(created.username, "newmember");

    // The written scope is the requested subset, not the schema default.
    {
        let db = ctx.lock_global().await;
        let assignment = Store::new(&db)
            .assignment_for_user(&created.id)
            .unwrap()
            .expect("the created assignment");
        assert_eq!(assignment.scope_mode, ScopeMode::Scoped);
        assert_eq!(assignment.branches, vec!["store-a".to_string()]);
    }

    // And the same caller can edit the account it just created.
    let updated = update_staff_scoped(
        MANAGER_TOKEN,
        update_args(&created.id, "newmember", "Renamed", "role-lite", None),
        &ctx,
    )
    .await
    .expect("a user inside the manager branch must be editable");
    assert_eq!(updated.display_name, "Renamed");
}

#[tokio::test]
async fn org_global_owner_reaches_every_branch_and_can_grant_global_scope() {
    let bridge = owner_bridge();
    let ctx = bridge.ctx();

    // Another branch: outside a manager's reach, inside the Owner's.
    let updated = update_staff_scoped(
        OWNER_TOKEN,
        update_args(
            "user-outsider",
            "outsider",
            "Owner Edit",
            "role-lite",
            Some(scoped_args(false, &["store-a"])),
        ),
        &ctx,
    )
    .await
    .expect("an org-global Owner must reach every branch");
    assert_eq!(updated.display_name, "Owner Edit");

    // The org-wide row itself is the Owner's to grant.
    update_staff_scoped(
        OWNER_TOKEN,
        update_args(
            "user-insider",
            "insider",
            "Insider",
            "role-lite",
            Some(scoped_args(true, &[])),
        ),
        &ctx,
    )
    .await
    .expect("an org-global Owner may grant the global scope");
    let db = ctx.lock_global().await;
    let assignment = Store::new(&db)
        .assignment_for_user("user-insider")
        .unwrap()
        .expect("assignment");
    assert_eq!(assignment.scope_mode, ScopeMode::Global);
    assert!(assignment.branches_all && assignment.workspaces_all);
}

#[tokio::test]
async fn pin_reset_outside_the_callers_reach_is_refused_and_inside_it_succeeds() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();

    // Out of scope: the PIN reset is refused and the stored hash is untouched.
    let before = {
        let db = ctx.lock_global().await;
        Store::new(&db)
            .get_user("user-outsider")
            .unwrap()
            .unwrap()
            .pin_hash
    };
    let mut args = update_args("user-outsider", "outsider", "Outsider", "role-lite", None);
    args.pin = Some("9876".into());
    let result = update_staff_scoped(MANAGER_TOKEN, args, &ctx).await;
    match result {
        Err(err) => assert!(
            is_scope_refusal(&err),
            "expected the H3 refusal, got {err:?}"
        ),
        Ok(_) => panic!("a branch manager must not reset an out-of-scope PIN"),
    }
    {
        let db = ctx.lock_global().await;
        let after = Store::new(&db)
            .get_user("user-outsider")
            .unwrap()
            .unwrap()
            .pin_hash;
        assert_eq!(
            after, before,
            "the refused PIN reset must not rotate the hash"
        );
    }

    // In scope: the same command on the insider succeeds and rotates the hash.
    let mut args = update_args("user-insider", "insider", "Insider", "role-lite", None);
    args.pin = Some("9876".into());
    update_staff_scoped(MANAGER_TOKEN, args, &ctx)
        .await
        .expect("an in-scope PIN reset must succeed");
    let db = ctx.lock_global().await;
    let after = Store::new(&db)
        .get_user("user-insider")
        .unwrap()
        .unwrap()
        .pin_hash;
    assert_ne!(after, "");
    assert_ne!(after, "hash", "the PIN must have been re-hashed");
}

#[tokio::test]
async fn the_out_of_scope_refusal_does_not_disclose_the_targets_existence() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();

    // An account that exists in another branch and one that does not exist at
    // all must be indistinguishable to the caller.
    let existing = update_staff_scoped(
        MANAGER_TOKEN,
        update_args("user-outsider", "outsider", "Outsider", "role-lite", None),
        &ctx,
    )
    .await
    .expect_err("an out-of-scope target must be refused");
    let missing = update_staff_scoped(
        MANAGER_TOKEN,
        update_args("user-does-not-exist", "ghost", "Ghost", "role-lite", None),
        &ctx,
    )
    .await
    .expect_err("a nonexistent target must be refused");

    assert!(is_scope_refusal(&existing) && is_scope_refusal(&missing));
    assert_eq!(
        format!("{existing:?}"),
        format!("{missing:?}"),
        "the refusal must not differ between an out-of-scope user and no user"
    );
}

/// Every audit row in the global identity DB, oldest first:
/// `(actor, action, outcome, subject, details)`.
async fn audit_rows(bridge: &TestBridge) -> Vec<(String, String, String, String, String)> {
    let ctx = bridge.ctx();
    let db = ctx.lock_global().await;
    let mut stmt = db
        .prepare(
            "SELECT user_id, action, outcome, COALESCE(target_id,''), COALESCE(details,'{}')
             FROM audit_log ORDER BY created_at ASC",
        )
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

/// A scope narrowing inside the caller's own reach: same branch, one workspace.
fn narrowed_args() -> AssignmentArgs {
    AssignmentArgs {
        scope_mode: "scoped".into(),
        branches_all: false,
        branch_ids: vec!["store-a".into()],
        workspaces_all: false,
        workspace_keys: vec!["retail-pos".into()],
        scope_type: None,
        scope_id: None,
    }
}

/// The H3 gate is auditable through the EXISTING event type: a role or scope
/// move records one extra `user.update` row classified `assignment_changed`.,
/// and an edit that leaves both alone records none — the pinned counts in
/// `staff_security_events_tests.rs` depend on that silence.
#[tokio::test]
async fn a_real_scope_change_records_the_assignment_changed_event() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();

    // Rename only: the profile edit is one row, and it must not claim a scope
    // change it did not make.
    update_staff_scoped(
        MANAGER_TOKEN,
        update_args(
            "user-insider",
            "insider",
            "Insider Renamed",
            "role-lite",
            Some(scoped_args(false, &["store-a"])),
        ),
        &ctx,
    )
    .await
    .expect("an in-scope, in-reach edit must succeed");
    let rows = audit_rows(&bridge).await;
    assert_eq!(rows.len(), 1, "profile edit only, got {rows:?}");
    assert!(rows[0].4.contains("profile_changed"), "got {rows:?}");
    assert!(
        !rows[0].4.contains("assignment_changed"),
        "an unchanged scope must not be recorded as a change: {rows:?}"
    );

    // Narrow the scope within reach: a real authorization move, so one more row
    // naming the manager as actor and the insider as subject.
    update_staff_scoped(
        MANAGER_TOKEN,
        update_args(
            "user-insider",
            "insider",
            "Insider Renamed",
            "role-lite",
            Some(narrowed_args()),
        ),
        &ctx,
    )
    .await
    .expect("an in-scope scope change must succeed");
    let rows = audit_rows(&bridge).await;
    // Every update records its own `profile_changed` row; the scope move adds
    // exactly one more, and it must be the `assignment_changed` one.
    assert_eq!(rows.len(), 3, "scope change adds one row, got {rows:?}");
    assert!(
        !rows[1].4.contains("assignment_changed"),
        "the untouched call must stay silent: {rows:?}"
    );
    let (actor, action, outcome, subject, details) = &rows[2];
    assert_eq!(actor, "user-manager", "the caller is the actor");
    assert_eq!(action, "user.update", "the catalogued action is reused");
    assert_eq!(outcome, "success");
    assert_eq!(subject, "user-insider", "the target is the subject");
    assert!(
        details.contains("assignment_changed"),
        "the classifier names the change: {details}"
    );
}

// -- trash doors: same reach rule as create/update --

/// Manager scoped to store-a but holding staff:delete + staff:manage_roles
/// via an authored role (presets keep those owner/admin-side; a custom role
/// can hand them to a branch-scoped caller, which is the case H3 must hold).
fn trash_manager_bridge() -> TestBridge {
    let conn = seeded_conn();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            (\x27role-branch-admin\x27, \x27Branch Admin\x27, \x27scoped\x27,
             \x27[\"staff:delete\",\"staff:manage_roles\",\"staff:read\"]\x27,
             \x272026-07-31T00:00:00.000Z\x27, \x272026-07-31T00:00:00.000Z\x27);
         UPDATE users SET role_id = \x27role-branch-admin\x27 WHERE id = \x27user-manager\x27;
         UPDATE users SET is_active = 0 WHERE id IN (\x27user-insider\x27, \x27user-outsider\x27);",
    )
    .unwrap();
    scope_to(
        &conn,
        "user-manager",
        "role-branch-admin",
        false,
        &["store-a"],
    );
    bridge_for(conn, MANAGER_TOKEN, "user-manager", "role-branch-admin")
}

#[tokio::test]
async fn branch_manager_cannot_delete_staff_in_another_branch() {
    let bridge = trash_manager_bridge();
    let ctx = bridge.ctx();
    let err = crate::staff::delete_staff_scoped(&ctx, "user-outsider", MANAGER_TOKEN)
        .await
        .expect_err("out-of-scope delete must refuse");
    assert!(is_scope_refusal(&err), "got {err:?}");
    // Insider delete still works.
    crate::staff::delete_staff_scoped(&ctx, "user-insider", MANAGER_TOKEN)
        .await
        .unwrap();
}

#[tokio::test]
async fn branch_manager_cannot_restore_staff_in_another_branch() {
    let bridge = trash_manager_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        store.soft_delete_user("user-outsider").unwrap();
        store.soft_delete_user("user-insider").unwrap();
    }
    let err = crate::staff::restore_staff_scoped(&ctx, "user-outsider", MANAGER_TOKEN)
        .await
        .expect_err("out-of-scope restore must refuse");
    assert!(is_scope_refusal(&err), "got {err:?}");
    crate::staff::restore_staff_scoped(&ctx, "user-insider", MANAGER_TOKEN)
        .await
        .unwrap();
}

#[tokio::test]
async fn branch_manager_cannot_restore_a_role_above_own_grants() {
    let bridge = trash_manager_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at, deleted_at) VALUES
                (\x27role-powerful\x27, \x27Powerful\x27, \x27x\x27, \x27[\"sales:refund\"]\x27,
                 \x272026-12-20T00:00:00.000Z\x27, \x272026-12-20T00:00:00.000Z\x27, \x272026-12-20T00:00:00.000Z\x27),
                (\x27role-modest\x27, \x27Modest\x27, \x27x\x27, \x27[\"staff:read\"]\x27,
                 \x272026-12-20T00:00:00.000Z\x27, \x272026-12-20T00:00:00.000Z\x27, \x272026-12-20T00:00:00.000Z\x27);",
        )
        .unwrap();
    }
    let err = crate::staff::restore_role_scoped(&ctx, "role-powerful", MANAGER_TOKEN)
        .await
        .expect_err("restoring grants the caller lacks must refuse");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    crate::staff::restore_role_scoped(&ctx, "role-modest", MANAGER_TOKEN)
        .await
        .unwrap();
}

// -- read doors: same reach rule as writes (owner ruling 2026-12-26) --

#[tokio::test]
async fn branch_manager_roster_is_scope_filtered_and_owner_sees_all() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();
    let roster = crate::staff::list_staff_scoped(&ctx, MANAGER_TOKEN)
        .await
        .unwrap();
    let ids: Vec<&str> = roster.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&"user-manager"), "self visible: {ids:?}");
    assert!(ids.contains(&"user-insider"), "insider visible: {ids:?}");
    assert!(!ids.contains(&"user-outsider"), "outsider hidden: {ids:?}");
    assert!(!ids.contains(&"user-owner"), "org-global hidden: {ids:?}");

    let bridge = owner_bridge();
    let ctx = bridge.ctx();
    let roster = crate::staff::list_staff_scoped(&ctx, OWNER_TOKEN)
        .await
        .unwrap();
    assert_eq!(roster.len(), 4, "owner sees everyone");
}

#[tokio::test]
async fn a_caller_without_an_assignment_row_cannot_read_the_roster() {
    // H3 residual (2026-12-26): the old ruling kept a row-less caller
    // unrestricted. Deny-by-default replaced it, and the backfill migration
    // means every migrated user HAS the org-wide row.
    let conn = seeded_conn();
    conn.execute("DELETE FROM assignments WHERE user_id = 'user-manager'", [])
        .unwrap();
    let bridge = bridge_for(conn, MANAGER_TOKEN, "user-manager", "role-manager");
    let ctx = bridge.ctx();
    let err = crate::staff::list_staff_scoped(&ctx, MANAGER_TOKEN)
        .await
        .expect_err("a row-less caller must not read the roster");
    assert!(is_scope_refusal(&err), "got {err:?}");
}

#[tokio::test]
async fn branch_manager_trash_list_is_scope_filtered() {
    let bridge = trash_manager_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        store.soft_delete_user("user-outsider").unwrap();
        store.soft_delete_user("user-insider").unwrap();
    }
    let trash = crate::staff::list_staff_trash_scoped(&ctx, MANAGER_TOKEN)
        .await
        .unwrap();
    let ids: Vec<&str> = trash.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["user-insider"], "only in-reach trash: {ids:?}");
}

#[tokio::test]
async fn branch_manager_profile_read_hides_out_of_scope_like_missing() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();
    let outsider = crate::staff::get_staff_profile_scoped(&ctx, MANAGER_TOKEN, "user-outsider")
        .await
        .expect_err("out-of-scope profile must refuse");
    let ghost = crate::staff::get_staff_profile_scoped(&ctx, MANAGER_TOKEN, "user-ghost")
        .await
        .expect_err("missing profile must refuse");
    assert_eq!(
        format!("{outsider:?}").replace("user-outsider", "X"),
        format!("{ghost:?}").replace("user-ghost", "X"),
        "no existence oracle"
    );
    crate::staff::get_staff_profile_scoped(&ctx, MANAGER_TOKEN, "user-insider")
        .await
        .expect("insider profile readable");
}

#[tokio::test]
async fn branch_manager_role_holders_are_scope_filtered() {
    let bridge = manager_bridge();
    let ctx = bridge.ctx();
    let holders = crate::staff::list_role_holders_scoped(&ctx, "role-lite", MANAGER_TOKEN)
        .await
        .unwrap();
    let ids: Vec<&str> = holders.holders.iter().map(|h| h.user_id.as_str()).collect();
    assert_eq!(ids, vec!["user-insider"], "holders filtered: {ids:?}");
    assert_eq!(holders.total, 1, "total must not leak out-of-scope count");
}

#[tokio::test]
async fn branch_manager_cannot_delete_a_role_above_own_grants() {
    let bridge = trash_manager_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-powerful', 'Powerful', 'x', '[\"sales:refund\"]',
                 '2026-12-20T00:00:00.000Z', '2026-12-20T00:00:00.000Z'),
                ('role-modest', 'Modest', 'x', '[\"staff:read\"]',
                 '2026-12-20T00:00:00.000Z', '2026-12-20T00:00:00.000Z'),
                ('role-unreadable', 'Unreadable', 'x', 'not-json',
                 '2026-12-20T00:00:00.000Z', '2026-12-20T00:00:00.000Z');",
        )
        .unwrap();
    }
    let err = crate::staff::delete_role_scoped(&ctx, "role-powerful", MANAGER_TOKEN)
        .await
        .expect_err("deleting grants the caller lacks must refuse");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    let err = crate::staff::delete_role_scoped(&ctx, "role-unreadable", MANAGER_TOKEN)
        .await
        .expect_err("unreadable grants must refuse");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    // Refusals wrote nothing; modest role deletes fine.
    crate::staff::delete_role_scoped(&ctx, "role-modest", MANAGER_TOKEN)
        .await
        .unwrap();
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    assert!(store.get_role("role-powerful").unwrap().is_some());
    assert!(store.get_role("role-unreadable").unwrap().is_some());
}

#[tokio::test]
async fn owner_can_delete_a_role_above_manager_grants() {
    let bridge = owner_bridge();
    let ctx = bridge.ctx();
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-powerful', 'Powerful', 'x', '[\"sales:refund\"]',
                 '2026-12-20T00:00:00.000Z', '2026-12-20T00:00:00.000Z');",
        )
        .unwrap();
    }
    crate::staff::delete_role_scoped(&ctx, "role-powerful", OWNER_TOKEN)
        .await
        .unwrap();
}
