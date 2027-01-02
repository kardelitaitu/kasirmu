//! Pins for the staff policy bodies moved from `kasirmu_bridge::staff`
//! (bridge ceiling bank, 2026-12-28). The bridge sibling tests still
//! exercise the wrappers end to end; these pin the module-side error
//! arms and a few policy behaviours directly, so a mapping drift is
//! caught in the crate that owns the bodies.

use super::*;
use rusqlite::Connection;

/// Fresh migrated DB with the preset roles plus an owner and a
/// grant-limited cashier — the same seed shape the bridge staff tests
/// use (`seed_global_users`).
fn seeded() -> Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-empty', 'Empty', 'No grants', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner',   'owner',   'hash', 'Owner',   'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    conn
}

#[test]
fn core_errors_stay_in_the_core_arm() {
    // The plain `From<CoreError>` must NOT promote a core denial to
    // the policy PermissionDenied arm: only the permission gate does
    // that split. A store read that raises PermissionDenied elsewhere
    // reached the wire as BridgeError::Core before the move.
    let err = StaffPolicyError::from(CoreError::PermissionDenied("nope".into()));
    assert!(
        matches!(&err, StaffPolicyError::Core(CoreError::PermissionDenied(msg)) if msg == "nope"),
        "core denial must stay Core, got {err:?}"
    );
    assert_eq!(err.to_string(), "core error: permission denied: nope");
    assert_eq!(
        StaffPolicyError::PermissionDenied("nope".into()).to_string(),
        "permission denied: nope"
    );
    assert_eq!(
        StaffPolicyError::Invalid("bad".into()).to_string(),
        "invalid request: bad"
    );
}

#[test]
fn invalid_arms_carry_the_exact_messages() {
    let err = parse_scope_mode("everywhere").expect_err("unknown mode refuses");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(msg) if msg == "invalid scope_mode: everywhere"),
        "got {err:?}"
    );
    assert_eq!(parse_scope_mode("scoped").unwrap(), ScopeMode::Scoped);

    let org_with_id = AssignmentArgs {
        scope_mode: "global".into(),
        scope_type: Some("organization".into()),
        scope_id: Some("loc-1".into()),
        ..AssignmentArgs::default()
    };
    let err = assignment_spec(&org_with_id).expect_err("org scope with an id refuses");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(msg) if msg == "organization scope must not carry a scope_id"),
        "got {err:?}"
    );

    let location_without_id = AssignmentArgs {
        scope_mode: "scoped".into(),
        scope_type: Some("location".into()),
        ..AssignmentArgs::default()
    };
    let err = assignment_spec(&location_without_id).expect_err("location scope needs an id");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(msg) if msg == "location scope requires a scope_id"),
        "got {err:?}"
    );
}

#[test]
fn permission_gate_denial_is_permission_denied_not_core() {
    let conn = seeded();
    let store = Store::new(&conn);
    require_permission_for_user(&store, "user-owner", permissions::STAFF_READ)
        .expect("owner holds every key");

    // A caller who lacks the key, and a caller who does not exist,
    // both deny through the PermissionDenied arm — the gate split,
    // not the Core arm the raw store error would take.
    for user in ["user-cashier", "user-ghost"] {
        let err = require_permission_for_user(&store, user, permissions::STAFF_MANAGE_ROLES)
            .expect_err("gate must deny");
        assert!(
            matches!(err, StaffPolicyError::PermissionDenied(_)),
            "{user}: denial must stay PermissionDenied, got {err:?}"
        );
    }

    // A store fault is not a denial: it stays Core with its kind.
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
        .unwrap();
    let err = require_permission_for_user(&store, "user-owner", permissions::STAFF_READ)
        .expect_err("faulted gate read must refuse");
    assert!(
        matches!(&err, StaffPolicyError::Core(e) if matches!(e.kind(), kasirmu_core::CoreErrorKind::Db)),
        "fault must stay Core(Db), got {err:?}"
    );
}

#[test]
fn authoring_ceiling_refuses_what_the_author_lacks() {
    let conn = seeded();
    let store = Store::new(&conn);

    // The cashier holds sales:view and may author exactly that.
    enforce_role_authoring_grants(&store, "user-cashier", &["sales:view".to_string()])
        .expect("authoring a held key is allowed");
    let err = enforce_role_authoring_grants(&store, "user-cashier", &["sales:void".to_string()])
        .expect_err("authoring an unheld key refuses");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == &format!("{ROLE_GRANT_REFUSAL}; missing 'sales:void'")),
        "got {err:?}"
    );

    // An unresolvable caller holds nothing; the Owner is exempt.
    let err = enforce_role_authoring_grants(&store, "user-ghost", &["sales:view".to_string()])
        .expect_err("ghost holds no grants");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));
    enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect("owner is exempt from the ceiling");
}

#[test]
fn authoring_ceiling_holds_nothing_for_a_trashed_caller_role() {
    let conn = seeded();
    let store = Store::new(&conn);
    // Positive control: the cashier may author the key role-lite holds.
    enforce_role_authoring_grants(&store, "user-cashier", &["sales:view".to_string()])
        .expect("live caller role authorizes its own grant");
    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    // A trashed role grants nothing, so its holder authors nothing —
    // the ceiling reads the caller's grants through the live role.
    let err = enforce_role_authoring_grants(&store, "user-cashier", &["sales:view".to_string()])
        .expect_err("trashed caller role holds no grants");
    assert!(
        matches!(err, StaffPolicyError::PermissionDenied(_)),
        "got {err:?}"
    );
    // The Owner exemption is a role grant too: a trashed owner role
    // (crafted/sync-applied; presets cannot be trashed through the
    // door) exempts nobody.
    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    let err = enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect_err("trashed owner role is not exempt");
    assert!(
        matches!(err, StaffPolicyError::PermissionDenied(_)),
        "got {err:?}"
    );
}

#[test]
fn caller_reach_scope_refusal_and_fault_arms() {
    let conn = seeded();
    let store = Store::new(&conn);

    // Org-global owner: unrestricted.
    assert_eq!(caller_staff_reach(&store, "user-owner").unwrap(), None);

    // A ghost caller has no assignment row: the single scope refusal.
    let denied = caller_staff_reach(&store, "user-ghost");
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg)) if msg == STAFF_SCOPE_REFUSAL),
        "got {denied:?}"
    );
    let denied = enforce_staff_scope_policy(&store, "user-ghost", None, None);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg)) if msg == STAFF_SCOPE_REFUSAL),
        "got {denied:?}"
    );

    // With the assignment table gone the verdict faults, and that
    // fault surfaces as Core(Db), never dressed as out-of-scope.
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
        .unwrap();
    let fault = caller_staff_reach(&store, "user-ghost");
    assert!(
        matches!(&fault, Err(StaffPolicyError::Core(e)) if matches!(e.kind(), kasirmu_core::CoreErrorKind::Db)),
        "fault must stay Core(Db), got {fault:?}"
    );
}

#[test]
fn role_assignment_policy_ghost_caller_fail_closed() {
    let conn = seeded();
    let store = Store::new(&conn);
    // An empty grant set is a subset of an unresolvable caller; a
    // grant-bearing role needs staff:manage_roles, which the ghost
    // cannot hold.
    enforce_role_assignment_policy(&store, "user-ghost", None, "role-empty", true)
        .expect("empty role is assignable by nobody-in-particular");
    let denied = enforce_role_assignment_policy(&store, "user-ghost", None, "role-lite", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "got {denied:?}"
    );
}

#[test]
fn dto_mappers_and_pure_helpers() {
    // Legacy row without an assignment renders global all/all; the
    // unreadable rendering is deliberately the narrowest shape.
    let legacy = assignment_dto(None);
    assert_eq!(legacy.scope_mode, "global");
    assert!(legacy.branches_all && legacy.workspaces_all);
    let unreadable = assignment_dto_unreadable();
    assert_eq!(unreadable.scope_mode, "unreadable");
    assert!(!unreadable.branches_all && !unreadable.workspaces_all);

    let user = User {
        id: "user-1".into(),
        username: "alice".into(),
        pin_hash: "hash".into(),
        display_name: "Alice".into(),
        role_id: "role-lite".into(),
        is_active: true,
        created_at: String::default(),
        updated_at: String::default(),
    };
    let member = to_staff_dto(&user, &[], None, None);
    assert_eq!(member.role_name, "");
    assert_eq!(member.created_at, None);
    assert_eq!(member.national_id_masked, "****");
    assert!(!member.is_profile_complete);

    // Malformed grants JSON parses as no grants, never everything.
    assert!(requested_role_grants("not json").is_empty());
    assert_eq!(
        requested_role_grants(r#"["sales:view"]"#),
        vec!["sales:view".to_string()]
    );

    // Writing an assignment where none exists is a change; re-saving
    // the same global scope is not.
    let spec = AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(assignment_changed(None, &spec));
    let current = Assignment {
        user_id: "user-1".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    assert!(!assignment_changed(Some(&current), &spec));
}

// ── Mutation pins (Coding Agent #3 test-health, 2026-12-29) ─────────
// Manual mutation of policy.rs found 21 of 22 mutants surviving the
// module suite (the resource-None arm is defensive-equivalent: a
// loaded caller reach implies the row the resource check reloads).
// Each test below kills named survivors; none changes production.

#[test]
fn assignment_spec_trims_scope_id_and_refuses_blank_or_unknown_scope() {
    // Kills: trim removed, blank-filter removed, unknown scope_type
    // silently read as organization.
    let padded = AssignmentArgs {
        scope_mode: "scoped".into(),
        branches_all: false,
        branch_ids: vec!["b1".into()],
        workspaces_all: true,
        workspace_keys: vec![],
        scope_type: Some("location".into()),
        scope_id: Some("  loc-1  ".into()),
    };
    let spec = assignment_spec(&padded).expect("padded location id is trimmed");
    assert_eq!(spec.scope_type, ScopeType::Location);
    assert_eq!(spec.scope_id.as_deref(), Some("loc-1"));
    assert_eq!(spec.branches, vec!["b1".to_string()]);
    assert!(!spec.branches_all && spec.workspaces_all);

    for blank in ["", "   "] {
        let args = AssignmentArgs {
            scope_id: Some(blank.into()),
            ..padded.clone()
        };
        let err = assignment_spec(&args).expect_err("blank location id refuses");
        assert!(
            matches!(&err, StaffPolicyError::Invalid(msg)
                if msg == "location scope requires a scope_id"),
            "blank {blank:?}: got {err:?}"
        );
    }

    // Blank id on the organization axis is absent, not an id.
    let org_blank = AssignmentArgs {
        scope_mode: "global".into(),
        scope_type: Some("organization".into()),
        scope_id: Some("  ".into()),
        ..AssignmentArgs::default()
    };
    assert_eq!(assignment_spec(&org_blank).unwrap().scope_id, None);

    let unknown = AssignmentArgs {
        scope_mode: "scoped".into(),
        scope_type: Some("planet".into()),
        scope_id: Some("loc-1".into()),
        ..AssignmentArgs::default()
    };
    let err = assignment_spec(&unknown).expect_err("unknown scope_type refuses");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(msg) if msg == "invalid scope_type: planet"),
        "got {err:?}"
    );
}

#[test]
fn dto_mappers_resolve_role_mask_identity_and_assignment_dimensions() {
    // Kills: role lookup inverted, national id rendered raw,
    // branches_all/workspaces_all swapped in the assignment DTO.
    let user = User {
        id: "user-1".into(),
        username: "alice".into(),
        pin_hash: "hash".into(),
        display_name: "Alice".into(),
        role_id: "role-lite".into(),
        is_active: true,
        created_at: "2026-07-31T00:00:00.000Z".into(),
        updated_at: String::default(),
    };
    let roles = vec![
        Role::new("role-other", "Other"),
        Role::new("role-lite", "Lite"),
    ];
    let profile = UserProfile {
        date_of_birth: Some("1990-01-01".into()),
        phone: Some("+6281200000000".into()),
        national_id_type: Some("nik".into()),
        national_id: Some("1234567890123456".into()),
        email: Some("alice@example.com".into()),
        monthly_take_home_minor: Some(1_000_000),
        emergency_contact_name: Some("Kin".into()),
        emergency_contact_phone: Some("+6281200000001".into()),
        avatar: Some("avatar.png".into()),
        ..UserProfile::default()
    };
    let assignment = Assignment {
        user_id: "user-1".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".into()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: Some(ScopeType::Location),
        scope_id: Some("loc-1".into()),
    };
    let member = to_staff_dto(&user, &roles, Some(&profile), Some(&assignment));
    assert_eq!(member.role_name, "Lite");
    assert_eq!(member.national_id_masked, "************3456");
    assert!(member.is_profile_complete);
    assert_eq!(member.phone.as_deref(), Some("+6281200000000"));
    assert_eq!(member.avatar.as_deref(), Some("avatar.png"));
    assert_eq!(
        member.created_at.as_deref(),
        Some("2026-07-31T00:00:00.000Z")
    );
    let dto = member.assignment;
    assert_eq!(dto.scope_mode, "scoped");
    assert!(!dto.branches_all && dto.workspaces_all);
    assert_eq!(dto.branch_ids, vec!["b1".to_string()]);
    assert!(dto.workspace_keys.is_empty());
    assert_eq!(dto.scope_type, "location");
    assert_eq!(dto.scope_id.as_deref(), Some("loc-1"));
}

#[test]
fn assignment_changed_compares_lists_order_insensitively() {
    // Kills: branch-list comparison dropped, sort replaced by an
    // order-sensitive transform (re-saving a reordered scope must
    // not manufacture a change/audit event).
    let current = Assignment {
        user_id: "user-1".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b2".into(), "b1".into()],
        workspaces_all: false,
        workspaces: vec!["w1".into()],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let mut spec = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".into(), "b2".into()],
        workspaces_all: false,
        workspaces: vec!["w1".into()],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(!assignment_changed(Some(&current), &spec), "reorder only");
    spec.branches = vec!["b1".into(), "b3".into()];
    assert!(assignment_changed(Some(&current), &spec), "branch swapped");
    spec.branches = vec!["b1".into(), "b2".into()];
    spec.workspaces = vec!["w2".into()];
    assert!(
        assignment_changed(Some(&current), &spec),
        "workspace swapped"
    );
    spec.workspaces = vec!["w1".into()];
    spec.scope_mode = ScopeMode::Global;
    assert!(assignment_changed(Some(&current), &spec), "mode widened");
}

#[test]
fn subset_missing_and_partial_grants_are_not_subsets() {
    // Kills: unresolvable target role read as subset, all->any in
    // the grant comparison (one held key must not cover the rest).
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-mixed', 'Mixed', 'Partial', '[\"sales:view\",\"sales:void\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let lite = store.get_role("role-lite").unwrap().unwrap();
    assert!(role_grants_subset_of_caller(&store, Some(&lite), "role-lite").unwrap());
    assert!(!role_grants_subset_of_caller(&store, Some(&lite), "role-mixed").unwrap());
    assert!(!role_grants_subset_of_caller(&store, Some(&lite), "role-missing").unwrap());
    assert!(role_grants_subset_of_caller(&store, None, "role-empty").unwrap());
    assert!(!role_grants_subset_of_caller(&store, None, "role-lite").unwrap());
    assert!(!role_grants_subset_of_caller(&store, None, "role-missing").unwrap());
}

#[test]
fn authoring_ceiling_checks_every_requested_key() {
    // Kills: ceiling judged on the first requested key only, so a
    // held key first would smuggle an unheld key behind it.
    let conn = seeded();
    let store = Store::new(&conn);
    let err = enforce_role_authoring_grants(
        &store,
        "user-cashier",
        &["sales:view".to_string(), "sales:void".to_string()],
    )
    .expect_err("second, unheld key refuses");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == &format!("{ROLE_GRANT_REFUSAL}; missing 'sales:void'")),
        "got {err:?}"
    );
    enforce_role_authoring_grants(&store, "user-ghost", &[])
        .expect("requesting nothing needs no grants");
}

#[test]
fn self_and_last_owner_refusals_hold() {
    // Kills: self role-change allowed, self-deactivation allowed,
    // last-owner guard weakened from <=1 to <1.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    let err = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-cashier"),
        "role-empty",
        true,
    )
    .expect_err("self role change refuses");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "you cannot change your own role"),
        "got {err:?}"
    );
    let err = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-cashier"),
        "role-lite",
        false,
    )
    .expect_err("self deactivation refuses");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "you cannot deactivate your own account"),
        "got {err:?}"
    );

    // The sole active Owner can be neither demoted nor deactivated
    // by an Admin who otherwise holds staff:manage_roles.
    for (role, active) in [("role-lite", true), ("role-owner", false)] {
        let err =
            enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), role, active)
                .expect_err("last owner is protected");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg)
                if msg == "cannot deactivate or demote the last active Owner"),
            "role {role} active {active}: got {err:?}"
        );
    }

    // With a second active Owner the same demotion is allowed: the
    // guard is a count, not a blanket Owner freeze.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner2', 'owner2', 'hash', 'Owner Two', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
        .expect("demoting one of two owners is allowed");
}

#[test]
fn current_role_beyond_caller_needs_manage_roles_even_when_target_is_empty() {
    // Kills: current-role arm skipped, so a grant-limited caller
    // could reset the PIN of an Admin account while "demoting" it
    // to an empty role on paper. Both spellings of the current role
    // count: users.role_id and a divergent assignment row.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-divergent', 'divergent', 'hash', 'Divergent', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-divergent', 'role-admin', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);
    for target in ["user-admin", "user-divergent"] {
        let denied = enforce_role_assignment_policy(
            &store,
            "user-cashier",
            Some(target),
            "role-empty",
            true,
        );
        assert!(
            matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
            "{target}: current Admin role must need staff:manage_roles, got {denied:?}"
        );
    }
}

#[test]
fn scope_policy_restricted_caller_arms() {
    // Kills: create-without-spec allowed for a restricted caller
    // (schema default is global all/all), requested-grants check
    // skipped, target-cover check skipped, Admin dropped from the
    // org-global set.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-target',  'target',  'hash', 'Target',  'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-outside', 'outside', 'hash', 'Outside', 'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-loc',     'loc',     'hash', 'Loc',     'role-lite',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-admin',   'admin',   'hash', 'Admin',   'role-admin',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-target',  'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-outside', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-loc',     'role-lite', 'scoped', 'list', 'list', 'location', 'loc-1');
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-cashier', 'b1'), ('user-target', 'b1'),
            ('user-outside', 'b2'), ('user-loc', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-cashier', 'retail-pos'), ('user-target', 'retail-pos'),
            ('user-outside', 'retail-pos'), ('user-loc', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Org-global set is exactly Owner/Admin: Manager is restricted
    // (and row-less here, so refused), Admin is unrestricted.
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);
    assert!(matches!(
        caller_staff_reach(&store, "user-manager"),
        Err(StaffPolicyError::PermissionDenied(_))
    ));
    assert!(staff_within_reach(&store, &None, "user-outside").unwrap());

    let spec = |branches: &[&str], scope_type: ScopeType, scope_id: Option<&str>| AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: branches.iter().map(|s| s.to_string()).collect(),
        workspaces_all: false,
        workspaces: vec!["retail-pos".into()],
        scope_type,
        scope_id: scope_id.map(str::to_string),
    };
    let refused = |result: Result<(), StaffPolicyError>, what: &str| {
        assert!(
            matches!(&result, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{what}: got {result:?}"
        );
    };

    // Create without a spec would write the global default.
    refused(
        enforce_staff_scope_policy(&store, "user-cashier", None, None),
        "restricted create without spec",
    );
    // Target outside the caller's branch list, even with no new spec.
    refused(
        enforce_staff_scope_policy(&store, "user-cashier", Some("user-outside"), None),
        "target outside reach",
    );
    // Covered target, no new spec: leave-the-scope update is fine.
    enforce_staff_scope_policy(&store, "user-cashier", Some("user-target"), None)
        .expect("covered target update without spec");
    // Requesting a branch the caller does not hold.
    refused(
        enforce_staff_scope_policy(
            &store,
            "user-cashier",
            None,
            Some(&spec(&["b2"], ScopeType::Organization, None)),
        ),
        "requested branch beyond caller",
    );
    // Requesting exactly the caller's reach.
    enforce_staff_scope_policy(
        &store,
        "user-cashier",
        None,
        Some(&spec(&["b1"], ScopeType::Organization, None)),
    )
    .expect("requested scope within caller");
    // Resource axis: a location-bound caller cannot grant another
    // location even when the branch/workspace dimensions fit.
    refused(
        enforce_staff_scope_policy(
            &store,
            "user-loc",
            None,
            Some(&spec(&["b1"], ScopeType::Location, Some("loc-2"))),
        ),
        "requested location beyond caller",
    );
    enforce_staff_scope_policy(
        &store,
        "user-loc",
        None,
        Some(&spec(&["b1"], ScopeType::Location, Some("loc-1"))),
    )
    .expect("requested own location");
}

#[test]
fn role_dto_counts_grants_holders_and_references_separately() {
    // Kills: grant-count table filter inverted, so workspace grant
    // rows and account referrers would swap meanings in the DTO.
    // Holder and grant counts are deliberately unequal (3 vs 2):
    // at 2 vs 2 a holder_count/grant_count field swap in the DTO
    // construction survived this crate's suite (mutation round,
    // 2027-01-01), stating workspace grant rows as people.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO role_workspace_types (role_id, type_key) VALUES ('role-lite', 'retail-pos');
         INSERT INTO role_workspaces (role_id, workspace_key) VALUES ('role-lite', 'retail-pos');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-cashier-2', 'cashier2', 'hash', 'Cashier Two', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-cashier-3', 'cashier3', 'hash', 'Cashier Three', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let lite = store.get_role("role-lite").unwrap().unwrap();
    let dto = role_dto(&store, lite).unwrap();
    assert_eq!(dto.permissions, vec!["sales:view".to_string()]);
    assert!(!dto.is_builtin);
    // Three users + role_workspace_types + role_workspaces: the sum
    // of per-table counts (5), not the number of referring tables
    // (3) — a second holder in one table must move the total.
    assert_eq!(dto.reference_count, 5);
    // Only the two workspace grant rows are grants.
    assert_eq!(dto.grant_count, 2);
    // All three cashier accounts hold the role.
    assert_eq!(dto.holder_count, 3);

    let owner = store.get_role("role-owner").unwrap().unwrap();
    assert!(role_dto(&store, owner).unwrap().is_builtin);
}

// ── Mutation pins round 2 (Coding Agent #3, 2026-12-29) ───────────
// 40 manual mutants over policy.rs/repository.rs: 9 killed by the
// existing suite, 31 survived. Each test below kills named
// survivors; none changes production.

#[test]
fn staff_dto_carries_identity_status_and_unreadable_shape_verbatim() {
    // Kills: is_active negated, username/id/role_id read from the
    // wrong field, staff_code invented, unreadable scope rendered
    // as organization or with a non-empty branch list, a Some
    // assignment with no scope_type rendered as a location.
    let user = User {
        id: "user-9".into(),
        username: "nina".into(),
        pin_hash: "hash".into(),
        display_name: "Nina Nine".into(),
        role_id: "role-lite".into(),
        is_active: false,
        created_at: String::default(),
        updated_at: String::default(),
    };
    let assignment = Assignment {
        user_id: "user-9".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec![],
        workspaces_all: false,
        workspaces: vec!["retail-pos".into()],
        scope_type: None,
        scope_id: None,
    };
    let member = to_staff_dto(&user, &[], None, Some(&assignment));
    assert_eq!(member.id, "user-9");
    assert_eq!(member.username, "nina");
    assert_eq!(member.display_name, "Nina Nine");
    assert_eq!(member.role_id, "role-lite");
    assert!(!member.is_active, "inactive stays inactive on the wire");
    assert_eq!(member.staff_code, None);
    assert_eq!(member.deleted_at, None);
    assert_eq!(member.assignment.scope_type, "organization");
    assert_eq!(member.assignment.scope_id, None);

    let unreadable = assignment_dto_unreadable();
    assert_eq!(unreadable.scope_type, "unreadable");
    assert!(unreadable.branch_ids.is_empty());
    assert!(unreadable.workspace_keys.is_empty());
    assert_eq!(unreadable.scope_id, None);
}

#[test]
fn assignment_spec_carries_mode_and_both_dimensions() {
    // Kills: workspace list dropped, scope_mode forced to global,
    // empty scope_type refused instead of read as organization.
    let args = AssignmentArgs {
        scope_mode: "scoped".into(),
        branches_all: false,
        branch_ids: vec!["b1".into()],
        workspaces_all: false,
        workspace_keys: vec!["retail-pos".into(), "kitchen".into()],
        scope_type: Some(String::default()),
        scope_id: None,
    };
    let spec = assignment_spec(&args).expect("empty scope_type is the org default");
    assert_eq!(spec.scope_mode, ScopeMode::Scoped);
    assert_eq!(spec.branches, vec!["b1".to_string()]);
    assert_eq!(
        spec.workspaces,
        vec!["retail-pos".to_string(), "kitchen".to_string()]
    );
    assert_eq!(spec.scope_type, ScopeType::Organization);
    assert_eq!(spec.scope_id, None);
}

#[test]
fn role_dto_carries_id_name_and_description_verbatim() {
    // Kills: name/description swapped, id read from the name.
    let conn = seeded();
    let store = Store::new(&conn);
    let lite = store.get_role("role-lite").unwrap().unwrap();
    let dto = role_dto(&store, lite).unwrap();
    assert_eq!(dto.id, "role-lite");
    assert_eq!(dto.name, "Lite");
    assert_eq!(dto.description, "Limited");
    assert_eq!(dto.deleted_at, None);
}

#[test]
fn effective_role_comes_from_the_assignment_row_not_the_users_row() {
    // Kills: effective-role resolution ignoring the assignment, so
    // an account demoted by assignment would keep the wider
    // users.role_id grants (and org-global reach) on paper.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-demoted',  'demoted',  'hash', 'Demoted',  'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-promoted', 'promoted', 'hash', 'Promoted', 'role-lite',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-demoted',  'role-lite',  'scoped', 'list', 'list', 'organization', NULL),
            ('user-promoted', 'role-admin', 'global', 'all',  'all',  'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Assignment says Lite: the authoring ceiling is Lite's, and
    // staff reach is restricted, whatever users.role_id claims.
    let err = enforce_role_authoring_grants(&store, "user-demoted", &["sales:void".to_string()])
        .expect_err("assignment-demoted caller authors only Lite grants");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));
    assert!(
        caller_staff_reach(&store, "user-demoted")
            .unwrap()
            .is_some()
    );

    // Assignment says Admin: org-global reach follows it.
    assert_eq!(caller_staff_reach(&store, "user-promoted").unwrap(), None);
}

#[test]
fn authoring_ceiling_admin_is_not_exempt_and_grants_parse_whole() {
    // Kills: Admin added to the Owner exemption (an Admin minting
    // a `*` role is the escalation M5 exists to stop), and the
    // requested-grants parse truncated to the first key.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let err = enforce_role_authoring_grants(&store, "user-admin", &["*".to_string()])
        .expect_err("admin may not author a wildcard role");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == &format!("{ROLE_GRANT_REFUSAL}; missing '*'")),
        "got {err:?}"
    );
    assert_eq!(
        requested_role_grants(r#"["sales:view","sales:void"]"#),
        vec!["sales:view".to_string(), "sales:void".to_string()]
    );
}

#[test]
fn subset_judges_a_trashed_target_by_its_grants() {
    // Kills: trashed target read through the live-role door, so
    // its (revivable) grants vanish from the subset judgement.
    let conn = seeded();
    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id IN ('role-lite', 'role-empty')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let lite = Role::new("role-lite", "Lite").with_permissions_json(r#"["sales:view"]"#);
    assert!(role_grants_subset_of_caller(&store, Some(&lite), "role-lite").unwrap());
    assert!(role_grants_subset_of_caller(&store, Some(&lite), "role-empty").unwrap());
    assert!(!role_grants_subset_of_caller(&store, None, "role-lite").unwrap());
}

#[test]
fn unreadable_assignment_needs_manage_roles() {
    // Kills: the unreadable-assignment arm dropped, so a caller
    // without staff:manage_roles could edit an account whose
    // scope row cannot be read (and therefore cannot be proven
    // to sit within the caller's grants).
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-corrupt', 'corrupt', 'hash', 'Corrupt', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-corrupt', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);",
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET branch_scope = 'bogus' WHERE user_id = 'user-corrupt'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let store = Store::new(&conn);

    // Target role and current role are both within the cashier's
    // grants; only the unreadable row forces the manage-roles arm.
    let denied = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-corrupt"),
        "role-empty",
        true,
    );
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "unreadable target must need staff:manage_roles, got {denied:?}"
    );
}

#[test]
fn last_owner_guard_is_scoped_to_owner_targets_and_zero_counts() {
    // Kills: last-owner guard applied to every target (demoting a
    // cashier refused while one Owner exists), and the count
    // weakened from <=1 to ==1 (the sole, inactive Owner — the
    // recovery path — demotable with no active Owner left).
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-cashier"),
        "role-empty",
        true,
    )
    .expect("demoting a non-owner is not the last-owner guard's business");

    conn.execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
        .unwrap();
    let err =
        enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
            .expect_err("sole owner stays protected at zero active owners");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );
}

#[test]
fn staff_within_reach_judges_restricted_reach() {
    // Kills: restricted reach read as covering everyone (the read
    // twin of the write scope policy).
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-target',  'target',  'hash', 'Target',  'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-outside', 'outside', 'hash', 'Outside', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-target',  'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-outside', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-cashier', 'b1'), ('user-target', 'b1'), ('user-outside', 'b2');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-cashier', 'retail-pos'), ('user-target', 'retail-pos'),
            ('user-outside', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let reach = caller_staff_reach(&store, "user-cashier").unwrap();
    assert!(reach.is_some());
    assert!(staff_within_reach(&store, &reach, "user-target").unwrap());
    assert!(!staff_within_reach(&store, &reach, "user-outside").unwrap());
}

#[test]
fn assignment_changed_judges_resource_axis_flags_and_all_lists() {
    // Kills: scope_type/scope_id comparisons dropped, either
    // dimension-flag comparison dropped, and list comparison
    // applied where the dimension is `all` (a stray list under an
    // all/all scope manufacturing a change/audit event).
    let current = Assignment {
        user_id: "user-1".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let mut spec = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec!["b9".into()],
        workspaces_all: true,
        workspaces: vec!["w9".into()],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(
        !assignment_changed(Some(&current), &spec),
        "lists under all/all dimensions are not part of the grant"
    );
    spec.branches_all = false;
    spec.branches = vec![];
    assert!(assignment_changed(Some(&current), &spec), "branch flag");
    spec.branches_all = true;
    spec.workspaces_all = false;
    spec.workspaces = vec![];
    assert!(assignment_changed(Some(&current), &spec), "workspace flag");
    spec.workspaces_all = true;
    spec.scope_type = ScopeType::Location;
    spec.scope_id = None;
    assert!(assignment_changed(Some(&current), &spec), "scope type");

    let located = Assignment {
        scope_type: Some(ScopeType::Location),
        scope_id: Some("loc-1".into()),
        ..current.clone()
    };
    spec.scope_id = Some("loc-2".into());
    assert!(assignment_changed(Some(&located), &spec), "scope id");
}

// ── Mutation pins round 3 (Coding Agent #3, 2026-12-30) ───────────
// 36 manual mutants over policy.rs/repository.rs: 16 killed by the
// existing suite, 20 survived (one equivalent: repository is_active
// `!= 0` is masked by the non-boolean refusal arm). Each test below
// kills named survivors; two also pin production fixes (live-role
// org-global reach, last-owner assignment spelling).

#[test]
fn legacy_assignment_dto_and_global_parse_are_verbatim() {
    // Kills: legacy DTO scope_type rendered unreadable, legacy DTO
    // carrying an invented branch list, "global" parsed as scoped.
    let legacy = assignment_dto(None);
    assert_eq!(legacy.scope_type, "organization");
    assert_eq!(legacy.scope_id, None);
    assert!(legacy.branch_ids.is_empty());
    assert!(legacy.workspace_keys.is_empty());
    assert_eq!(parse_scope_mode("global").unwrap(), ScopeMode::Global);
}

#[test]
fn assignment_spec_absent_scope_type_is_org_and_bad_mode_refuses() {
    // Kills: absent scope_type read as location (pre-ADR-47 callers
    // would suddenly need a scope_id), invalid scope_mode silently
    // widened to global instead of refusing.
    let absent = AssignmentArgs {
        scope_mode: "scoped".into(),
        scope_type: None,
        scope_id: None,
        ..AssignmentArgs::default()
    };
    let spec = assignment_spec(&absent).expect("absent scope_type is the org default");
    assert_eq!(spec.scope_type, ScopeType::Organization);
    assert_eq!(spec.scope_id, None);

    let bad_mode = AssignmentArgs {
        scope_mode: "everywhere".into(),
        ..absent
    };
    let err = assignment_spec(&bad_mode).expect_err("unknown scope_mode refuses");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(msg) if msg == "invalid scope_mode: everywhere"),
        "got {err:?}"
    );
}

#[test]
fn requested_grants_mixed_array_fails_closed_and_ceiling_names_first() {
    // Kills: requested-grants parse keeping the string elements of
    // a mixed array (a malformed body must yield no grants, never a
    // partial set), and the authoring ceiling naming the LAST
    // missing key instead of the first one asked for.
    assert!(requested_role_grants(r#"["sales:view", 42]"#).is_empty());
    assert!(requested_role_grants(r#"{"sales:view": true}"#).is_empty());

    let conn = seeded();
    let store = Store::new(&conn);
    let err = enforce_role_authoring_grants(
        &store,
        "user-cashier",
        &["sales:void".to_string(), "sales:refund".to_string()],
    )
    .expect_err("both keys are unheld");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == &format!("{ROLE_GRANT_REFUSAL}; missing 'sales:void'")),
        "got {err:?}"
    );
}

#[test]
fn unreadable_caller_needs_manage_roles_but_unrelated_corrupt_does_not_block() {
    // Kills: the unreadable-CALLER arm dropped (a caller whose own
    // scope row cannot be read assigning roles with no manage-roles
    // check), and the arm widened to any corrupt row in the table
    // (one corrupt account freezing every staff write).
    let corrupt = |conn: &Connection, user: &str| {
        conn.execute(
            "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
             VALUES (?1, 'role-lite', 'scoped', 'list', 'list', 'organization', NULL)",
            [user],
        )
        .unwrap();
        conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        conn.execute(
            "UPDATE assignments SET branch_scope = 'bogus' WHERE user_id = ?1",
            [user],
        )
        .unwrap();
        conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
            .unwrap();
    };

    let conn = seeded();
    corrupt(&conn, "user-cashier");
    let store = Store::new(&conn);
    let denied = enforce_role_assignment_policy(&store, "user-cashier", None, "role-empty", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "unreadable caller must need staff:manage_roles, got {denied:?}"
    );

    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-corrupt', 'corrupt', 'hash', 'Corrupt', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    corrupt(&conn, "user-corrupt");
    let store = Store::new(&conn);
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-empty", true)
        .expect("an unrelated corrupt row does not block a within-grants assignment");
}

#[test]
fn scope_policy_judges_target_and_requested_and_refuses_global() {
    // Kills: requested-scope checks skipped whenever a target is
    // present (covered target as a smuggling route for a wider
    // scope), and a requested global mode skipping the grants
    // check for a restricted caller.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-target', 'target', 'hash', 'Target', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-target',  'role-lite', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-cashier', 'b1'), ('user-target', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-cashier', 'retail-pos'), ('user-target', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let spec = |mode: ScopeMode, branches: &[&str]| AssignmentSpec {
        scope_mode: mode,
        branches_all: mode == ScopeMode::Global,
        branches: branches.iter().map(|s| s.to_string()).collect(),
        workspaces_all: mode == ScopeMode::Global,
        workspaces: vec!["retail-pos".into()],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    for (target, requested, what) in [
        (
            Some("user-target"),
            spec(ScopeMode::Scoped, &["b2"]),
            "covered target, wider request",
        ),
        (
            None,
            spec(ScopeMode::Global, &[]),
            "restricted caller requesting global",
        ),
        (
            Some("user-target"),
            spec(ScopeMode::Global, &[]),
            "covered target, global request",
        ),
    ] {
        let denied = enforce_staff_scope_policy(&store, "user-cashier", target, Some(&requested));
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{what}: got {denied:?}"
        );
    }
}

#[test]
fn assignment_changed_global_flags_are_effective_and_lists_asymmetric() {
    // Kills: a global request judged on its raw dimension flags
    // (re-saving global with flags unset manufacturing a change),
    // and branch/workspace list comparisons swapped (the swap is
    // invisible while both dimensions are lists; it shows when one
    // dimension is `all` and its stray list must be ignored).
    let current = Assignment {
        user_id: "user-1".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let global_unset_flags = AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: false,
        branches: vec![],
        workspaces_all: false,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(
        !assignment_changed(Some(&current), &global_unset_flags),
        "global is all/all whatever the raw flags say"
    );

    let mixed = Assignment {
        scope_mode: ScopeMode::Scoped,
        branches: vec!["b1".into()],
        workspaces_all: false,
        workspaces: vec!["w1".into()],
        ..current.clone()
    };
    let spec = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec!["b2".into()],
        workspaces_all: false,
        workspaces: vec!["w1".into()],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    assert!(
        !assignment_changed(Some(&mixed), &spec),
        "branch list under branches_all is not part of the grant"
    );
}

#[test]
fn staff_dto_incomplete_profile_is_not_complete() {
    // Kills: profile completeness read as profile presence, so an
    // empty profile row renders complete on the wire.
    let user = User {
        id: "user-1".into(),
        username: "alice".into(),
        pin_hash: "hash".into(),
        display_name: "Alice".into(),
        role_id: "role-lite".into(),
        is_active: true,
        created_at: String::default(),
        updated_at: String::default(),
    };
    let empty_profile = UserProfile::default();
    let member = to_staff_dto(&user, &[], Some(&empty_profile), None);
    assert!(!member.is_profile_complete);
    assert_eq!(member.national_id_masked, "****");
}

#[test]
fn wildcard_grants_compose_in_subset_and_authoring_ceiling() {
    // Kills: subset and authoring-ceiling comparisons degraded to
    // exact-string membership, so a domain-wildcard holder could
    // neither be assigned under nor author the keys it holds.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-sales-wild', 'SalesWild', 'Domain', '[\"sales:*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-star', 'Star', 'All', '[\"*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-wild', 'wild', 'hash', 'Wild', 'role-sales-wild', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let wild = Role::new("role-sales-wild", "SalesWild").with_permissions_json(r#"["sales:*"]"#);
    assert!(role_grants_subset_of_caller(&store, Some(&wild), "role-lite").unwrap());
    assert!(!role_grants_subset_of_caller(&store, Some(&wild), "role-star").unwrap());
    let star = Role::new("role-star", "Star").with_permissions_json(r#"["*"]"#);
    assert!(role_grants_subset_of_caller(&store, Some(&star), "role-sales-wild").unwrap());

    enforce_role_authoring_grants(&store, "user-wild", &["sales:void".to_string()])
        .expect("domain wildcard authorizes its exact keys");
    let err = enforce_role_authoring_grants(&store, "user-wild", &["staff:read".to_string()])
        .expect_err("domain wildcard does not reach other domains");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));
}

#[test]
fn manage_roles_gate_is_not_staff_read() {
    // Kills: the beyond-caller assignment arm gated on staff:read
    // instead of staff:manage_roles — a Manager holds the former,
    // so the swap would let a Manager mint an Admin account.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    require_permission_for_user(&store, "user-manager", permissions::STAFF_READ)
        .expect("manager holds staff:read, so the swap would pass");
    let denied = enforce_role_assignment_policy(&store, "user-manager", None, "role-admin", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "assigning Admin needs staff:manage_roles, got {denied:?}"
    );
}

#[test]
fn org_global_reach_requires_a_live_role() {
    // A trashed Owner/Admin role grants nothing (the authorize-root
    // ruling), so it must not confer unrestricted staff reach
    // either: reach read the role id alone and returned None for a
    // trashed preset. The permission gate ahead of every door
    // already refuses such a caller; this keeps the policy itself
    // fail-closed for any caller that forgets the gate.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);
    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id IN ('role-admin', 'role-owner')",
        [],
    )
    .unwrap();
    for user in ["user-admin", "user-owner"] {
        let denied = caller_staff_reach(&store, user);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{user}: trashed org-global role must not confer reach, got {denied:?}"
        );
    }
}

#[test]
fn last_owner_guard_reads_the_assignment_spelling() {
    // Both spellings of the current role count for the manage-roles
    // arm; the last-owner guard read users.role_id alone, so an
    // account authorization resolves as Owner through its
    // assignment row could be demoted with no active Owner left.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-shadow-owner', 'shadow', 'hash', 'Shadow', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-shadow-owner', 'role-owner', 'global', 'all', 'all', 'organization', NULL);
         UPDATE users SET is_active = 0 WHERE id = 'user-owner';",
    )
    .unwrap();
    let store = Store::new(&conn);
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-shadow-owner"),
        "role-lite",
        true,
    )
    .expect_err("assignment-spelled sole Owner is protected");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );
}

#[test]
fn self_role_change_reads_the_assignment_spelling() {
    // The self-role guard read users.role_id alone, while
    // authorization resolves the assignment row first. A divergent
    // account could therefore change its EFFECTIVE role by naming
    // the users.role_id spelling: self-demote Admin -> Lite, or
    // self-promote Admin -> Owner when users.role_id still said
    // Owner (the manage-roles arm passes for an Admin caller, so
    // nothing else stopped it). Re-saving the effective role is
    // the idempotent replay and stays allowed.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-self', 'self', 'hash', 'Self', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-self-owner', 'selfowner', 'hash', 'Self Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-self', 'role-admin', 'global', 'all', 'all', 'organization', NULL),
            ('user-self-owner', 'role-admin', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);

    for (user, role) in [
        ("user-self", "role-lite"),
        ("user-self-owner", "role-owner"),
    ] {
        let err = enforce_role_assignment_policy(&store, user, Some(user), role, true)
            .expect_err("naming the users.role_id spelling is still a self role change");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg)
                if msg == "you cannot change your own role"),
            "{user} -> {role}: got {err:?}"
        );
    }

    // Idempotent replay: re-saving the effective (assignment) role
    // changes nothing and must not refuse.
    enforce_role_assignment_policy(&store, "user-self", Some("user-self"), "role-admin", true)
        .expect("re-saving the effective role is a replay, not a change");
}

#[test]
fn last_owner_count_reads_the_effective_spelling() {
    // The guard trigger reads both spellings (05:23 fix), but the
    // count behind it read users.role_id alone: two phantom Owners
    // (users.role_id = Owner, assignment demoted to Lite) inflated
    // the count past the sole EFFECTIVE Owner, who could then be
    // demoted leaving zero Owners authorization resolves.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-phantom', 'phantom', 'hash', 'Phantom', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-shadow-owner', 'shadow', 'hash', 'Shadow', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-owner', 'role-lite', 'global', 'all', 'all', 'organization', NULL),
            ('user-phantom', 'role-lite', 'global', 'all', 'all', 'organization', NULL),
            ('user-shadow-owner', 'role-owner', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);

    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-shadow-owner"),
        "role-lite",
        true,
    )
    .expect_err("sole effective Owner is protected despite phantom spellings");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );

    // A second effective Owner makes the same demotion legitimate:
    // the count is of effective Owners, not a blanket freeze.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-shadow-owner2', 'shadow2', 'hash', 'Shadow Two', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-shadow-owner2', 'role-owner', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-shadow-owner"),
        "role-lite",
        true,
    )
    .expect("demoting one of two effective Owners is allowed");
}

#[test]
fn corrupt_caller_assignment_refuses_reach_instead_of_unrestricted() {
    // Kills: the corrupt arm of `caller_staff_reach` returning
    // `Ok(None)` — "unrestricted" — for a caller whose assignment
    // row cannot be read. That is the widest reach the schema can
    // express, handed to exactly the account whose scope is
    // unprovable; the no-row arm was already pinned, the corrupt
    // arm was not (mutation audit 2026-12-30).
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-corrupt', 'corrupt', 'hash', 'Corrupt', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-corrupt', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);",
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET branch_scope = 'bogus' WHERE user_id = 'user-corrupt'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let store = Store::new(&conn);

    let reach = caller_staff_reach(&store, "user-corrupt");
    assert!(
        matches!(&reach, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "corrupt caller row must refuse reach, got {reach:?}"
    );
    // The write policy rides the same reach verdict: a corrupt
    // caller may not rewrite anyone, spec or no spec.
    let write = enforce_staff_scope_policy(&store, "user-corrupt", Some("user-cashier"), None);
    assert!(
        matches!(&write, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "corrupt caller must not administer staff, got {write:?}"
    );
}

#[test]
fn unreadable_owner_spelling_does_not_inflate_last_owner_count() {
    // Kills: `count_effective_active_owners` dropping its
    // unreadable-row exclusion, so an account whose assignment
    // cannot be read but whose `users.role_id` still says Owner
    // counts as a second Owner — and the sole effective Owner
    // becomes demotable, leaving zero Owners (mutation audit
    // 2026-12-30). An unreadable row proves no Owner.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin',   'admin',   'hash', 'Admin',   'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-phantom', 'phantom', 'hash', 'Phantom', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-phantom', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);",
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET branch_scope = 'bogus' WHERE user_id = 'user-phantom'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let store = Store::new(&conn);

    let err =
        enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
            .expect_err("sole effective Owner stays protected despite unreadable phantom");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );

    // A second readable Owner makes the same demotion legitimate:
    // the guard counts Owners, it does not freeze the account.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner2', 'owner2', 'hash', 'Owner Two', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
        .expect("demoting one of two effective Owners is allowed");
}

// ── Liveness refusal (Coding Agent #3, 2026-12-31) ─────────────────
// The core gate (`Store::require_permission`) denies an inactive or
// trashed holder, and this module already fails closed on its own
// for a trashed caller ROLE and a corrupt caller assignment. The
// holder's own liveness was the missing twin: policy resolved the
// caller's grants/reach from the role id alone, so a deactivated
// (or trashed-but-active) Owner kept the authoring exemption, a
// deactivated Admin kept unrestricted staff reach, and a
// deactivated cashier could still assign every role within its
// grants. The doors gate first today; the policy must not hand a
// dead holder its grants to any caller that forgets the gate.

#[test]
fn dead_holder_holds_no_grants_reach_or_exemption() {
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Positive controls while every holder is live.
    enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect("live owner is exempt");
    enforce_role_authoring_grants(&store, "user-cashier", &["sales:view".to_string()])
        .expect("live cashier authors its held key");
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-lite", true)
        .expect("live cashier assigns within its grants");

    // Deactivate every holder: grants, exemption and reach all go.
    conn.execute(
        "UPDATE users SET is_active = 0 WHERE id IN ('user-owner', 'user-admin', 'user-cashier')",
        [],
    )
    .unwrap();
    for (user, key) in [("user-owner", "sales:void"), ("user-cashier", "sales:view")] {
        let err = enforce_role_authoring_grants(&store, user, &[key.to_string()])
            .expect_err("inactive holder authors nothing");
        assert!(
            matches!(err, StaffPolicyError::PermissionDenied(_)),
            "{user}: got {err:?}"
        );
    }
    // Requesting nothing still needs no grants (ghost parity).
    enforce_role_authoring_grants(&store, "user-owner", &[])
        .expect("empty request needs no holder");
    for user in ["user-owner", "user-admin"] {
        let denied = caller_staff_reach(&store, user);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{user}: inactive org-global holder has no reach, got {denied:?}"
        );
    }
    let denied = enforce_staff_scope_policy(&store, "user-admin", None, None);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "inactive admin administers nobody, got {denied:?}"
    );
    let denied = enforce_role_assignment_policy(&store, "user-cashier", None, "role-lite", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "inactive cashier assigns no grant-bearing role, got {denied:?}"
    );
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-empty", true)
        .expect("empty grant set is a subset of a dead holder, as of a ghost");

    // Trashed-but-active is the same dead holder (crafted write or
    // sync tombstone; the trash normally requires deactivation).
    conn.execute_batch(
        "UPDATE users SET is_active = 1, deleted_at = '2026-08-01T00:00:00.000Z'
         WHERE id IN ('user-owner', 'user-admin', 'user-cashier');",
    )
    .unwrap();
    let err = enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect_err("trashed owner is not exempt");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));
    let denied = caller_staff_reach(&store, "user-admin");
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "trashed admin has no reach, got {denied:?}"
    );
    let denied = enforce_role_assignment_policy(&store, "user-cashier", None, "role-lite", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "trashed cashier assigns no grant-bearing role, got {denied:?}"
    );

    // Restored holders get their grants and reach back: liveness is
    // read live, not latched.
    conn.execute_batch(
        "UPDATE users SET deleted_at = NULL
         WHERE id IN ('user-owner', 'user-admin', 'user-cashier');",
    )
    .unwrap();
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);
    enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect("restored owner is exempt again");
}

#[test]
fn corrupt_assignment_does_not_resurrect_users_role_spelling() {
    // `assignment_for_user` collapses a corrupt row to `None`, so
    // `effective_role_id` fell back to `users.role_id`. For a caller
    // whose assignment says Lite but whose users row still spells
    // Owner/Admin, corrupting the assignment therefore RESURRECTED
    // the privileged spelling: unrestricted staff reach and the
    // Owner authoring exemption, for exactly the account whose
    // scope authorization cannot read. A corrupt row proves no
    // grants and no reach, whatever the users row spells.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-corrupt-owner', 'corruptowner', 'hash', 'Corrupt Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-corrupt-admin', 'corruptadmin', 'hash', 'Corrupt Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-corrupt-owner', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-corrupt-admin', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Positive controls while the Lite assignments are readable:
    // restricted reach, and the ceiling judges Lite's grants only.
    assert!(
        caller_staff_reach(&store, "user-corrupt-admin")
            .unwrap()
            .is_some(),
        "readable Lite assignment is restricted reach"
    );
    enforce_role_authoring_grants(&store, "user-corrupt-owner", &["sales:view".to_string()])
        .expect("Lite holds sales:view");
    let err =
        enforce_role_authoring_grants(&store, "user-corrupt-owner", &["sales:void".to_string()])
            .expect_err("Lite does not hold sales:void and is not exempt");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));

    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute_batch(
        "UPDATE assignments SET branch_scope = 'bogus'
         WHERE user_id IN ('user-corrupt-owner', 'user-corrupt-admin');",
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();

    for user in ["user-corrupt-owner", "user-corrupt-admin"] {
        let reach = caller_staff_reach(&store, user);
        assert!(
            matches!(&reach, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{user}: corrupt assignment must refuse reach, not resurrect \
             the privileged users.role_id spelling, got {reach:?}"
        );
        let write = enforce_staff_scope_policy(&store, user, Some("user-cashier"), None);
        assert!(
            matches!(&write, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{user}: corrupt caller must not administer staff, got {write:?}"
        );
    }
    // The Owner exemption is a grant of the effective role; a
    // corrupt assignment proves no effective role, so even a key
    // Lite held is no longer the caller's to author.
    for key in ["sales:void", "sales:view"] {
        let err = enforce_role_authoring_grants(&store, "user-corrupt-owner", &[key.to_string()])
            .expect_err("corrupt assignment holds no grants and no exemption");
        assert!(
            matches!(err, StaffPolicyError::PermissionDenied(_)),
            "{key}: got {err:?}"
        );
    }
    // Requesting nothing still needs no grants (ghost parity).
    enforce_role_authoring_grants(&store, "user-corrupt-owner", &[])
        .expect("empty request needs no holder");
}

#[test]
fn trashed_caller_role_holds_no_grants_in_assignment_policy() {
    // Kills: the assignment policy resolving the caller's role
    // through the unfiltered role door (`get_role`) instead of the
    // live one, so a caller whose role was trashed — a role that
    // grants nothing at the authorize root — could still assign
    // every role within its former grants without
    // `staff:manage_roles`. The authoring ceiling and org-global
    // reach already read the live role; this is their twin in the
    // assignment policy (mutation audit 2027-01-01).
    let conn = seeded();
    let store = Store::new(&conn);
    // Positive control while role-lite is live.
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-lite", true)
        .expect("live caller assigns within its grants");

    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    let denied = enforce_role_assignment_policy(&store, "user-cashier", None, "role-lite", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "trashed caller role assigns no grant-bearing role, got {denied:?}"
    );
    // An empty grant set is still a subset of nobody (ghost parity).
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-empty", true)
        .expect("empty grant set needs no caller grants");
}

#[test]
fn authoring_ceiling_store_fault_is_core_not_a_denial() {
    // Kills: `assignment_unreadable` collapsing a store fault into
    // "unreadable" (`Err(_) => Ok(true)`), so a broken assignment
    // table dressed as an ordinary grant denial in the authoring
    // ceiling — the caller held nothing, the Owner exemption
    // vanished, and the fault never reached the wire as the
    // Core(Db) it is. Only a corrupt row (PermissionDenied from
    // the verdict) is "unreadable"; every other fault propagates
    // (mutation audit 2027-01-01).
    let conn = seeded();
    let store = Store::new(&conn);
    // Positive controls while the table stands.
    enforce_role_authoring_grants(&store, "user-cashier", &["sales:view".to_string()])
        .expect("live cashier authors its held key");
    enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect("live owner is exempt");

    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
        .unwrap();
    for (user, key) in [("user-cashier", "sales:view"), ("user-owner", "sales:void")] {
        let fault = enforce_role_authoring_grants(&store, user, &[key.to_string()]);
        assert!(
            matches!(&fault, Err(StaffPolicyError::Core(e))
                if matches!(e.kind(), kasirmu_core::CoreErrorKind::Db)),
            "{user}: fault must stay Core(Db), got {fault:?}"
        );
    }
}

#[test]
fn assignment_spec_normalizes_dimension_id_lists() {
    // Dimension ids are identity keys, judged exactly by
    // matches_scope / grants and stored under a composite PK
    // (assignment_branches / assignment_workspaces). Carrying the
    // wire list verbatim meant a duplicate id aborted the whole
    // staff write on that PK as a Db fault, and a padded or blank
    // id was stored as a scope row that grants nothing while the
    // DTO rendered it as held (a blank workspace key instead hit
    // the workspaces FK). The scope_id axis already trims and
    // reads blank as absent; the dimension lists take the same
    // reading, deduplicated in first-seen order.
    let args = AssignmentArgs {
        scope_mode: "scoped".into(),
        branches_all: false,
        branch_ids: vec![
            " b1 ".into(),
            "b2".into(),
            "b1".into(),
            "".into(),
            "   ".into(),
            " b2".into(),
        ],
        workspaces_all: false,
        workspace_keys: vec![" retail-pos ".into(), "retail-pos".into(), "".into()],
        scope_type: None,
        scope_id: None,
    };
    let spec = assignment_spec(&args).expect("dimension lists normalize");
    assert_eq!(spec.branches, vec!["b1".to_string(), "b2".to_string()]);
    assert_eq!(spec.workspaces, vec!["retail-pos".to_string()]);
}

#[test]
fn assignment_spec_refuses_garbled_scope_identity_spellings() {
    // The dimension/scope ids are exact-match identity keys:
    // matches_scope, Assignment::grants and covers_resource all
    // compare byte-exactly, so a spelling carrying an edge control
    // (ESC is control, not whitespace, so trim keeps it) or an
    // invisible format character names a phantom branch, workspace
    // or location. Stored verbatim it grants nothing while the DTO
    // renders it as held -- the admin reads access the staff member
    // does not have -- and an invisible-only id renders as a blank
    // row instead of reading absent like a blank one. Refuse the
    // garbled spelling at the wire door; never strip it into the
    // identity it almost names.
    let scoped = AssignmentArgs {
        scope_mode: "scoped".into(),
        branches_all: false,
        branch_ids: vec!["b1".into()],
        workspaces_all: false,
        workspace_keys: vec!["retail-pos".into()],
        scope_type: None,
        scope_id: None,
    };
    // Positive control: the exact spellings still parse.
    assignment_spec(&scoped).expect("exact dimension ids parse");

    for garbled in ["b1\u{1b}", "\u{1b}b1", "b1\u{200b}", "\u{200b}"] {
        let args = AssignmentArgs {
            branch_ids: vec![garbled.into()],
            ..scoped.clone()
        };
        let err = assignment_spec(&args).expect_err("garbled branch id refuses");
        assert!(
            matches!(&err, StaffPolicyError::Invalid(_)),
            "branch {garbled:?}: got {err:?}"
        );
    }
    let args = AssignmentArgs {
        workspace_keys: vec!["retail-pos\u{feff}".into()],
        ..scoped.clone()
    };
    let err = assignment_spec(&args).expect_err("garbled workspace key refuses");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(_)),
        "workspace: got {err:?}"
    );

    for garbled in ["loc-1\u{1b}", "\u{200b}"] {
        let args = AssignmentArgs {
            scope_type: Some("location".into()),
            scope_id: Some(garbled.into()),
            ..scoped.clone()
        };
        let err = assignment_spec(&args).expect_err("garbled scope_id refuses");
        assert!(
            matches!(&err, StaffPolicyError::Invalid(_)),
            "scope_id {garbled:?}: got {err:?}"
        );
    }
}

#[test]
fn scoped_preset_assignment_does_not_confer_org_global_reach() {
    // The org-global exemption read the effective role id alone: an
    // Owner/Admin whose assignment row scopes them to one branch (or,
    // in global mode, to one location on the resource axis) still got
    // unrestricted staff reach — every roster row readable, any
    // account's PIN resettable, global scope grantable — defeating
    // the assignment the write doors accepted for that account. The
    // exemption bar is an org-wide assignment (`Assignment::is_org_wide`)
    // or the legacy absent row; a narrower row is the reach.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin',   'admin',   'hash', 'Admin',   'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-admin-2', 'admin2',  'hash', 'Admin2',  'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-inside',  'inside',  'hash', 'Inside',  'role-lite',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-outside', 'outside', 'hash', 'Outside', 'role-lite',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-owner',   'role-owner', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-admin',   'role-admin', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-admin-2', 'role-admin', 'global', 'all',  'all',  'location',     'loc-1'),
            ('user-inside',  'role-lite',  'scoped', 'list', 'list', 'organization', NULL),
            ('user-outside', 'role-lite',  'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-owner', 'b1'), ('user-admin', 'b1'),
            ('user-inside', 'b1'), ('user-outside', 'b2');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-owner', 'retail-pos'), ('user-admin', 'retail-pos'),
            ('user-inside', 'retail-pos'), ('user-outside', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);

    for caller in ["user-owner", "user-admin", "user-admin-2"] {
        let reach = caller_staff_reach(&store, caller).unwrap();
        assert!(
            reach.is_some(),
            "{caller}: a narrower-than-org assignment must be the reach, not unrestricted"
        );
        let denied = enforce_staff_scope_policy(&store, caller, Some("user-outside"), None);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{caller}: outside target must refuse, got {denied:?}"
        );
    }
    // Inside the scoped reach the same callers still work.
    for caller in ["user-owner", "user-admin"] {
        enforce_staff_scope_policy(&store, caller, Some("user-inside"), None)
            .unwrap_or_else(|e| panic!("{caller}: inside target must pass, got {e:?}"));
    }

    // Positive control: an org-wide assignment keeps the exemption.
    conn.execute(
        "UPDATE assignments SET scope_mode = 'global', branch_scope = 'all',
             workspace_scope = 'all', scope_type = 'organization', scope_id = NULL
         WHERE user_id = 'user-admin'",
        [],
    )
    .unwrap();
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);
    enforce_staff_scope_policy(&store, "user-admin", Some("user-outside"), None)
        .expect("org-wide admin reaches every branch");
}

#[test]
fn trashed_or_missing_caller_role_holds_no_staff_reach() {
    // A trashed role grants nothing at the authorize root, and the
    // authoring ceiling, assignment policy and org-global exemption
    // all read the caller's role through the live door. Restricted
    // reach was the remaining twin: it returned the assignment of a
    // caller whose effective role was trashed (or missing), so the
    // scope policy alone still let that caller administer every
    // account inside the assignment. Reach must fail closed the
    // same way, with the single scope refusal.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-target', 'target', 'hash', 'Target', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-target',  'role-lite', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-cashier', 'b1'), ('user-target', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-cashier', 'retail-pos'), ('user-target', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Positive control while the caller's effective role is live.
    assert!(
        caller_staff_reach(&store, "user-cashier")
            .unwrap()
            .is_some()
    );
    enforce_staff_scope_policy(&store, "user-cashier", Some("user-target"), None)
        .expect("live restricted caller reaches the covered target");

    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    let denied = caller_staff_reach(&store, "user-cashier");
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "trashed caller role must hold no reach, got {denied:?}"
    );
    let denied = enforce_staff_scope_policy(&store, "user-cashier", Some("user-target"), None);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "trashed caller role must administer nobody, got {denied:?}"
    );

    // A missing effective role is the same unprovable caller, and an
    // assignment row naming no user at all proves no holder either.
    conn.execute_batch(
        "UPDATE roles SET deleted_at = NULL WHERE id = 'role-lite';
         PRAGMA foreign_keys = OFF;
         UPDATE assignments SET role_id = 'role-ghost' WHERE user_id = 'user-cashier';
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
            VALUES ('user-ghost', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES ('user-ghost', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES ('user-ghost', 'retail-pos');",
    )
    .unwrap();
    for caller in ["user-cashier", "user-ghost"] {
        let denied = caller_staff_reach(&store, caller);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{caller}: unprovable caller must hold no reach, got {denied:?}"
        );
    }

    // Restoring the live role restores reach: read live, not latched.
    conn.execute(
        "UPDATE assignments SET role_id = 'role-lite' WHERE user_id = 'user-cashier'",
        [],
    )
    .unwrap();
    assert!(
        caller_staff_reach(&store, "user-cashier")
            .unwrap()
            .is_some()
    );
}

#[test]
fn global_assignment_never_renders_or_persists_as_list_restricted() {
    // `global` mode ignores both dimensions at every gate
    // (`matches_scope`, `dimension_flags`, `grants`): the account
    // holds every branch and workspace whatever the raw flags and
    // lists say. The spec boundary nevertheless accepted
    // global + list flags + ids verbatim, the writer persisted
    // them, and the DTO rendered them back — so the roster/editor
    // showed a branch-restricted account that in fact grants
    // all/all, and the stale list sat in the dimension tables
    // ready to resurrect if the mode was later flipped to scoped.
    // The same stale-list shape under an explicit `all` flag on a
    // scoped row is not part of the grant either
    // (`assignment_changed` already reads it that way). Both doors
    // must carry the effective scope, never a narrower one.
    let args = AssignmentArgs {
        scope_mode: "global".into(),
        branches_all: false,
        branch_ids: vec!["b1".into()],
        workspaces_all: false,
        workspace_keys: vec!["retail-pos".into()],
        scope_type: None,
        scope_id: None,
    };
    let spec = assignment_spec(&args).expect("global spec parses");
    assert!(
        spec.branches_all && spec.workspaces_all,
        "global is all/all: {spec:?}"
    );
    assert!(
        spec.branches.is_empty() && spec.workspaces.is_empty(),
        "{spec:?}"
    );

    // A scoped row's explicit `all` likewise drops its stale list,
    // while the list dimension beside it is kept verbatim.
    let scoped = AssignmentArgs {
        scope_mode: "scoped".into(),
        branches_all: true,
        branch_ids: vec!["b1".into()],
        workspaces_all: false,
        workspace_keys: vec!["retail-pos".into()],
        ..args.clone()
    };
    let spec = assignment_spec(&scoped).expect("scoped spec parses");
    assert!(spec.branches_all && spec.branches.is_empty(), "{spec:?}");
    assert!(!spec.workspaces_all);
    assert_eq!(spec.workspaces, vec!["retail-pos".to_string()]);

    // A stored global row written before the boundary normalized
    // (or crafted) renders its effective scope, not its raw lists.
    let stored = Assignment {
        user_id: "user-1".into(),
        role_id: "role-lite".into(),
        scope_mode: ScopeMode::Global,
        branches_all: false,
        branches: vec!["b1".into()],
        workspaces_all: false,
        workspaces: vec!["retail-pos".into()],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let dto = assignment_dto(Some(&stored));
    assert_eq!(dto.scope_mode, "global");
    assert!(dto.branches_all && dto.workspaces_all, "{dto:?}");
    assert!(
        dto.branch_ids.is_empty() && dto.workspace_keys.is_empty(),
        "{dto:?}"
    );

    // Scoped rendering keeps the list dimension and drops only the
    // stale list under `all`.
    let stored_scoped = Assignment {
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        ..stored
    };
    let dto = assignment_dto(Some(&stored_scoped));
    assert!(dto.branches_all && dto.branch_ids.is_empty(), "{dto:?}");
    assert!(!dto.workspaces_all);
    assert_eq!(dto.workspace_keys, vec!["retail-pos".to_string()]);
}

/// Full-access (`*`) roles are Owner-only to assign: `staff:manage_roles`
/// lets an Admin assign roles beyond their own grants, but minting a new
/// Owner (create or promote) is ownership transfer, which the Admin preset
/// explicitly excludes — and the authoring ceiling already refuses Admin
/// a `*` grant, so assignment must not be the way around it. Editing an
/// account that already holds the role mints nothing and stays on the
/// manage-roles arm, as does demoting one of two Owners.
#[test]
fn full_access_role_assignment_is_owner_only() {
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-star', 'Star', 'Crafted full access', '[\"*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Admin holds staff:manage_roles, yet may neither create an Owner
    // nor promote the cashier to Owner or to a crafted `*` role.
    for (target, role) in [
        (None, "role-owner"),
        (Some("user-cashier"), "role-owner"),
        (Some("user-cashier"), "role-star"),
    ] {
        let err = enforce_role_assignment_policy(&store, "user-admin", target, role, true)
            .expect_err("non-Owner must not assign a full-access role");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg)
                if msg == "only an Owner may assign a role with full access"),
            "target {target:?} role {role}: got {err:?}"
        );
    }

    // A trashed full-access role revives whole on restore, so handing
    // it out is the same transfer.
    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-star'",
        [],
    )
    .unwrap();
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-cashier"),
        "role-star",
        true,
    )
    .expect_err("trashed full-access role is still Owner-only to assign");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));

    // A divergent account whose assignment demoted it to Lite is not
    // an in-place Owner edit: naming the stale users.role_id Owner
    // spelling re-mints full access, so an Admin is refused there too.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-divergent', 'divergent', 'hash', 'Divergent', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-divergent', 'role-lite', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-divergent"),
        "role-owner",
        true,
    )
    .expect_err("stale Owner spelling must not read as an in-place edit");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));

    // The Owner may assign full access, and an Admin editing the
    // existing Owner in place (no new grant minted) stays allowed.
    enforce_role_assignment_policy(&store, "user-owner", None, "role-owner", true)
        .expect("Owner may create an Owner");
    enforce_role_assignment_policy(
        &store,
        "user-owner",
        Some("user-cashier"),
        "role-star",
        true,
    )
    .expect("Owner may assign a full-access role");
    enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-owner", true)
        .expect("editing the existing Owner in place mints no new grant");
}

#[test]
fn unreadable_role_grants_are_not_a_subset_nor_assignable_by_a_non_owner() {
    // Kills: a role whose stored grants cannot be parsed reading as
    // an empty grant set. `permission_keys` collapses malformed JSON
    // to `[]`, so the subset arm called such a role a subset of
    // EVERY caller — a grant-limited manager could create an
    // account on it with a chosen PIN, or reset its holder's PIN,
    // with no `staff:manage_roles` at all. The role grants nothing
    // today, but it revives whole when an admin repairs the stored
    // grants (the trashed-role reasoning), and the delete/restore
    // doors already refuse unreadable grants as unprovable. The
    // mixed array below even hides a literal `*` behind the parse
    // failure, so the full-access arm must judge it unprovable too:
    // only a caller who already holds `*` may hand it out, while an
    // in-place edit of its existing holder mints nothing.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-corrupt', 'Corrupt', 'Unreadable grants', '[\"*\",42]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-holder', 'holder', 'hash', 'Holder', 'role-corrupt', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let lite = store.get_role("role-lite").unwrap().unwrap();
    assert!(
        !role_grants_subset_of_caller(&store, Some(&lite), "role-corrupt").unwrap(),
        "unreadable grants are not a subset of a grant-limited caller"
    );
    assert!(
        !role_grants_subset_of_caller(&store, None, "role-corrupt").unwrap(),
        "unreadable grants are not the empty set"
    );

    // No manage-roles, no assignment and no PIN reset on its holder.
    for (target, role) in [(None, "role-corrupt"), (Some("user-holder"), "role-empty")] {
        let err = enforce_role_assignment_policy(&store, "user-cashier", target, role, true)
            .expect_err("grant-limited caller must not touch an unreadable-grants role");
        assert!(
            matches!(err, StaffPolicyError::PermissionDenied(_)),
            "target {target:?} role {role}: got {err:?}"
        );
    }

    // `staff:manage_roles` alone does not prove the hidden grants
    // are not full access: an Admin may not hand the role out.
    let err = enforce_role_assignment_policy(&store, "user-admin", None, "role-corrupt", true)
        .expect_err("non-Owner must not assign an unreadable-grants role");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "only an Owner may assign a role whose grants cannot be read"),
        "got {err:?}"
    );

    // Recovery stays open: the Admin may edit the existing holder in
    // place or demote it to a readable role, and the Owner may
    // assign the corrupt role while repairing it.
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-holder"),
        "role-corrupt",
        true,
    )
    .expect("in-place edit of the existing holder mints no new grant");
    enforce_role_assignment_policy(&store, "user-admin", Some("user-holder"), "role-lite", true)
        .expect("demoting the holder to a readable role is the recovery path");
    enforce_role_assignment_policy(&store, "user-owner", None, "role-corrupt", true)
        .expect("Owner may assign an unreadable-grants role");
}

#[test]
fn authoring_ceiling_owner_exemption_requires_the_full_access_grant() {
    // Kills: the Owner exemption keyed on the role ID alone. The
    // exemption exists because the Owner seed grants `*`; a stored
    // Owner row whose grants cannot be read (or no longer carry
    // `*`) authorizes nothing at the gate — `permission_keys`
    // collapses malformed JSON to the empty set — yet the ceiling
    // still waved through every requested key, including `*`
    // itself, for its holder. The trashed-Owner arm already treats
    // the exemption as a role grant; unreadable grants are the
    // same verdict, and the assignment door's full-access arm
    // already judges the caller by `has_permission("*")`, not by
    // id. A narrowed-but-readable Owner row falls back to the
    // ordinary rule: author what you hold, nothing wider.
    let conn = seeded();
    let store = Store::new(&conn);
    enforce_role_authoring_grants(&store, "user-owner", &["*".to_string()])
        .expect("seeded Owner holds full access and is exempt");

    for stored in ["[\"*\",42]", "[]"] {
        conn.execute(
            "UPDATE roles SET permissions = ?1 WHERE id = 'role-owner'",
            [stored],
        )
        .unwrap();
        require_permission_for_user(&store, "user-owner", permissions::STAFF_MANAGE_ROLES)
            .expect_err("stored Owner grants prove no manage-roles key");
        for key in ["sales:void", "*"] {
            let err = enforce_role_authoring_grants(&store, "user-owner", &[key.to_string()])
                .expect_err("Owner id without the full-access grant is not exempt");
            assert!(
                matches!(err, StaffPolicyError::PermissionDenied(_)),
                "stored {stored} key {key}: got {err:?}"
            );
        }
    }

    conn.execute(
        "UPDATE roles SET permissions = '[\"sales:view\"]' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    enforce_role_authoring_grants(&store, "user-owner", &["sales:view".to_string()])
        .expect("narrowed Owner row may still author what it holds");
    let err = enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect_err("narrowed Owner row may not author beyond its grants");
    assert!(
        matches!(err, StaffPolicyError::PermissionDenied(_)),
        "got {err:?}"
    );

    conn.execute(
        "UPDATE roles SET permissions = '[\"*\"]' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    enforce_role_authoring_grants(&store, "user-owner", &["*".to_string()])
        .expect("restored full-access grant restores the exemption");
}

#[test]
fn org_global_reach_requires_the_preset_grant_not_just_the_id() {
    // Kills: the org-global exemption keyed on the preset role ID
    // plus liveness alone. The exemption exists because the Owner
    // seed grants `*` and the Admin seed carries
    // `staff:manage_roles`; a stored preset row whose grants were
    // narrowed away from those keys (or cannot be read at all)
    // authorizes nothing like them at the gate, yet its holder
    // still got unrestricted staff reach — every roster row, any
    // PIN reset, global scope grantable — on a legacy absent
    // assignment row. The authoring ceiling already judges the
    // Owner exemption by `has_permission("*")` (b5b614e37); reach
    // is the same exemption and takes the same grant-based
    // verdict, with Admin judged by the key its preset carries.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert_eq!(caller_staff_reach(&store, "user-owner").unwrap(), None);
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);

    // Narrowed-but-readable presets: the Admin keeps the staff
    // door keys but loses manage-roles; the Owner keeps
    // manage-roles but loses full access. Neither is exempt.
    conn.execute(
        "UPDATE roles SET permissions = '[\"staff:read\",\"staff:update\"]' WHERE id = 'role-admin'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET permissions = '[\"staff:manage_roles\"]' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    for user in ["user-admin", "user-owner"] {
        let denied = caller_staff_reach(&store, user);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{user}: narrowed preset grants must not confer unrestricted reach, got {denied:?}"
        );
    }

    // Unreadable grants prove no exemption either: a mixed array
    // can hide the preset key behind the parse failure.
    conn.execute(
        "UPDATE roles SET permissions = '[\"staff:manage_roles\",42]' WHERE id = 'role-admin'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET permissions = '[\"*\",42]' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    for user in ["user-admin", "user-owner"] {
        let denied = caller_staff_reach(&store, user);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{user}: unreadable preset grants must not confer unrestricted reach, got {denied:?}"
        );
    }

    // The exemption is grant-based, not preset-equality: an Admin
    // row carrying only manage-roles, and an Owner row carrying
    // only `*`, are exempt again.
    conn.execute(
        "UPDATE roles SET permissions = '[\"staff:manage_roles\"]' WHERE id = 'role-admin'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET permissions = '[\"*\"]' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    assert_eq!(caller_staff_reach(&store, "user-admin").unwrap(), None);
    assert_eq!(caller_staff_reach(&store, "user-owner").unwrap(), None);
}

#[test]
fn last_owner_count_requires_an_effective_org_global_owner() {
    // Kills: `count_effective_active_owners` keyed on the Owner
    // role id alone. Org-global reach already requires a live
    // preset row still carrying its grant on an org-wide (or
    // absent legacy) assignment; the last-owner count read none
    // of that, so a branch-scoped second Owner inflated the
    // count past the sole org-global Owner, who could then be
    // demoted leaving nobody able to administer the org or mint
    // a full-access assignment outside one branch. A narrowed,
    // unreadable or trashed Owner row is the same phantom: it
    // authorizes no full access, so it counts for nobody, and
    // with zero effective Owners the guard preserves the
    // owner-spelled recovery accounts instead of letting an
    // Admin strip them.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-owner-scoped', 'scopedowner', 'hash', 'Scoped Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-owner-scoped', 'role-owner', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES ('user-owner-scoped', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES ('user-owner-scoped', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // The scoped Owner is not a second effective Owner: the sole
    // org-global Owner stays protected.
    let err =
        enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
            .expect_err("sole org-global Owner is protected despite a scoped Owner");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );

    // Demoting the scoped Owner itself is not frozen: the
    // org-global Owner remains either way.
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-owner-scoped"),
        "role-lite",
        true,
    )
    .expect("demoting a scoped Owner leaves the org-global Owner in place");

    // Positive control: widening the second Owner to org-wide
    // makes the same demotion legitimate.
    conn.execute_batch(
        "UPDATE assignments SET scope_mode = 'global', branch_scope = 'all',
             workspace_scope = 'all', scope_type = 'organization', scope_id = NULL
         WHERE user_id = 'user-owner-scoped';",
    )
    .unwrap();
    enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
        .expect("demoting one of two org-global Owners is allowed");

    // A narrowed, unreadable or trashed Owner row holds no full
    // access for anyone: zero effective Owners, so the guard
    // preserves the owner-spelled accounts as the recovery path.
    for update in [
        "UPDATE roles SET permissions = '[\"staff:manage_roles\"]' WHERE id = 'role-owner'",
        "UPDATE roles SET permissions = '[\"*\",42]' WHERE id = 'role-owner'",
        "UPDATE roles SET permissions = '[\"*\"]', deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-owner'",
    ] {
        conn.execute(update, []).unwrap();
        let err = enforce_role_assignment_policy(
            &store,
            "user-admin",
            Some("user-owner"),
            "role-lite",
            true,
        )
        .expect_err("no effective Owner: owner-spelled accounts stay protected");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg)
                if msg == "cannot deactivate or demote the last active Owner"),
            "{update}: got {err:?}"
        );
        conn.execute_batch(
            "UPDATE roles SET permissions = '[\"*\"]', deleted_at = NULL WHERE id = 'role-owner';",
        )
        .unwrap();
    }
}

#[test]
fn scope_policy_must_not_narrow_sole_effective_owner() {
    // Twin of the last-owner demote/deactivate guard: that guard
    // counts EFFECTIVE org-global Owners, but the scope door let an
    // org-global Admin (or the Owner themself) re-scope the sole
    // effective Owner to one branch — or bind them to one location
    // under a `global` mode — leaving zero effective Owners while
    // the role spelling stayed Owner, so no demotion ever fired.
    // Nobody could then administer the org or mint a full-access
    // assignment outside that scope. A requested scope that is not
    // org-wide must refuse exactly when it would take the effective
    // Owner count from one to zero.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    let branch_scoped = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".to_string()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    // Scoped all/all is still not org-wide (`is_org_wide` requires
    // `global` mode), so it removes the effective Owner too.
    let scoped_all_all = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    // `global` dimensions bound to one location on the resource
    // axis are likewise not org-wide.
    let location_bound = AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Location,
        scope_id: Some("loc-1".to_string()),
    };
    for spec in [&branch_scoped, &scoped_all_all, &location_bound] {
        for caller in ["user-admin", "user-owner"] {
            let err = enforce_staff_scope_policy(&store, caller, Some("user-owner"), Some(spec))
                .expect_err("narrowing the sole effective Owner must refuse");
            assert!(
                matches!(err, StaffPolicyError::PermissionDenied(_)),
                "{caller} {spec:?}: got {err:?}"
            );
        }
    }

    // Controls: re-saving the org-wide scope, narrowing a
    // non-Owner, and leaving the scope untouched all stay allowed.
    enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-owner"),
        Some(&AssignmentSpec::org_wide()),
    )
    .expect("org-wide re-save keeps the effective Owner");
    enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-cashier"),
        Some(&branch_scoped),
    )
    .expect("narrowing a non-Owner is ordinary scope work");
    enforce_staff_scope_policy(&store, "user-admin", Some("user-owner"), None)
        .expect("an update that leaves scope untouched changes no Owner count");

    // With a second effective Owner the same narrowing is
    // legitimate: one org-global Owner remains either way.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner-2', 'owner2', 'hash', 'Owner Two', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-owner"),
        Some(&branch_scoped),
    )
    .expect("narrowing one of two effective Owners is allowed");
}

#[test]
fn scope_policy_must_not_narrow_owner_recovery_when_no_effective_owner() {
    // Twin-arm gap in the scope door: the demote/deactivate guard
    // preserves owner-spelled accounts when ZERO effective Owners
    // remain (narrowed, unreadable or trashed Owner preset, or the
    // sole Owner inactive) because they are the recovery path once
    // the preset is re-seeded/restored or the account reactivated.
    // The narrowing guard only refused the one-to-zero transition,
    // so in that same window an org-global Admin could re-scope the
    // org-wide owner-spelled account to one branch; when the preset
    // revived, the account held `*` inside one branch and nobody
    // was an effective org-global Owner. Narrowing must refuse
    // whenever it would strip org-wide scope from an owner-spelled
    // account while no effective Owner remains.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-owner-scoped', 'scopedowner', 'hash', 'Scoped Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-owner-scoped', 'role-owner', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-owner-scoped', 'b1'), ('user-owner-scoped', 'b2');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES ('user-owner-scoped', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let branch_scoped = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".to_string()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };

    for update in [
        "UPDATE roles SET permissions = '[\"staff:manage_roles\"]' WHERE id = 'role-owner'",
        "UPDATE roles SET permissions = '[\"*\",42]' WHERE id = 'role-owner'",
        "UPDATE roles SET permissions = '[\"*\"]', deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-owner'",
    ] {
        conn.execute(update, []).unwrap();
        let err = enforce_staff_scope_policy(
            &store,
            "user-admin",
            Some("user-owner"),
            Some(&branch_scoped),
        )
        .expect_err("no effective Owner: narrowing the recovery account must refuse");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg)
                if msg == "cannot narrow the last active Owner below org-global scope"),
            "{update}: got {err:?}"
        );
        // Controls in the same window: an org-wide re-save keeps the
        // recovery path, narrowing a non-Owner is ordinary work, and
        // narrowing an already-scoped owner-spelled account strips
        // no org-wide scope it does not hold.
        enforce_staff_scope_policy(
            &store,
            "user-admin",
            Some("user-owner"),
            Some(&AssignmentSpec::org_wide()),
        )
        .expect("org-wide re-save preserves the recovery account");
        enforce_staff_scope_policy(
            &store,
            "user-admin",
            Some("user-cashier"),
            Some(&branch_scoped),
        )
        .expect("narrowing a non-Owner stays allowed with no effective Owner");
        enforce_staff_scope_policy(
            &store,
            "user-admin",
            Some("user-owner-scoped"),
            Some(&branch_scoped),
        )
        .expect("already-scoped owner-spelled account holds no org-wide scope to strip");
        conn.execute_batch(
            "UPDATE roles SET permissions = '[\"*\"]', deleted_at = NULL WHERE id = 'role-owner';",
        )
        .unwrap();
    }

    // The sole Owner inactive is the same zero-effective window:
    // narrowing now leaves a scoped account to reactivate later.
    conn.execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
        .unwrap();
    let err = enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-owner"),
        Some(&branch_scoped),
    )
    .expect_err("inactive sole Owner: narrowing the recovery account must refuse");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot narrow the last active Owner below org-global scope"),
        "got {err:?}"
    );

    // Both spellings count, as on the demote guard: an account
    // authorization resolves as Owner through its assignment row is
    // the recovery account even when `users.role_id` says Lite.
    conn.execute_batch(
        "UPDATE users SET is_active = 1 WHERE id = 'user-owner';
         UPDATE roles SET permissions = '[\"staff:manage_roles\"]' WHERE id = 'role-owner';
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner-assign', 'assignowner', 'hash', 'Assign Owner', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-owner-assign', 'role-owner', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let err = enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-owner-assign"),
        Some(&branch_scoped),
    )
    .expect_err("assignment-spelled Owner recovery account must refuse narrowing");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot narrow the last active Owner below org-global scope"),
        "got {err:?}"
    );
}

#[test]
fn staff_dto_renders_the_effective_assignment_role_not_the_users_spelling() {
    // Authorization resolves the assignment row first
    // (`effective_role_id`), and every guard judges that spelling:
    // current-role, last-owner, self-change and full-access all read
    // the assignment. The roster DTO rendered `users.role_id` alone,
    // so a divergent account authorization treats as Owner presented
    // as Lite (and an assignment-demoted account still presented as
    // Owner). An admin editing from that DTO re-saves the displayed
    // spelling, demoting the effective Owner while believing the
    // role is unchanged; the last-owner guard only saves the sole
    // Owner, not one of two.
    let roles = vec![
        Role::new("role-lite", "Lite"),
        Role::new("role-owner", "Owner"),
    ];
    let assignment = |role_id: &str| Assignment {
        user_id: "user-1".into(),
        role_id: role_id.into(),
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: Some(ScopeType::Organization),
        scope_id: None,
    };
    let user = |role_id: &str| User {
        id: "user-1".into(),
        username: "alice".into(),
        pin_hash: "hash".into(),
        display_name: "Alice".into(),
        role_id: role_id.into(),
        is_active: true,
        created_at: String::default(),
        updated_at: String::default(),
    };

    // Assignment promotes past the users spelling: DTO says Owner.
    let member = to_staff_dto(
        &user("role-lite"),
        &roles,
        None,
        Some(&assignment("role-owner")),
    );
    assert_eq!(member.role_id, "role-owner");
    assert_eq!(member.role_name, "Owner");

    // Assignment demotes the users spelling: the stale Owner
    // spelling must not render as held.
    let member = to_staff_dto(
        &user("role-owner"),
        &roles,
        None,
        Some(&assignment("role-lite")),
    );
    assert_eq!(member.role_id, "role-lite");
    assert_eq!(member.role_name, "Lite");

    // The pre-resolved-name mapper carries the same effective id,
    // so the list path cannot split id from assignment either.
    let member = to_staff_dto_with_role_name(
        &user("role-lite"),
        "Owner".into(),
        None,
        Some(&assignment("role-owner")),
    );
    assert_eq!(member.role_id, "role-owner");

    // Legacy row without an assignment keeps the users spelling.
    let member = to_staff_dto(&user("role-lite"), &roles, None, None);
    assert_eq!(member.role_id, "role-lite");
    assert_eq!(member.role_name, "Lite");
}

#[test]
fn scope_policy_restricted_caller_must_not_narrow_sole_effective_owner() {
    // Twin arm of `scope_policy_must_not_narrow_sole_effective_owner`:
    // that test drives org-global callers only, so deleting the
    // restricted arm's closing `refuse_narrowing_sole_effective_owner`
    // call survived it. A restricted caller scoped all/all over the
    // organization covers the sole Owner's org-wide assignment and
    // can grant a branch list, so without that closing check a
    // scoped holder of `staff:update` + `staff:manage_roles` (the
    // assignment policy passes: the Owner role spelling is unchanged)
    // could re-scope the last effective Owner to one branch and
    // leave nobody able to administer the org.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'all', 'all', 'organization', NULL),
            ('user-owner', 'role-owner', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert!(
        caller_staff_reach(&store, "user-cashier")
            .unwrap()
            .is_some(),
        "scoped all/all Lite caller is restricted, not org-global"
    );

    let branch_scoped = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".to_string()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    let err = enforce_staff_scope_policy(
        &store,
        "user-cashier",
        Some("user-owner"),
        Some(&branch_scoped),
    )
    .expect_err("restricted caller must not narrow the sole effective Owner");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot narrow the last active Owner below org-global scope"),
        "got {err:?}"
    );

    // Control: the same restricted caller narrowing a non-Owner
    // within its reach is ordinary scope work.
    enforce_staff_scope_policy(
        &store,
        "user-cashier",
        Some("user-cashier"),
        Some(&branch_scoped),
    )
    .expect("narrowing a non-Owner stays allowed for a restricted caller");

    // Control: with a second effective Owner the same narrowing of
    // the first is legitimate — one org-global Owner remains.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner-2', 'owner2', 'hash', 'Owner Two', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    enforce_staff_scope_policy(
        &store,
        "user-cashier",
        Some("user-owner"),
        Some(&branch_scoped),
    )
    .expect("narrowing one of two effective Owners is allowed");
}

#[test]
fn scope_policy_legal_entity_reach_inherits_downward_only() {
    // The ADR #47 resource axis at the staff door, legal-entity arm:
    // no staff test named a legal_entity caller, so a resource check
    // that judged the requested pair against the caller's row alone
    // (`Assignment::covers_resource`, no locations walk) survived —
    // it refuses exactly the downward grant the walk exists to allow,
    // while every location/organization case still passes. The
    // upward arms pin the other direction: an entity-bound caller
    // grants neither the organization nor a sibling entity, and a
    // location-bound caller cannot grant its own parent entity.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO legal_entities (id, tenant_id, name) VALUES
            ('ent-1', 'default', 'Entity One'),
            ('ent-2', 'default', 'Entity Two');
         INSERT INTO locations (id, name, tenant_id, legal_entity_id) VALUES
            ('loc-ent1', 'Location One', 'default', 'ent-1'),
            ('loc-ent2', 'Location Two', 'default', 'ent-2');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-entity', 'entity', 'hash', 'Entity', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-in-entity', 'inentity', 'hash', 'In Entity', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-out-entity', 'outentity', 'hash', 'Out Entity', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-loc1', 'loc1', 'hash', 'Loc One', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-entity', 'role-lite', 'scoped', 'list', 'list', 'legal_entity', 'ent-1'),
            ('user-in-entity', 'role-lite', 'scoped', 'list', 'list', 'location', 'loc-ent1'),
            ('user-out-entity', 'role-lite', 'scoped', 'list', 'list', 'location', 'loc-ent2'),
            ('user-loc1', 'role-lite', 'scoped', 'list', 'list', 'location', 'loc-ent1');
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-entity', 'b1'), ('user-in-entity', 'b1'),
            ('user-out-entity', 'b1'), ('user-loc1', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-entity', 'retail-pos'), ('user-in-entity', 'retail-pos'),
            ('user-out-entity', 'retail-pos'), ('user-loc1', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Target reach walks down the same axis: a location inside the
    // caller's entity is covered, a sibling entity's location is not,
    // even though branch/workspace dimensions are identical.
    let reach = caller_staff_reach(&store, "user-entity").unwrap();
    assert!(reach.is_some(), "entity-bound caller is restricted");
    assert!(
        staff_within_reach(&store, &reach, "user-in-entity").unwrap(),
        "location inside the caller's entity is within reach"
    );
    assert!(
        !staff_within_reach(&store, &reach, "user-out-entity").unwrap(),
        "sibling entity's location is outside reach"
    );

    let spec = |scope_type: ScopeType, scope_id: Option<&str>| AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".into()],
        workspaces_all: false,
        workspaces: vec!["retail-pos".into()],
        scope_type,
        scope_id: scope_id.map(str::to_string),
    };
    let refused = |result: Result<(), StaffPolicyError>, what: &str| {
        assert!(
            matches!(&result, Err(StaffPolicyError::PermissionDenied(msg))
                if msg == STAFF_SCOPE_REFUSAL),
            "{what}: got {result:?}"
        );
    };

    // Downward: the entity caller grants its own entity and a
    // location belonging to it.
    enforce_staff_scope_policy(
        &store,
        "user-entity",
        None,
        Some(&spec(ScopeType::LegalEntity, Some("ent-1"))),
    )
    .expect("entity caller grants its own entity");
    enforce_staff_scope_policy(
        &store,
        "user-entity",
        None,
        Some(&spec(ScopeType::Location, Some("loc-ent1"))),
    )
    .expect("entity caller grants a location inside its entity");

    // Sideways and upward refuse with the one scope refusal, even
    // though the branch/workspace dimensions fit the caller exactly.
    refused(
        enforce_staff_scope_policy(
            &store,
            "user-entity",
            None,
            Some(&spec(ScopeType::Location, Some("loc-ent2"))),
        ),
        "sibling entity's location",
    );
    refused(
        enforce_staff_scope_policy(
            &store,
            "user-entity",
            None,
            Some(&spec(ScopeType::LegalEntity, Some("ent-2"))),
        ),
        "sibling entity",
    );
    refused(
        enforce_staff_scope_policy(
            &store,
            "user-entity",
            None,
            Some(&spec(ScopeType::Organization, None)),
        ),
        "organization above an entity caller",
    );
    refused(
        enforce_staff_scope_policy(
            &store,
            "user-loc1",
            None,
            Some(&spec(ScopeType::LegalEntity, Some("ent-1"))),
        ),
        "parent entity above a location caller",
    );
}

#[test]
fn exact_keys_do_not_compose_upward_to_a_domain_wildcard() {
    // The wildcard composition pin above proves the downward
    // direction (a `sales:*` holder may author and be assigned
    // under the exact keys it covers). The upward direction is the
    // escalation: a caller holding only exact sales keys must not
    // author, assign, or touch the holder of a `sales:*` role,
    // because the wildcard also carries every sales key the caller
    // was never given (refund, and any future sales key) — judging
    // the requested/target grant by its domain prefix instead of
    // through `has_permission` would wave exactly that through.
    // The wildcard holder itself keeps the symmetric rights: it
    // may author the wildcard it holds and assign that role
    // without `staff:manage_roles`, but `sales:*` is still not
    // the global `*`.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-sales-exact', 'SalesExact', 'Exact keys', '[\"sales:view\",\"sales:void\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-sales-wild', 'SalesWild', 'Domain', '[\"sales:*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-exact', 'exact', 'hash', 'Exact', 'role-sales-exact', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-wild', 'wild', 'hash', 'Wild', 'role-sales-wild', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let exact = Role::new("role-sales-exact", "SalesExact")
        .with_permissions_json(r#"["sales:view","sales:void"]"#);
    let wild = Role::new("role-sales-wild", "SalesWild").with_permissions_json(r#"["sales:*"]"#);

    // Subset arm: exact keys are not a superset of the wildcard,
    // in either spelling of the question.
    assert!(
        !role_grants_subset_of_caller(&store, Some(&exact), "role-sales-wild").unwrap(),
        "exact sales keys must not cover a sales:* role"
    );
    assert!(role_grants_subset_of_caller(&store, Some(&exact), "role-sales-exact").unwrap());
    assert!(role_grants_subset_of_caller(&store, Some(&wild), "role-sales-wild").unwrap());

    // Authoring ceiling: the exact holder authors its own keys,
    // never the wildcard above them; the wildcard holder authors
    // the wildcard it holds, never the global one.
    enforce_role_authoring_grants(
        &store,
        "user-exact",
        &["sales:view".to_string(), "sales:void".to_string()],
    )
    .expect("exact holder authors its exact keys");
    let err = enforce_role_authoring_grants(&store, "user-exact", &["sales:*".to_string()])
        .expect_err("exact keys must not author the domain wildcard");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == &format!("{ROLE_GRANT_REFUSAL}; missing 'sales:*'")),
        "got {err:?}"
    );
    enforce_role_authoring_grants(&store, "user-wild", &["sales:*".to_string()])
        .expect("wildcard holder authors the wildcard it holds");
    let err = enforce_role_authoring_grants(&store, "user-wild", &["*".to_string()])
        .expect_err("a domain wildcard is not the global wildcard");
    assert!(matches!(err, StaffPolicyError::PermissionDenied(_)));

    // Assignment door, composed: handing the wildcard role out —
    // or resetting its holder's PIN by editing that account —
    // needs `staff:manage_roles` the exact holder lacks, while
    // assigning within exact grants and the wildcard holder
    // assigning its own role stay ordinary work.
    for (target, role, what) in [
        (None, "role-sales-wild", "exact holder assigning sales:*"),
        (
            Some("user-wild"),
            "role-empty",
            "exact holder editing the sales:* holder",
        ),
    ] {
        let err = enforce_role_assignment_policy(&store, "user-exact", target, role, true)
            .expect_err(what);
        assert!(
            matches!(err, StaffPolicyError::PermissionDenied(_)),
            "{what}: got {err:?}"
        );
    }
    enforce_role_assignment_policy(&store, "user-exact", None, "role-sales-exact", true)
        .expect("exact holder assigns within its exact grants");
    enforce_role_assignment_policy(&store, "user-wild", None, "role-sales-wild", true)
        .expect("wildcard holder assigns the role it holds");
}

#[test]
fn scope_policy_scoped_all_all_caller_must_not_grant_org_wide() {
    // A scoped all/all assignment over the organization covers every
    // branch and workspace, so the dimension subset test alone waves
    // a requested `global`/organization spec through — yet the caller
    // does not hold org-wide reach: `is_org_wide` requires `global`
    // mode, and that mode is exactly what makes an Owner/Admin
    // org-global, an Owner effective, and a reach cover accounts
    // with no assignment row. The policy doc already states the
    // rule ("only a caller who already holds it can grant it"); a
    // deliberately scoped all/all Admin granting it to themself (or
    // minting it on a create) manufactured the org-wide status their
    // assignment withholds.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-global-lite', 'globallite', 'hash', 'Global Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'all', 'all', 'organization', NULL),
            ('user-global-lite', 'role-lite', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert!(
        caller_staff_reach(&store, "user-cashier")
            .unwrap()
            .is_some(),
        "scoped all/all caller is restricted, not org-global"
    );

    // Neither a self-widening update nor a create may manufacture
    // org-wide reach from a scoped assignment.
    for target in [Some("user-cashier"), None] {
        let err = enforce_staff_scope_policy(
            &store,
            "user-cashier",
            target,
            Some(&AssignmentSpec::org_wide()),
        )
        .expect_err("scoped caller must not grant org-wide scope");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg) if msg == STAFF_SCOPE_REFUSAL),
            "target {target:?}: got {err:?}"
        );
    }

    // Controls: the same caller re-saving its own scoped all/all
    // scope is ordinary work, and a caller whose assignment already
    // IS org-wide (global mode, non-preset role, so still restricted
    // reach) may grant the org-wide scope it already holds.
    let scoped_all_all = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    enforce_staff_scope_policy(
        &store,
        "user-cashier",
        Some("user-cashier"),
        Some(&scoped_all_all),
    )
    .expect("re-saving scoped all/all stays allowed");
    enforce_staff_scope_policy(
        &store,
        "user-global-lite",
        Some("user-cashier"),
        Some(&AssignmentSpec::org_wide()),
    )
    .expect("an org-wide assignment holder may grant org-wide scope");
}

#[test]
fn duplicate_owner_rows_do_not_inflate_the_last_owner_count() {
    // The repository doors refuse two live rows carrying one id as an
    // ambiguous identity (a rebuilt/restored table outside the
    // writers), but the last-owner count read `list_users` per ROW:
    // a duplicated sole Owner counted twice, so an Admin could demote
    // or deactivate that id — the write updates by id, both rows at
    // once — and leave zero effective Owners behind a guard that
    // believed a second one remained. An id carried by more than one
    // live row proves no Owner, the same verdict an unreadable
    // assignment gets; the owner spelling stays protected by the
    // guard's zero-effective arm until the rows are repaired.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         PRAGMA foreign_keys = OFF;
         CREATE TABLE users_rebuilt (
             id TEXT, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO users_rebuilt (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at)
             SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at FROM users;
         DROP TABLE users;
         ALTER TABLE users_rebuilt RENAME TO users;
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner-twin', 'hash', 'Owner Twin', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    for (role, active, what) in [
        ("role-lite", true, "demote"),
        ("role-owner", false, "deactivate"),
    ] {
        let err =
            enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), role, active)
                .expect_err("duplicated sole Owner must stay protected");
        assert!(
            matches!(&err, StaffPolicyError::PermissionDenied(msg)
                if msg == "cannot deactivate or demote the last active Owner"),
            "{what}: got {err:?}"
        );
    }

    // A second, unambiguous Owner is the one effective Owner: it is
    // protected itself, and demoting the ambiguous id no longer
    // needs the zero-effective arm — the guard is not frozen by the
    // duplicate rows, it just refuses to count them.
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner-2', 'owner2', 'hash', 'Owner Two', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-owner-2"),
        "role-lite",
        true,
    )
    .expect_err("the unambiguous Owner is the sole effective Owner");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );
    enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true)
        .expect("demoting the ambiguous id is allowed once a real Owner remains");
}

#[test]
fn unreadable_grants_caller_role_holds_no_staff_reach() {
    // Twin of the trashed/missing-role reach refusal: a live role
    // whose stored grants cannot be read authorizes nothing at the
    // gate (`permission_keys` collapses malformed JSON to the empty
    // set), and every other grant-deciding door judges it
    // unprovable rather than empty. Restricted reach checked only
    // that the role row is live, so the scope policy alone still
    // let such a caller administer every account inside its
    // assignment. A readable empty grant set is different — proven
    // empty, with the permission gate deciding what its holder may
    // do — so it keeps its reach.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-target', 'target', 'hash', 'Target', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-target',  'role-lite', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-cashier', 'b1'), ('user-target', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-cashier', 'retail-pos'), ('user-target', 'retail-pos');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Positive control while the caller's grants are readable.
    enforce_staff_scope_policy(&store, "user-cashier", Some("user-target"), None)
        .expect("readable restricted caller reaches the covered target");

    // A mixed array can hide a grant behind the parse failure; the
    // row is live, but nothing about its grants is provable.
    conn.execute(
        "UPDATE roles SET permissions = '[\"staff:update\", 1]' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    let denied = caller_staff_reach(&store, "user-cashier");
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "unreadable-grants caller role must hold no reach, got {denied:?}"
    );
    let denied = enforce_staff_scope_policy(&store, "user-cashier", Some("user-target"), None);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == STAFF_SCOPE_REFUSAL),
        "unreadable-grants caller role must administer nobody, got {denied:?}"
    );

    // Readable-but-empty is proven, not unprovable: reach returns,
    // and the permission gate remains the door that denies its
    // holder any staff write.
    conn.execute(
        "UPDATE roles SET permissions = '[]' WHERE id = 'role-lite'",
        [],
    )
    .unwrap();
    assert!(
        caller_staff_reach(&store, "user-cashier")
            .unwrap()
            .is_some(),
        "readable empty grants keep restricted reach"
    );
}

#[test]
fn narrowed_preset_role_is_judged_by_its_preset_grants() {
    // Kills: the subset and full-access arms judging a preset role by
    // its CURRENT stored grants alone. Preset rows are seeder-owned:
    // `seed_default_roles` upserts every preset id and overwrites its
    // grants on startup (and from the UI), so a stored Owner/Admin
    // row narrowed to `[]` (crafted, sync-applied or restored) is a
    // delayed grant, not an empty one — the same revival the trashed
    // and unreadable arms already refuse. Judged on the stored row
    // alone, a manage-roles holder could mint an Owner account while
    // the preset read empty and the next seed handed it `*`, and a
    // grant-limited caller could assign (or PIN-reset a holder of) a
    // narrowed Admin preset the seeder then refilled.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hr', 'HR', 'Manage roles only', '[\"staff:manage_roles\",\"staff:create\",\"staff:update\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hr', 'hr', 'hash', 'HR', 'role-hr', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-admin-holder', 'adminholder', 'hash', 'Admin Holder', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         UPDATE roles SET permissions = '[]' WHERE id IN ('role-owner', 'role-admin');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Full-access arm: holding `staff:manage_roles` is not holding
    // `*`, even while the Owner preset row reads empty.
    let denied = enforce_role_assignment_policy(&store, "user-hr", None, "role-owner", true);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == "only an Owner may assign a role with full access"),
        "narrowed Owner preset must stay Owner-only to assign, got {denied:?}"
    );

    // Subset arm: the narrowed Admin preset is not a subset of the
    // cashier's grants, so assigning it needs `staff:manage_roles`
    // the cashier does not hold.
    let denied = enforce_role_assignment_policy(&store, "user-cashier", None, "role-admin", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "narrowed Admin preset must not read as an empty role, got {denied:?}"
    );

    // Current-role arm: editing (PIN-resetting) an existing holder
    // of the narrowed Admin preset takes the same manage-roles arm.
    let denied = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-admin-holder"),
        "role-empty",
        true,
    );
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "holder of a narrowed Admin preset must not be editable by a cashier, got {denied:?}"
    );

    // Control: a genuinely empty authored role is still assignable
    // within the caller's grants — only preset ids carry the
    // seeder's promise to refill them.
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-empty", true)
        .expect("empty authored role stays within a cashier's grants");
}

#[test]
fn duplicate_role_rows_are_judged_by_the_widest_row() {
    // The repository doors refuse two live rows carrying one role id
    // as an ambiguous identity, and the last-owner count refuses to
    // count a duplicated Owner — but the assignment doors judged a
    // role id by the FIRST row `get_role` happened to return. In a
    // rebuilt/restored roles table without the primary key, an
    // empty first row hid a `*` second row under the same id: a
    // grant-limited caller could assign that id (subset arm), a
    // `staff:manage_roles` holder who is not an Owner could mint it
    // (full-access arm), and a cashier could PIN-reset its holder
    // (current-role arm) — every write lands by id, on both rows,
    // and whichever row a later restore/rebuild surfaces first is
    // the grant the holder ends up with. The id must be judged by
    // the union of its rows, unreadable if any row is, exactly as a
    // narrowed preset is judged by the grants the seeder restores.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-hr', 'HR', 'Manage roles only', '[\"staff:manage_roles\",\"staff:create\",\"staff:update\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-dupe', 'Dupe A', 'Empty first row', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-hr', 'hr', 'hash', 'HR', 'role-hr', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-dupe-holder', 'dupeholder', 'hash', 'Dupe Holder', 'role-dupe', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         PRAGMA foreign_keys = OFF;
         CREATE TABLE roles_rebuilt (
             id TEXT, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT, purged_at TEXT
         );
         INSERT INTO roles_rebuilt (id, name, description, permissions, created_at, updated_at, deleted_at, purged_at)
             SELECT id, name, description, permissions, created_at, updated_at, deleted_at, purged_at FROM roles;
         DROP TABLE roles;
         ALTER TABLE roles_rebuilt RENAME TO roles;
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-dupe', 'Dupe B', 'Full access second row', '[\"*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-dupe-bad', 'Dupe Bad A', 'Empty first row', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-dupe-bad', 'Dupe Bad B', 'Unreadable second row', '[\"*\", 1]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-pair', 'Pair A', 'Empty row', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-pair', 'Pair B', 'Sales view row', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-dupe-trash', 'Dupe Trash A', 'Empty live row', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at, deleted_at) VALUES
            ('role-dupe-trash', 'Dupe Trash B', 'Full access trashed row', '[\"*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Subset arm: the hidden `*` row is not within the cashier's
    // grants, so assigning the id needs `staff:manage_roles`.
    let denied = enforce_role_assignment_policy(&store, "user-cashier", None, "role-dupe", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "duplicated role id hiding `*` must not read as empty, got {denied:?}"
    );

    // Full-access arm: holding `staff:manage_roles` passes the
    // subset gate and still may not mint the hidden `*` row.
    let denied = enforce_role_assignment_policy(&store, "user-hr", None, "role-dupe", true);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == "only an Owner may assign a role with full access"),
        "hidden `*` duplicate row must stay Owner-only to assign, got {denied:?}"
    );

    // Unreadable twin: an unreadable second row is unprovable, not
    // empty, on the same arm.
    let denied = enforce_role_assignment_policy(&store, "user-hr", None, "role-dupe-bad", true);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == "only an Owner may assign a role whose grants cannot be read"),
        "hidden unreadable duplicate row must stay Owner-only to assign, got {denied:?}"
    );

    // Current-role arm: PIN-resetting the duplicated role's holder
    // is taking over the widest row, not the empty first one.
    let denied = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-dupe-holder"),
        "role-empty",
        true,
    );
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "holder of a duplicated `*` role id must not be editable by a cashier, got {denied:?}"
    );

    // Trashed twin: a live empty row does not hide a trashed `*`
    // row under the same id — the trashed row revives on restore.
    let denied = enforce_role_assignment_policy(&store, "user-hr", None, "role-dupe-trash", true);
    assert!(
        matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg))
            if msg == "only an Owner may assign a role with full access"),
        "trashed `*` duplicate row must stay Owner-only to assign, got {denied:?}"
    );

    // Control: duplicate rows whose union stays within the
    // caller's grants remain assignable — the verdict is the
    // widest row's grants, not a blanket duplicate refusal.
    enforce_role_assignment_policy(&store, "user-cashier", None, "role-pair", true)
        .expect("duplicate rows within the caller's grants stay assignable");
}

#[test]
fn duplicate_target_user_rows_are_judged_by_every_spelling() {
    // Twin of the duplicate-role widest-row verdict and the
    // duplicate-Owner count refusal: the target-side arms judged a
    // user id by the FIRST row `get_user` happens to return. In a
    // rebuilt/restored users table without the primary key, a Lite
    // first row hid an Admin (or Owner) second row under the same
    // id — a cashier could PIN-reset and demote that id without
    // `staff:manage_roles`, and while zero effective Owners remain
    // an Admin could demote or branch-scope the owner-spelled
    // recovery id, because the guard read only the Lite spelling.
    // Every write lands by id, on all rows at once, so the id is
    // judged by every spelling it carries.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-dupe', 'dupe', 'hash', 'Dupe Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-recovery', 'recovery', 'hash', 'Recovery Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-plain', 'plain', 'hash', 'Plain', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         PRAGMA foreign_keys = OFF;
         CREATE TABLE users_rebuilt (
             id TEXT, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO users_rebuilt (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at)
             SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at FROM users;
         DROP TABLE users;
         ALTER TABLE users_rebuilt RENAME TO users;
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-dupe', 'dupe-admin', 'hash', 'Dupe Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-recovery', 'recovery-owner', 'hash', 'Recovery Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         UPDATE roles SET permissions = '[]' WHERE id = 'role-owner';",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Current-role arm: PIN-resetting the duplicated id is taking
    // over the Admin spelling, not the Lite first row.
    let denied = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-dupe"),
        "role-empty",
        true,
    );
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "holder of a duplicated Admin spelling must not be editable by a cashier, got {denied:?}"
    );

    // Last-owner arm: with the Owner preset narrowed, zero
    // effective Owners remain and the duplicated id is an
    // owner-spelled recovery account on its second row.
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-recovery"),
        "role-lite",
        true,
    )
    .expect_err("duplicated owner-spelled recovery id must stay protected");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );

    // Scope arm: narrowing that same recovery id below org-wide
    // strips the recovery scope the demote guard preserves.
    let branch_scoped = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".to_string()],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    let err = enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-recovery"),
        Some(&branch_scoped),
    )
    .expect_err("narrowing a duplicated owner-spelled recovery id must refuse");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot narrow the last active Owner below org-global scope"),
        "got {err:?}"
    );

    // Controls: an unambiguous Lite account stays editable and
    // narrowable, and once a real effective Owner remains the
    // duplicated id is no longer frozen by the zero-effective arm.
    enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-plain"),
        "role-empty",
        true,
    )
    .expect("unambiguous Lite target stays within a cashier's grants");
    enforce_staff_scope_policy(
        &store,
        "user-admin",
        Some("user-plain"),
        Some(&branch_scoped),
    )
    .expect("narrowing an unambiguous non-Owner is ordinary scope work");
    conn.execute(
        "UPDATE roles SET permissions = '[\"*\"]' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-recovery"),
        "role-lite",
        true,
    )
    .expect("demoting the ambiguous id is allowed once a real Owner remains");
}

#[test]
fn corrupt_assignment_does_not_resurrect_owner_on_assignment_door() {
    // Twin of `corrupt_assignment_does_not_resurrect_users_role_spelling`
    // (reach + authoring ceiling) on the assignment door, which that
    // pin never exercised. `assignment_for_user` collapses a corrupt
    // row to `None`, so both arms below see the `users.role_id`
    // Owner spelling unless they fail closed on the unreadable row:
    // as CALLER it would read as a `*` holder who may mint Owners,
    // and as TARGET it would read as an in-place Owner edit an
    // Admin may PIN-reset. A corrupt row proves no role either way.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-corrupt-owner', 'corruptowner', 'hash', 'Corrupt Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-corrupt-owner', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Positive controls while the Lite assignment is readable: the
    // real Owner may mint an Owner, and the Admin may edit the
    // divergent account down to the Lite role it effectively holds.
    enforce_role_assignment_policy(&store, "user-owner", None, "role-owner", true)
        .expect("Owner may create an Owner");
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-corrupt-owner"),
        "role-lite",
        true,
    )
    .expect("demoting the divergent account to its effective role is allowed");

    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE assignments SET branch_scope = 'bogus' WHERE user_id = 'user-corrupt-owner'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();

    // Caller arm: the corrupt account must not mint an Owner on the
    // strength of its stale users-row spelling.
    let err =
        enforce_role_assignment_policy(&store, "user-corrupt-owner", None, "role-owner", true)
            .expect_err("corrupt assignment must not resurrect the Owner spelling for the caller");
    assert!(
        matches!(err, StaffPolicyError::PermissionDenied(_)),
        "caller arm: got {err:?}"
    );

    // Target arm: naming the stale Owner spelling is not an
    // in-place edit, so an Admin may not take the account over
    // (PIN reset rides the same update) as if it already held `*`.
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-corrupt-owner"),
        "role-owner",
        true,
    )
    .expect_err("corrupt assignment must not read as an in-place Owner edit");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "only an Owner may assign a role with full access"),
        "target arm: got {err:?}"
    );
}

#[test]
fn duplicate_caller_rows_hold_no_grants_or_reach() {
    // Caller-side twin of the duplicate target/role verdicts: the
    // target id is judged by every spelling it carries and a target
    // role by the widest row, but the CALLER was still judged by the
    // first row `get_user` / `get_live_role` happened to surface.
    // In a rebuilt/restored table without the primary key, an Owner
    // first row hid a Lite second row under the caller's id (and a
    // `*` first row hid an empty second row under the caller's role
    // id): the authoring ceiling read the caller as exempt / full
    // access, the assignment door let it mint an Owner, and staff
    // reach read it as org-global. An ambiguous caller identity
    // proves no grants and no reach, exactly as the repository
    // doors refuse the same rows.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-dupe-caller', 'Dupe Caller A', 'Full access first row', '[\"*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-dupe-caller', 'dupecaller', 'hash', 'Dupe Caller Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-role-dupe', 'roledupe', 'hash', 'Role Dupe', 'role-dupe-caller', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-role-dupe', 'role-dupe-caller', 'global', 'all', 'all', 'organization', NULL);
         PRAGMA foreign_keys = OFF;
         CREATE TABLE users_rebuilt (
             id TEXT, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO users_rebuilt (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at)
             SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at FROM users;
         DROP TABLE users;
         ALTER TABLE users_rebuilt RENAME TO users;
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-dupe-caller', 'dupecaller-lite', 'hash', 'Dupe Caller Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         CREATE TABLE roles_rebuilt (
             id TEXT, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT, purged_at TEXT
         );
         INSERT INTO roles_rebuilt (id, name, description, permissions, created_at, updated_at, deleted_at, purged_at)
             SELECT id, name, description, permissions, created_at, updated_at, deleted_at, purged_at FROM roles;
         DROP TABLE roles;
         ALTER TABLE roles_rebuilt RENAME TO roles;
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-dupe-caller', 'Dupe Caller B', 'Empty second row', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Controls: the unambiguous Owner and cashier keep their verdicts.
    enforce_role_authoring_grants(&store, "user-owner", &["sales:void".to_string()])
        .expect("unambiguous Owner stays exempt");
    enforce_role_authoring_grants(&store, "user-cashier", &["sales:view".to_string()])
        .expect("unambiguous cashier authors its held key");
    assert_eq!(caller_staff_reach(&store, "user-owner").unwrap(), None);

    // Subset arm: the first live row of the duplicated caller role
    // carries `*`, but it proves no subset verdict for its holder.
    let dupe_role = store.get_live_role("role-dupe-caller").unwrap().unwrap();
    assert!(
        !role_grants_subset_of_caller(&store, Some(&dupe_role), "role-lite").unwrap(),
        "ambiguous caller role must not prove a subset verdict"
    );

    for caller in ["user-dupe-caller", "user-role-dupe"] {
        let err = enforce_role_authoring_grants(&store, caller, &["sales:void".to_string()])
            .expect_err("ambiguous caller must not author beyond proof");
        assert!(
            matches!(err, StaffPolicyError::PermissionDenied(_)),
            "{caller}: authoring got {err:?}"
        );
        let denied = enforce_role_assignment_policy(&store, caller, None, "role-owner", true);
        assert!(
            matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
            "{caller}: ambiguous caller must not mint an Owner, got {denied:?}"
        );
        let denied = caller_staff_reach(&store, caller);
        assert!(
            matches!(&denied, Err(StaffPolicyError::PermissionDenied(msg)) if msg == STAFF_SCOPE_REFUSAL),
            "{caller}: ambiguous caller must hold no reach, got {denied:?}"
        );
    }
}

#[test]
fn duplicate_assignment_rows_are_judged_by_every_spelling() {
    // Twin of the duplicate user/role verdicts on the assignment
    // table itself: `assignment_for_user` returns the FIRST row a
    // scan surfaces while the assignments map keeps the LAST, so
    // in a rebuilt/restored assignments table without the primary
    // key a scoped Lite first row hid a global Owner second row
    // under the same user id. The target arms read the id as a
    // branch-scoped Lite a cashier could PIN-reset and demote,
    // and as a caller it held that scoped reach outright, while
    // the map-based effective-Owner count read the same id as
    // org-global. Every write lands by user_id, on all rows at
    // once, so a duplicated assignment proves no reach and the
    // id is judged by every spelling it carries.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-dupe',  'dupe',  'hash', 'Dupe',  'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-plain', 'plain', 'hash', 'Plain', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-admin', 'admin', 'hash', 'Admin', 'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-cashier', 'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-dupe',    'role-lite', 'scoped', 'list', 'list', 'organization', NULL),
            ('user-plain',   'role-lite', 'scoped', 'list', 'list', 'organization', NULL);
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES
            ('user-cashier', 'b1'), ('user-dupe', 'b1'), ('user-plain', 'b1');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES
            ('user-cashier', 'retail-pos'), ('user-dupe', 'retail-pos'),
            ('user-plain', 'retail-pos');
         PRAGMA foreign_keys = OFF;
         CREATE TABLE assignments_rebuilt (
             user_id TEXT, role_id TEXT NOT NULL,
             scope_mode TEXT NOT NULL DEFAULT 'global',
             branch_scope TEXT NOT NULL DEFAULT 'all',
             workspace_scope TEXT NOT NULL DEFAULT 'all',
             expires_at TEXT,
             created_at TEXT NOT NULL DEFAULT '',
             updated_at TEXT NOT NULL DEFAULT '',
             scope_type TEXT, scope_id TEXT
         );
         INSERT INTO assignments_rebuilt
             (user_id, role_id, scope_mode, branch_scope, workspace_scope,
              expires_at, created_at, updated_at, scope_type, scope_id)
             SELECT user_id, role_id, scope_mode, branch_scope, workspace_scope,
                    expires_at, created_at, updated_at, scope_type, scope_id
             FROM assignments;
         DROP TABLE assignments;
         ALTER TABLE assignments_rebuilt RENAME TO assignments;
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id) VALUES
            ('user-dupe', 'role-owner', 'global', 'all', 'all', 'organization', NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Target arms: PIN-resetting/demoting the duplicated id is
    // taking over the Owner spelling, not the scoped Lite row,
    // and no restricted caller covers it.
    let denied = enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-dupe"),
        "role-empty",
        true,
    );
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "duplicated Owner assignment must not be editable by a cashier, got {denied:?}"
    );
    let reach = caller_staff_reach(&store, "user-cashier").unwrap();
    assert!(
        !staff_within_reach(&store, &reach, "user-dupe").unwrap(),
        "duplicated assignment must be covered by nobody restricted"
    );
    let err = enforce_staff_scope_policy(&store, "user-cashier", Some("user-dupe"), None)
        .expect_err("restricted caller must not reach a duplicated assignment");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg) if msg == STAFF_SCOPE_REFUSAL),
        "got {err:?}"
    );

    // Caller arms: the duplicated id holds no reach and assigns
    // nothing, however benign its first row reads.
    let err = caller_staff_reach(&store, "user-dupe")
        .expect_err("duplicated assignment must hold no reach");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg) if msg == STAFF_SCOPE_REFUSAL),
        "got {err:?}"
    );
    let denied =
        enforce_role_assignment_policy(&store, "user-dupe", Some("user-plain"), "role-empty", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "duplicated assignment caller must assign nothing, got {denied:?}"
    );

    // Last-owner count: the duplicated id must not inflate the
    // effective-Owner count either — the map reads it as a
    // second org-global Owner while authorization resolves its
    // first row as Lite, so demoting the one real Owner would
    // leave nobody authorized as Owner.
    let denied =
        enforce_role_assignment_policy(&store, "user-admin", Some("user-owner"), "role-lite", true);
    assert!(
        matches!(denied, Err(StaffPolicyError::PermissionDenied(_))),
        "sole real Owner must stay protected, got {denied:?}"
    );

    // Controls: the unambiguous scoped Lite account stays within
    // the cashier's reach and editable by them.
    assert!(staff_within_reach(&store, &reach, "user-plain").unwrap());
    enforce_staff_scope_policy(&store, "user-cashier", Some("user-plain"), None)
        .expect("covered unambiguous target stays reachable");
    enforce_role_assignment_policy(
        &store,
        "user-cashier",
        Some("user-plain"),
        "role-empty",
        true,
    )
    .expect("unambiguous Lite target stays within a cashier's grants");
}

#[test]
fn duplicate_owner_role_rows_prove_no_effective_owner() {
    // Twin of the duplicate user/assignment exclusions in the
    // effective-Owner count: the count read the FIRST live
    // `role-owner` row `get_live_role` surfaced, so a `*` first row
    // hid an empty second row under the Owner id in a
    // rebuilt/restored roles table without the primary key. Every
    // other grant-deciding door judges that caller ambiguous and
    // holding nothing (no authoring exemption, no reach, no
    // assignment), yet the count still proved an effective Owner
    // from it — so an Admin could demote, or branch-scope, the
    // owner-spelled recovery account while the only counted Owner
    // could not administer staff at all. A duplicated Owner role
    // id proves no effective Owner; the recovery spelling stays
    // protected by the zero-effective arm until the rows are
    // repaired.
    let conn = seeded();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-admin',    'admin',    'hash', 'Admin',    'role-admin', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-recovery', 'recovery', 'hash', 'Recovery', 'role-owner', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Control: with one unambiguous Owner role row, the inactive
    // recovery account is ordinary work — a real effective Owner
    // remains either way.
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-recovery"),
        "role-lite",
        true,
    )
    .expect("one real Owner remains, recovery demotion is allowed");

    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         CREATE TABLE roles_rebuilt (
             id TEXT, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT, purged_at TEXT
         );
         INSERT INTO roles_rebuilt (id, name, description, permissions, created_at, updated_at, deleted_at, purged_at)
             SELECT id, name, description, permissions, created_at, updated_at, deleted_at, purged_at FROM roles;
         DROP TABLE roles;
         ALTER TABLE roles_rebuilt RENAME TO roles;
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-owner', 'Owner Twin', 'Empty second row', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    // Premise: the counted Owner itself holds no reach — its role
    // id is ambiguous.
    let err = caller_staff_reach(&store, "user-owner")
        .expect_err("ambiguous Owner role must hold no reach");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg) if msg == STAFF_SCOPE_REFUSAL),
        "got {err:?}"
    );

    // Demote arm: the recovery account must stay protected.
    let err = enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-recovery"),
        "role-lite",
        true,
    )
    .expect_err("recovery account must stay protected behind an ambiguous Owner role");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot deactivate or demote the last active Owner"),
        "got {err:?}"
    );

    // Scope arm: narrowing the same recovery account below
    // org-wide refuses too.
    let scoped = AssignmentSpec {
        scope_mode: ScopeMode::Scoped,
        branches_all: false,
        branches: vec!["b1".to_string()],
        workspaces_all: true,
        workspaces: Vec::new(),
        scope_type: ScopeType::Organization,
        scope_id: None,
    };
    let err =
        enforce_staff_scope_policy(&store, "user-admin", Some("user-recovery"), Some(&scoped))
            .expect_err("narrowing the recovery account must refuse");
    assert!(
        matches!(&err, StaffPolicyError::PermissionDenied(msg)
            if msg == "cannot narrow the last active Owner below org-global scope"),
        "got {err:?}"
    );

    // Repairing the duplicate rows unfreezes the guard: the one
    // Owner role row proves an effective Owner again.
    conn.execute("DELETE FROM roles WHERE name = 'Owner Twin'", [])
        .unwrap();
    let store = Store::new(&conn);
    enforce_role_assignment_policy(
        &store,
        "user-admin",
        Some("user-recovery"),
        "role-lite",
        true,
    )
    .expect("repaired Owner role proves an effective Owner again");
}
