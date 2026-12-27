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
        ..Default::default()
    };
    let err = assignment_spec(&org_with_id).expect_err("org scope with an id refuses");
    assert!(
        matches!(&err, StaffPolicyError::Invalid(msg) if msg == "organization scope must not carry a scope_id"),
        "got {err:?}"
    );

    let location_without_id = AssignmentArgs {
        scope_mode: "scoped".into(),
        scope_type: Some("location".into()),
        ..Default::default()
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
        created_at: String::new(),
        updated_at: String::new(),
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
