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
fn bridge_error_variants_map_to_the_tablet_wire_shapes() {
    let core = kasirmu_bridge::error::BridgeError::Core {
        sub_kind: kasirmu_core::CoreErrorKind::Validation,
        message: "bad".into(),
    };
    assert!(
        matches!(AppError::from(core), AppError::Core { sub_kind: kasirmu_core::CoreErrorKind::Validation, message } if message == "bad")
    );
    assert!(
        matches!(AppError::from(kasirmu_bridge::error::BridgeError::Invalid("x".into())), AppError::Invalid(message) if message == "x")
    );
    assert!(
        matches!(AppError::from(kasirmu_bridge::error::BridgeError::PermissionDenied("x".into())), AppError::PermissionDenied(message) if message == "x")
    );
    assert!(matches!(
        AppError::from(kasirmu_bridge::error::BridgeError::InvalidSession),
        AppError::InvalidSession
    ));
    assert!(
        matches!(AppError::from(kasirmu_bridge::error::BridgeError::Internal("x".into())), AppError::Internal(message) if message == "x")
    );
}

#[test]
fn scoped_permission_helper_accepts_a_global_assignment_and_denies_unknown_grants() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    assert!(
        require_permission_for_user_scoped(
            &store,
            "user-cashier",
            permissions::LOYALTY_VIEW,
            Some("store-a"),
            Some("pos"),
        )
        .is_ok()
    );
    assert!(matches!(
        require_permission_for_user_scoped(
            &store,
            "user-cashier",
            permissions::LOYALTY_MANAGE,
            Some("store-a"),
            Some("pos"),
        ),
        Err(AppError::PermissionDenied(_))
    ));
}

#[test]
fn unmapped_bridge_errors_degrade_to_internal_without_losing_hardware_shape() {
    let hardware = kasirmu_bridge::error::BridgeError::Hardware {
        sub_kind: kasirmu_hal::HalErrorKind::NotFound,
        message: "scanner missing".into(),
    };
    assert!(
        matches!(AppError::from(hardware), AppError::Hardware { sub_kind: kasirmu_hal::HalErrorKind::NotFound, message } if message == "scanner missing")
    );
    let topology = kasirmu_bridge::error::BridgeError::TopologyValidation {
        code: "bad-node".into(),
        node_id: None,
        wire_id: None,
        port_id: None,
        message: "invalid topology".into(),
    };
    assert!(
        matches!(AppError::from(topology), AppError::Internal(message) if message.contains("invalid topology"))
    );
}

#[tokio::test]
async fn session_and_resource_helpers_apply_permission_and_resource_gates() {
    let state = AppState::for_test_with_conn(seeded_store());
    let session = SessionContext::new(
        "user-cashier".into(),
        "role-lite".into(),
        "terminal-1".into(),
        "store-a".into(),
        "instance-1".into(),
        "pos".into(),
        None,
        0,
    );
    assert!(
        require_permission_for_session(&state, &session, permissions::LOYALTY_VIEW)
            .await
            .is_ok()
    );
    assert!(matches!(
        require_permission_for_session(&state, &session, permissions::LOYALTY_MANAGE).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(
        require_permission_for_session_resource(
            &state,
            &session,
            permissions::LOYALTY_VIEW,
            ScopeType::Organization,
            "org-1",
        )
        .await
        .is_ok()
    );
}

#[test]
fn gate_database_failures_map_to_core_errors() {
    let conn = seeded_store();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE roles;")
        .unwrap();
    let store = Store::new(&conn);
    let result = require_permission_for_user(&store, "user-cashier", permissions::LOYALTY_VIEW);
    assert!(
        matches!(result, Err(AppError::Core { .. })),
        "database failure must remain a Core error: {result:?}"
    );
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
