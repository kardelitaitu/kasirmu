use super::*;

#[test]
fn legal_entity_dto_uses_camel_case_wire_fields() {
    let dto = LegalEntityDto {
        id: "entity-1".into(),
        tenant_id: "default".into(),
        name: "Main Entity".into(),
        legal_name: "Main Entity LLC".into(),
        registration_number: "REG-1".into(),
        tax_id: "TAX-1".into(),
        status: "active".into(),
        created_at: "2026-09-06T00:00:00Z".into(),
        updated_at: "2026-09-06T00:00:00Z".into(),
    };
    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["tenantId"], "default");
    assert_eq!(json["legalName"], "Main Entity LLC");
    assert_eq!(json["registrationNumber"], "REG-1");
    assert!(json.get("tenant_id").is_none());
}

#[test]
fn create_args_deserialize_camel_case_fields() {
    let args: CreateLegalEntityArgs = serde_json::from_value(serde_json::json!({
        "id": "entity-2",
        "name": "Second Entity",
        "legalName": "Second Entity LLC",
        "registrationNumber": "REG-2",
        "taxId": "TAX-2",
        "status": "active"
    }))
    .unwrap();
    assert_eq!(args.legal_name, "Second Entity LLC");
    assert_eq!(args.registration_number, "REG-2");
    assert_eq!(args.tax_id, "TAX-2");
}

// ---------------------------------------------------------------------------
// Door-level suite (ported from the desktop shell, 2026-12-31). The two cases
// above pin the wire shape; they never call a command, which is why this file
// read 0/47 instrumented lines.
// ---------------------------------------------------------------------------
#[cfg(test)]
mod doors {
    use crate::commands::legal_entities::*;
    use crate::error::AppError;
    use crate::state::AppState;
    use kasirmu_test_support::tempdir;
    use tauri::Manager as _;

    fn doors_app() -> tauri::App<tauri::test::MockRuntime> {
        let conn = kasirmu_core::migrations::fresh_db();
        kasirmu_core::migrations::seed_provisioned_baseline(&conn);
        kasirmu_core::db::Store::new(&conn)
            .seed_default_roles()
            .unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        let path = tempdir().keep();
        let mut state = AppState::for_test_with_conn(conn);
        state.db_manager =
            platform_core::StoreDatabaseManager::new(path, kasirmu_core::migrations::ALL);
        for (token, user, role) in [
            ("owner-token", "user-owner", "role-owner"),
            ("lite-token", "user-lite", "role-lite"),
        ] {
            state.session_store.write().unwrap().insert(
                token.into(),
                kasirmu_core::session::SessionContext::new(
                    user.into(),
                    role.into(),
                    "terminal-1".into(),
                    "store-a".into(),
                    "instance-1".into(),
                    "pos".into(),
                    None,
                    0,
                ),
            );
        }
        tauri::test::mock_builder()
            .manage(state)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    }

    fn create_args(id: &str) -> CreateLegalEntityArgs {
        CreateLegalEntityArgs {
            id: id.into(),
            name: "Main".into(),
            legal_name: "Main LLC".into(),
            registration_number: "REG-1".into(),
            tax_id: "TAX-1".into(),
            status: "active".into(),
        }
    }

    #[tokio::test]
    async fn legal_entity_lifecycle_reaches_every_door() {
        let app = doors_app();
        let seeded = list_legal_entities_scoped("owner-token".into(), app.state())
            .await
            .unwrap();
        let before = seeded.len();

        let created =
            create_legal_entity_scoped(create_args("le-1"), "owner-token".into(), app.state())
                .await
                .unwrap();
        assert_eq!(created.id, "le-1");
        assert_eq!(created.legal_name, "Main LLC");

        let fetched = get_legal_entity_scoped("le-1".into(), "owner-token".into(), app.state())
            .await
            .unwrap()
            .expect("created entity is readable");
        assert_eq!(fetched.tax_id, "TAX-1");

        let missing = get_legal_entity_scoped("le-2".into(), "owner-token".into(), app.state())
            .await
            .unwrap();
        assert!(missing.is_none(), "an unknown id is None, not an error");

        let updated = update_legal_entity_scoped(
            UpdateLegalEntityArgs {
                id: "le-1".into(),
                name: "Renamed".into(),
                legal_name: "Renamed LLC".into(),
                registration_number: "REG-2".into(),
                tax_id: "TAX-2".into(),
                status: "inactive".into(),
            },
            "owner-token".into(),
            app.state(),
        )
        .await
        .unwrap();
        assert_eq!(updated.name, "Renamed");
        assert_eq!(updated.status, "inactive");

        let listed = list_legal_entities_scoped("owner-token".into(), app.state())
            .await
            .unwrap();
        assert_eq!(
            listed.len(),
            before + 1,
            "the create added exactly one entity"
        );
        assert!(listed.iter().any(|e| e.id == "le-1"));
    }

    #[tokio::test]
    async fn legal_entity_doors_gate_on_settings_permissions() {
        let app = doors_app();

        let list = list_legal_entities_scoped("lite-token".into(), app.state()).await;
        assert!(
            matches!(list, Err(AppError::PermissionDenied(_))),
            "list: {list:?}"
        );

        let get = get_legal_entity_scoped("le-1".into(), "lite-token".into(), app.state()).await;
        assert!(
            matches!(get, Err(AppError::PermissionDenied(_))),
            "get: {get:?}"
        );

        let create =
            create_legal_entity_scoped(create_args("le-9"), "lite-token".into(), app.state()).await;
        assert!(
            matches!(create, Err(AppError::PermissionDenied(_))),
            "create: {create:?}"
        );

        let update = update_legal_entity_scoped(
            UpdateLegalEntityArgs {
                id: "le-1".into(),
                name: "x".into(),
                legal_name: "x".into(),
                registration_number: "x".into(),
                tax_id: "x".into(),
                status: "active".into(),
            },
            "lite-token".into(),
            app.state(),
        )
        .await;
        assert!(
            matches!(update, Err(AppError::PermissionDenied(_))),
            "update: {update:?}"
        );

        let ghost = list_legal_entities_scoped("ghost-token".into(), app.state()).await;
        assert!(
            matches!(ghost, Err(AppError::InvalidSession)),
            "ghost: {ghost:?}"
        );
    }
}
