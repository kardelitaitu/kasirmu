use super::test_seams::{require_permission_for_session_resource, require_permission_for_user};
use super::*;
use kasirmu_core::migrations;
use kasirmu_core::permissions;

fn seeded_store() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    // role-lite: narrow custom role with loyalty:view only — the new
    // role-staff preset grants loyalty:manage too, which would flip the
    // LOYALTY_MANAGE denial below (0048 retirement sweep).
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited loyalty view', '[\"loyalty:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    conn
}

#[test]
fn unregistered_permission_denies_owner_through_the_gate() {
    let conn = seeded_store();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);

    // The `*` Owner grant covers every registered key but must NOT cover
    // an unregistered one — deny-by-default survives the client wrapper
    // and still surfaces as `permissionDenied`, not a core error.
    assert!(matches!(
        require_permission_for_user(&store, "user-owner", "sales:typo"),
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        require_permission_for_user(&store, "user-owner", "sales:void"),
        Ok(())
    ));
}

#[test]
fn user_permission_check_uses_database_role() {
    let conn = seeded_store();
    let store = Store::new(&conn);

    assert!(require_permission_for_user(&store, "user-cashier", permissions::LOYALTY_VIEW).is_ok());
    assert!(matches!(
        require_permission_for_user(&store, "user-cashier", permissions::LOYALTY_MANAGE),
        Err(AppError::PermissionDenied(_))
    ));
}

#[test]
fn missing_user_is_denied_even_when_role_id_is_known() {
    let conn = seeded_store();
    let store = Store::new(&conn);

    assert!(matches!(
        require_permission_for_user(&store, "role-owner", permissions::LOYALTY_MANAGE),
        Err(AppError::PermissionDenied(_))
    ));
}

#[test]
fn inactive_user_is_denied_even_with_granted_permission() {
    let conn = seeded_store();
    conn.execute(
        "UPDATE users SET is_active = 0 WHERE id = 'user-cashier'",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);

    assert!(matches!(
        require_permission_for_user(&store, "user-cashier", permissions::LOYALTY_VIEW),
        Err(AppError::PermissionDenied(message)) if message == "user is inactive"
    ));
}

#[test]
fn owner_role_grants_loyalty_management() {
    let conn = seeded_store();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);

    assert!(require_permission_for_user(&store, "user-owner", permissions::LOYALTY_MANAGE).is_ok());
}

/// Pins the identity-DB authorization design: scoped commands must
/// authorize the session user against the GLOBAL identity DB, never the
/// store-scoped DB. The global DB holds the owner row (STAFF_UPDATE
/// granted); the store DB runs the same migrations but has NO users, so
/// the old pattern (`require_permission_for_user` on the store
/// connection) denied every caller — the topology Apply "You don't have
/// permission to do this." bug.
#[tokio::test]
async fn session_permission_checks_global_identity_db_not_store_db() {
    use kasirmu_core::session::SessionContext;

    use crate::state::AppState;

    // Global identity DB: migrated, roles seeded, owner created with a
    // FIXED id (create_user mints a UUID). This mirrors `bootstrap_owner`
    // (staff lives ONLY here).
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }

    let mut state = AppState::for_test_with_conn(conn);
    // Isolate the store DBs in a fresh scratch dir so the store-scoped file
    // is created empty (`users` table present, no rows) instead of reusing
    // leftovers from other tests. The guard is bound HERE, in the same
    // function that uses the directory: dropping it removes the directory, so
    // a helper returning only the path would delete it before the store open
    // below.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-authz-store");
    state.db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );

    let session = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-a".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );

    // The new gate: resolves the owner from the global DB -> allowed.
    require_permission_for_session(&state, &session, permissions::STAFF_UPDATE)
        .await
        .expect("owner must be authorized from the global identity DB");

    // The old gate: same user looked up on the store DB -> denied,
    // exactly the reported "You don't have permission to do this.".
    let store_conn = state
        .db_manager
        .open_store("store-a")
        .expect("open store db");
    let store_db = store_conn.lock().unwrap();
    let store = Store::new(&store_db);
    assert!(
        store.get_user("user-owner").unwrap().is_none(),
        "store DB must not contain global identity rows"
    );
    assert!(matches!(
        require_permission_for_user(&store, "user-owner", permissions::STAFF_UPDATE),
        Err(AppError::PermissionDenied(_))
    ));

    drop(store_db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    // Dropped explicitly (before the guard) so the store connection closes
    // before ScratchDir deletes the files under it.
    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// TDD red (scoped sessions follow-up): the session gate must be
/// scope-aware. A scoped user whose session context is out of scope is
/// denied even when the role grants the permission — a session minted
/// for a store/workspace the assignment does not cover must fail
/// closed on EVERY command, not just at the picker.
#[tokio::test]
async fn session_gate_enforces_scoped_assignment_workspace_dimension() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    use kasirmu_core::session::SessionContext;

    use crate::state::AppState;

    // Owner scoped to workspace type `store-pos` only (branches all).
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        store
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: false,
                    workspaces: vec!["store-pos".into()],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);

    // In-scope session context (store-a / store-pos) passes.
    let in_scope = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-a".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );
    require_permission_for_session(&state, &in_scope, permissions::STAFF_UPDATE)
        .await
        .expect("in-scope session must pass the scope-aware gate");

    // Out-of-scope workspace type (store-a / kds): the role grants
    // STAFF_UPDATE but the assignment does not cover kds — deny.
    let out_of_scope_type = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-a".into(),
        "i2".into(),
        "kds".into(),
        None,
        0,
    );
    assert!(matches!(
        require_permission_for_session(&state, &out_of_scope_type, permissions::STAFF_UPDATE).await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn session_gate_enforces_scoped_assignment_branch_dimension() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    use kasirmu_core::session::SessionContext;

    use crate::state::AppState;

    // Owner scoped to branch store-a only (workspaces all).
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        store
            .set_assignment(
                "user-owner",
                "role-owner",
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
    let state = AppState::for_test_with_conn(conn);

    // In-scope branch passes.
    let in_scope = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-a".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );
    require_permission_for_session(&state, &in_scope, permissions::STAFF_UPDATE)
        .await
        .expect("in-scope branch must pass the scope-aware gate");

    // Out-of-scope branch (store-b): deny fail-closed.
    let out_of_scope_branch = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-b".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );
    assert!(matches!(
        require_permission_for_session(&state, &out_of_scope_branch, permissions::STAFF_UPDATE)
            .await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn session_gate_passes_global_and_legacy_users_unrestricted() {
    // Note: "unrestricted" refers to SCOPE (no assignment row = global
    // scope), not permissions — legacy role-staff is checkout-only and is
    // still denied staff:* grants.
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    use kasirmu_core::session::SessionContext;

    use crate::state::AppState;

    // user-legacy: NO assignment row — not scope-restricted.
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner',  'owner',  'hash', 'Owner',  'role-owner',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-legacy', 'legacy', 'hash', 'Legacy', 'role-staff',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        store
            .set_assignment(
                "user-owner",
                "role-owner",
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
    let state = AppState::for_test_with_conn(conn);

    // A global assignment ignores both dimensions — any context passes.
    let global_session = SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-b".into(),
        "i1".into(),
        "kds".into(),
        None,
        0,
    );
    require_permission_for_session(&state, &global_session, permissions::STAFF_UPDATE)
        .await
        .expect("global assignments must not be scope-restricted");

    // A legacy user without an assignment is not scope-restricted, so a
    // checkout grant passes in any context — but the role decides which
    // grants exist: staff:read is denied (checkout-only).
    let legacy_session = SessionContext::new(
        "user-legacy".into(),
        "role-staff".into(),
        "t1".into(),
        "store-a".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );
    require_permission_for_session(&state, &legacy_session, permissions::SALES_PROCESS)
        .await
        .expect("legacy users without an assignment must not be scope-restricted");
    let denied =
        require_permission_for_session(&state, &legacy_session, permissions::STAFF_READ).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "legacy role-staff is checkout-only — staff:read must be denied"
    );
}

/// ADR #47: the resource variant adds a COVERAGE check on top of the
/// permission. A legacy user with no assignment row is not
/// scope-restricted (ruling 5), so the gate passes for any resource the
/// registered permission covers.
#[tokio::test]
async fn resource_gate_passes_a_legacy_user_for_any_resource() {
    use kasirmu_core::db::assignments::ScopeType;

    use crate::state::AppState;

    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    let session = kasirmu_core::session::SessionContext::new(
        "user-owner".into(),
        "role-owner".into(),
        "t1".into(),
        "store-a".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );

    require_permission_for_session_resource(
        &state,
        &session,
        permissions::STAFF_UPDATE,
        ScopeType::Location,
        "loc-anything",
    )
    .await
    .expect("a legacy user is not scope-restricted");

    // The permission itself is still enforced: an unregistered key is
    // denied even for the owner, through the same adapter.
    assert!(matches!(
        require_permission_for_session_resource(
            &state,
            &session,
            "sales:typo",
            ScopeType::Location,
            "loc-anything",
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
}

/// A manager scoped to one location is covered for THAT location and
/// refused a sibling one - fail closed, with the same permissionDenied
/// wire shape the rest of the gate produces.
#[tokio::test]
async fn resource_gate_refuses_a_sibling_location() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

    use crate::state::AppState;

    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-loc-manager', 'Location Manager', 'Location manager', '[\"reports:view\"]',
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-manager', 'manager', 'hash', 'Manager', 'role-loc-manager', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        store
            .set_assignment(
                "user-manager",
                "role-loc-manager",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: true,
                    branches: vec![],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Location,
                    scope_id: Some("loc-a".into()),
                },
            )
            .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    let session = kasirmu_core::session::SessionContext::new(
        "user-manager".into(),
        "role-loc-manager".into(),
        "t1".into(),
        "store-a".into(),
        "i1".into(),
        "store-pos".into(),
        None,
        0,
    );

    require_permission_for_session_resource(
        &state,
        &session,
        permissions::REPORTS_VIEW,
        ScopeType::Location,
        "loc-a",
    )
    .await
    .expect("the covered location passes");

    let sibling = require_permission_for_session_resource(
        &state,
        &session,
        permissions::REPORTS_VIEW,
        ScopeType::Location,
        "loc-b",
    )
    .await;
    let text = format!("{sibling:?}");
    assert!(
        matches!(sibling, Err(AppError::PermissionDenied(_))),
        "{text}"
    );
    assert!(
        text.contains("out of scope"),
        "the resource arm names the reason: {text}"
    );
}

/// The From impl is the seam every bridge answer crosses on its way to the
/// wire; a variant that silently fell into the wildcard would turn a typed
/// refusal into a generic Internal. One case per variant.
#[test]
fn every_bridge_error_variant_maps_to_its_own_app_error() {
    use kasirmu_bridge::error::BridgeError;

    let core = AppError::from(BridgeError::Core {
        sub_kind: kasirmu_core::CoreErrorKind::Validation,
        message: "bad field".into(),
    });
    assert!(
        matches!(&core, AppError::Core { message, .. } if message == "bad field"),
        "{core:?}"
    );

    let invalid = AppError::from(BridgeError::Invalid("bad arg".into()));
    assert!(
        matches!(&invalid, AppError::Invalid(m) if m == "bad arg"),
        "{invalid:?}"
    );

    let denied = AppError::from(BridgeError::PermissionDenied("no".into()));
    assert!(
        matches!(&denied, AppError::PermissionDenied(m) if m == "no"),
        "{denied:?}"
    );

    let session = AppError::from(BridgeError::InvalidSession);
    assert!(matches!(session, AppError::InvalidSession), "{session:?}");

    let internal = AppError::from(BridgeError::Internal("boom".into()));
    assert!(
        matches!(&internal, AppError::Internal(m) if m == "boom"),
        "{internal:?}"
    );

    let hardware = AppError::from(BridgeError::Hardware {
        sub_kind: kasirmu_hal::HalErrorKind::NotFound,
        message: "no printer".into(),
    });
    assert!(
        matches!(&hardware, AppError::Hardware { message, .. } if message == "no printer"),
        "{hardware:?}"
    );

    let topology = AppError::from(BridgeError::TopologyValidation {
        code: "topology-port-conflict".into(),
        node_id: Some("node-1".into()),
        wire_id: Some("wire-1".into()),
        port_id: Some("port-1".into()),
        message: "two wires on one port".into(),
    });
    match topology {
        AppError::TopologyValidation {
            code,
            node_id,
            wire_id,
            port_id,
            message,
        } => {
            assert_eq!(code, "topology-port-conflict");
            assert_eq!(node_id.as_deref(), Some("node-1"));
            assert_eq!(wire_id.as_deref(), Some("wire-1"));
            assert_eq!(port_id.as_deref(), Some("port-1"));
            assert_eq!(message, "two wires on one port");
        }
        other => panic!("expected the topology arm, got {other:?}"),
    }
}

/// The gate's CoreError adapter keeps a denial a denial and a validation a
/// validation: anything that reached the sink as Internal would arrive at
/// the UI without its reason.
#[test]
fn the_gate_error_adapter_preserves_the_core_refusal_reason() {
    use kasirmu_core::CoreError;

    let denied = map_gate_error(CoreError::PermissionDenied(
        "role lacks reports:view".into(),
    ));
    assert!(
        matches!(&denied, AppError::PermissionDenied(m) if m.contains("reports:view")),
        "{denied:?}"
    );

    let invalid = map_gate_error(CoreError::Validation {
        field: "permission",
        message: "unknown permission key".into(),
    });
    // A core validation keeps its typed sub-discriminator; only BridgeError
    // has a dedicated Invalid variant on this side.
    assert!(
        matches!(
            &invalid,
            AppError::Core { sub_kind: kasirmu_core::CoreErrorKind::Validation, message }
                if message.contains("unknown permission")
        ),
        "{invalid:?}"
    );

    // Every other core kind keeps its own sub-discriminator too, so the UI
    // still receives a typed reason rather than a bare Internal.
    let other = map_gate_error(CoreError::NotFound {
        entity: "user",
        id: "user-missing".into(),
    });
    assert!(
        matches!(
            other,
            AppError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            }
        ),
        "{other:?}"
    );
}
